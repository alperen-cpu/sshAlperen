//! Kasadaki parolanın `ssh`ye verilmesi (ADR 0008).
//!
//! Oturum `SSH_ASKPASS` olarak uygulamanın kendisiyle başlatılır. `ssh` her
//! soruda yardımcıyı çalıştırır; yardımcı soruyu uygulamaya iletir. Uygulama
//! bu modüldeki kurallara göre ya kasadaki değeri verir ya da "terminalde
//! sor" der; yardımcı o zaman soruyu terminalde kendisi sorar. Böylece host
//! anahtarı onayı gibi sorular her zaman kullanıcıya gider.
//!
//! Kural: bir parola yalnızca **o hostun** parola sorusuna ve **bir kez**
//! verilir. Atlama sunucusunun ya da başka bir hostun sorusuna verilmez;
//! yanlışsa ikinci deneme kullanıcıya sorulur.
//!
//! Anahtar parolası kasada yoksa (ya da kasadaki kabul edilmediyse) ve
//! kaydedileceği yer belliyse (`learn_passphrase`), soru terminal yerine
//! uygulamanın penceresinde sorulur; kullanıcı isterse kasaya yazılır.

use crate::vault::Secret;

/// Yardımcının bağlanacağı soket (ortam değişkeni).
pub const ENV_SOCKET: &str = "SSHALPEREN_ASKPASS_SOCKET";
/// Oturumu tanıtan tek kullanımlık olmayan, tahmin edilemez belirteç.
pub const ENV_TOKEN: &str = "SSHALPEREN_ASKPASS_TOKEN";
/// Terminali olmayan oturum (SFTP, ADR 0011): her soru uygulamanın
/// penceresinde sorulur; yardımcı uzun bekler ve terminale düşmez.
pub const ENV_NO_TTY: &str = "SSHALPEREN_ASKPASS_NO_TTY";
/// Bir sorunun en fazla uzunluğu (bayt).
pub const MAX_PROMPT: usize = 4096;
/// Belirteç uzunluğu sınırı (bayt).
pub const MAX_TOKEN: usize = 128;

/// Uygulamanın cevabı: ilk bayt.
pub const REPLY_SECRET: u8 = b'S';
pub const REPLY_TTY: u8 = b'T';

#[derive(Debug, Clone)]
struct Answer {
    /// Sorunun tam hâli (küçük harf, sondaki boşluklar atılmış) ya da
    /// klavye etkileşimli soruların `ssh`nin eklediği önek.
    exact: String,
    /// Aynı cevabın verilebileceği diğer tam sorular (config hostunun birden
    /// çok olası anahtar dosyası; `with_passphrase_any`).
    also: Vec<String>,
    prefix: Option<String>,
    secret: Secret,
    used: bool,
}

impl Answer {
    fn is_for(&self, prompt: &str) -> bool {
        prompt == self.exact || self.also.iter().any(|a| a == prompt)
    }

    fn take(&mut self, prompt: &str) -> Option<Secret> {
        let matches = self.is_for(prompt)
            || self
                .prefix
                .as_deref()
                .is_some_and(|p| prompt.starts_with(p) && prompt.contains("password"));
        if self.used || !matches {
            return None;
        }
        self.used = true;
        Some(self.secret.clone())
    }
}

/// Bir oturumda verilecek cevaplar.
#[derive(Debug, Clone, Default)]
pub struct AskpassPlan {
    password: Option<Answer>,
    passphrase: Option<Answer>,
    /// `ssh-keygen -p`nin yeni parola soruları (iki kez sorar).
    new_passphrase: Vec<Answer>,
    learn: Option<Learn>,
}

/// Uygulamanın sorup kasaya kaydedebileceği anahtar parolası sorusu.
#[derive(Debug, Clone)]
struct Learn {
    /// Pencerede sorulabilecek tam sorular (bir ya da daha çok anahtar yolu).
    exact: Vec<String>,
    /// Son eşleşen soru (girilen parola ona bağlanır).
    last: Option<String>,
    /// Bu bağlantıda pencerede kaç kez soruldu.
    asked: u32,
}

/// `ssh`nin anahtar dosyası parolası sorusu (`Enter passphrase for key '…': `).
/// Yardımcı bu soruda uygulamanın cevabını uzun bekler (pencere açılabilir).
pub fn is_key_passphrase_prompt(prompt: &str) -> bool {
    prompt
        .trim_start()
        .to_lowercase()
        .starts_with("enter passphrase for key '")
}

fn passphrase_prompt(key_path: &str) -> String {
    let key_path: String = key_path.chars().take(100).collect();
    format!("enter passphrase for key '{key_path}':").to_lowercase()
}

impl AskpassPlan {
    pub fn is_empty(&self) -> bool {
        self.password.is_none() && self.passphrase.is_none() && self.new_passphrase.is_empty()
    }

    /// `user@host` için parola. `ssh` (OpenSSH 10) soruyu `"%s@%s's password: "`
    /// ya da klavye etkileşimlide `"(user@host) Password:"` biçiminde sorar.
    pub fn with_password(mut self, user: &str, host: &str, secret: Secret) -> Self {
        let target = format!("{user}@{host}").to_lowercase();
        self.password = Some(Answer {
            exact: format!("{target}'s password:"),
            also: Vec::new(),
            prefix: Some(format!("({target}) ")),
            secret,
            used: false,
        });
        self
    }

    /// Anahtar dosyasının parolası: `"Enter passphrase for key '%.100s': "`
    /// (`ssh` yolu 100 karakterde keser).
    pub fn with_passphrase(self, key_path: &str, secret: Secret) -> Self {
        self.with_passphrase_any(&[key_path.to_string()], secret)
    }

    /// Hangisinin sorulacağı önceden bilinmeyen anahtar dosyaları (config
    /// hostunun `IdentityFile`/varsayılan anahtarları, `ssh -G`den): parola
    /// bunlardan ilk sorulanına bir kez verilir. Boş listede değişmez.
    pub fn with_passphrase_any(mut self, key_paths: &[String], secret: Secret) -> Self {
        let mut prompts = key_paths.iter().map(|p| passphrase_prompt(p));
        if let Some(exact) = prompts.next() {
            self.passphrase = Some(Answer {
                exact,
                also: prompts.collect(),
                prefix: None,
                secret,
                used: false,
            });
        }
        self
    }

    /// `ssh-keygen -y`nin sorusu: `Enter passphrase for "<yol>": `. Yalnızca
    /// o tek `ssh-keygen` sürecine verilen belirteçle kullanılır.
    pub fn with_keygen_passphrase(mut self, key_path: &str, secret: Secret) -> Self {
        self.passphrase = Some(Answer {
            exact: format!("enter passphrase for \"{key_path}\":").to_lowercase(),
            also: Vec::new(),
            prefix: None,
            secret,
            used: false,
        });
        self
    }

    /// `ssh-keygen -p` ile anahtara konacak yeni parola. Soru yolu içermez;
    /// yalnızca o tek `ssh-keygen` sürecine verilen belirteçle kullanılır.
    /// İki soruya (yeni parola, tekrarı) birer kez verilir.
    pub fn with_keygen_new_passphrase(mut self, secret: Secret) -> Self {
        self.new_passphrase = [
            "enter new passphrase (empty for no passphrase):",
            "enter same passphrase again:",
        ]
        .into_iter()
        .map(|exact| Answer {
            exact: exact.into(),
            also: Vec::new(),
            prefix: None,
            secret: secret.clone(),
            used: false,
        })
        .collect();
        self
    }

    /// Bu anahtarın parolası kasada yoksa ya da kabul edilmezse pencerede
    /// sorulabilir (kaydedileceği yer uygulamada bellidir).
    pub fn learn_passphrase(self, key_path: &str) -> Self {
        self.learn_passphrase_any(&[key_path.to_string()])
    }

    /// `learn_passphrase`, birden çok olası anahtar dosyası için.
    pub fn learn_passphrase_any(mut self, key_paths: &[String]) -> Self {
        if !key_paths.is_empty() {
            self.learn = Some(Learn {
                exact: key_paths.iter().map(|p| passphrase_prompt(p)).collect(),
                last: None,
                asked: 0,
            });
        }
        self
    }

    /// Kasanın cevaplamadığı soru pencerede sorulacak anahtar parolası mı?
    /// Öyleyse bu bağlantıda önceki deneme sayısı (kasadan verilen dahil):
    /// `0` ilk soru, fazlası "parola kabul edilmedi" demektir.
    pub fn learn_attempt(&mut self, prompt: &str) -> Option<u32> {
        let lower = prompt.trim().to_lowercase();
        let learn = self.learn.as_mut()?;
        if !learn.exact.contains(&lower) {
            return None;
        }
        learn.last = Some(lower.clone());
        let from_vault = self
            .passphrase
            .as_ref()
            .is_some_and(|a| a.used && a.is_for(&lower));
        let prior = learn.asked + u32::from(from_vault);
        learn.asked += 1;
        Some(prior)
    }

    /// Pencerede girilen parola: yeniden bağlanınca kasadan verilir gibi
    /// kullanılsın (bu cevap zaten verildi).
    pub fn remember_passphrase(&mut self, secret: Secret) {
        if let Some(learn) = &self.learn {
            let exact = learn
                .last
                .clone()
                .or_else(|| learn.exact.first().cloned())
                .unwrap_or_default();
            self.passphrase = Some(Answer {
                exact,
                also: learn.exact.clone(),
                prefix: None,
                secret,
                used: true,
            });
        }
    }

    /// Yeniden bağlanırken: her cevap bir kez daha verilebilir.
    pub fn rearm(&mut self) {
        for a in [&mut self.password, &mut self.passphrase]
            .into_iter()
            .flatten()
        {
            a.used = false;
        }
        if let Some(learn) = &mut self.learn {
            learn.asked = 0;
        }
    }

    /// Soruya kasadan verilecek değer; `None` ise kullanıcıya sorulur.
    pub fn answer(&mut self, prompt: &str) -> Option<Secret> {
        let lower = prompt.trim().to_lowercase();
        if lower.contains("passphrase") {
            if let Some(secret) = self
                .new_passphrase
                .iter_mut()
                .find_map(|answer| answer.take(&lower))
            {
                return Some(secret);
            }
            return self.passphrase.as_mut()?.take(&lower);
        }
        if lower.contains("password") {
            return self.password.as_mut()?.take(&lower);
        }
        None
    }
}

/// `ssh`nin bilinmeyen host anahtarı sorusu. Uygulama bunu terminal yerine
/// bir onay penceresinde sorar; cevap yalnızca kullanıcının tıklamasıyla
/// verilir (host anahtarı denetimi gevşetilmez).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyQuestion {
    /// `ssh`nin yazdığı host (ör. `[10.0.0.5]:2222` ya da `web.example.com`).
    pub host: Option<String>,
    /// Anahtar türü (ör. `ED25519`).
    pub key_type: Option<String>,
    /// `SHA256:…`
    pub fingerprint: Option<String>,
    /// Sorunun tamamı (pencerede de gösterilir).
    pub text: String,
}

/// Onaylanınca `ssh`ye verilecek cevaplar.
pub const HOST_KEY_ACCEPT: &str = "yes";
pub const HOST_KEY_REJECT: &str = "no";

impl HostKeyQuestion {
    /// OpenSSH 10 biçimi:
    /// ```text
    /// The authenticity of host 'web (10.0.0.5)' can't be established.
    /// ED25519 key fingerprint is: SHA256:…
    /// This key is not known by any other names.
    /// Are you sure you want to continue connecting (yes/no/[fingerprint])?
    /// ```
    /// Son satır bu soru değilse `None` (ör. "Please type 'yes'…" ya da başka
    /// sorular terminale gider).
    pub fn parse(prompt: &str) -> Option<Self> {
        let text = prompt.trim();
        let last = text.lines().last()?.trim();
        if !last.starts_with("Are you sure you want to continue connecting (yes/no") {
            return None;
        }
        let host = text
            .split_once("authenticity of host '")
            .and_then(|(_, rest)| rest.split_once('\''))
            .map(|(host, _)| host.to_string());
        let (key_type, fingerprint) = text
            .lines()
            .find_map(|line| {
                let (kind, rest) = line.split_once(" key fingerprint is")?;
                // Eski sürümler "fingerprint is SHA256:….": sondaki nokta atılır.
                let fp = rest.trim_start_matches(':').trim().trim_end_matches('.');
                Some((
                    Some(kind.trim().to_string()),
                    (!fp.is_empty()).then(|| fp.to_string()),
                ))
            })
            .unwrap_or((None, None));
        Some(Self {
            host,
            key_type,
            fingerprint,
            text: text.to_string(),
        })
    }
}

/// Terminalde sorulurken yazılan gizlensin mi? Parola/anahtar parolası
/// gizlenir; host anahtarı onayı gibi sorular görünür yazılır.
pub fn hides_input(prompt: &str) -> bool {
    let lower = prompt.to_lowercase();
    ["password", "passphrase", "pin", "otp", "verification code"]
        .iter()
        .any(|w| lower.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_key_question_is_parsed() {
        let prompt = "The authenticity of host '[127.0.0.1]:22999 ([127.0.0.1]:22999)' can't be established.\n\
                      ED25519 key fingerprint is: SHA256:4wt6eD5hV7LqF7vH7rgL3xTqCRTCS1SoqlVRZuB/9aY\n\
                      This key is not known by any other names.\n\
                      Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        let q = HostKeyQuestion::parse(prompt).unwrap();
        assert_eq!(
            q.host.as_deref(),
            Some("[127.0.0.1]:22999 ([127.0.0.1]:22999)")
        );
        assert_eq!(q.key_type.as_deref(), Some("ED25519"));
        assert_eq!(
            q.fingerprint.as_deref(),
            Some("SHA256:4wt6eD5hV7LqF7vH7rgL3xTqCRTCS1SoqlVRZuB/9aY")
        );
        // Eski biçim ("is SHA256").
        let old = "ECDSA key fingerprint is SHA256:abc.\nAre you sure you want to continue connecting (yes/no)? ";
        assert_eq!(
            HostKeyQuestion::parse(old).unwrap().fingerprint.as_deref(),
            Some("SHA256:abc")
        );
        assert!(HostKeyQuestion::parse("root@web's password: ").is_none());
        assert!(HostKeyQuestion::parse("Please type 'yes', 'no' or the fingerprint: ").is_none());
    }

    fn plan() -> AskpassPlan {
        AskpassPlan::default()
            .with_password("root", "Web.example.com", Secret::new("pw"))
            .with_passphrase("/run/user/1000/sshalperen/key-1", Secret::new("pp"))
    }

    #[test]
    fn password_only_for_its_host_and_once() {
        let mut p = plan();
        assert!(p.answer("ops@bastion's password: ").is_none());
        // Adı hedefi içeren başka bir host parolayı alamaz.
        assert!(p.answer("root@web.example.com.evil's password: ").is_none());
        assert!(p.answer("xroot@web.example.com's password: ").is_none());
        assert!(p.answer("(root@web.example.com.evil) Password: ").is_none());
        assert_eq!(
            p.answer("root@web.example.com's password: ")
                .unwrap()
                .expose(),
            "pw"
        );
        assert!(p.answer("root@web.example.com's password: ").is_none());
        p.rearm();
        assert!(p.answer("root@web.example.com's password: ").is_some());
    }

    #[test]
    fn keyboard_interactive_prompt() {
        let mut p = plan();
        assert!(p.answer("(root@web.example.com) Password: ").is_some());
    }

    #[test]
    fn host_key_question_goes_to_user() {
        let mut p = plan();
        let q = "The authenticity of host 'web.example.com' can't be established.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ";
        assert!(p.answer(q).is_none());
        assert!(!hides_input(q));
        assert!(hides_input("root@x's password: "));
    }

    #[test]
    fn learning_passphrase_counts_attempts() {
        let path = "/run/user/1000/sshalperen/key-1";
        let prompt = format!("Enter passphrase for key '{path}': ");
        // Kasada yok: ilk soru pencerede (0), yanlışsa ikinci (1).
        let mut p = AskpassPlan::default().learn_passphrase(path);
        assert_eq!(p.answer(&prompt), None);
        assert_eq!(p.learn_attempt(&prompt), Some(0));
        assert_eq!(p.learn_attempt(&prompt), Some(1));
        assert_eq!(p.learn_attempt("Enter passphrase for key '/other': "), None);
        // Girilen parola yeniden bağlanınca kasadan verilir.
        p.remember_passphrase(Secret::new("pp"));
        p.rearm();
        assert_eq!(
            p.answer(&prompt).map(|s| s.expose().to_string()),
            Some("pp".into())
        );

        // Kasadaki yanlışsa: ikinci soru pencerede, "kabul edilmedi" (1).
        let mut p = AskpassPlan::default()
            .with_passphrase(path, Secret::new("eski"))
            .learn_passphrase(path);
        assert!(p.answer(&prompt).is_some());
        assert_eq!(p.answer(&prompt), None);
        assert_eq!(p.learn_attempt(&prompt), Some(1));
        assert!(is_key_passphrase_prompt(&prompt));
        assert!(!is_key_passphrase_prompt("root@h's password: "));
    }

    #[test]
    fn passphrase_for_any_of_known_key_files() {
        let paths = vec![
            "/home/u/.ssh/id_rsa".to_string(),
            "/home/u/.ssh/id_ed25519".to_string(),
        ];
        let mut p = AskpassPlan::default().with_passphrase_any(&paths, Secret::new("pp"));
        assert!(p.answer("Enter passphrase for key '/tmp/evil': ").is_none());
        assert_eq!(
            p.answer("Enter passphrase for key '/home/u/.ssh/id_ed25519': ")
                .map(|s| s.expose().to_string()),
            Some("pp".into())
        );
        // Bir kez.
        assert!(
            p.answer("Enter passphrase for key '/home/u/.ssh/id_rsa': ")
                .is_none()
        );

        let mut p = AskpassPlan::default().learn_passphrase_any(&paths);
        let prompt = "Enter passphrase for key '/home/u/.ssh/id_ed25519': ";
        assert_eq!(p.learn_attempt(prompt), Some(0));
        assert_eq!(p.learn_attempt("Enter passphrase for key '/x': "), None);
        p.remember_passphrase(Secret::new("yeni"));
        p.rearm();
        assert!(p.answer(prompt).is_some());
        assert!(
            AskpassPlan::default()
                .learn_passphrase_any(&[])
                .learn_attempt(prompt)
                .is_none()
        );
    }

    #[test]
    fn keygen_passphrase_prompt() {
        // OpenSSH 10 ssh-keygen -y sorusu (gerçek çıktıdan).
        let mut p =
            AskpassPlan::default().with_keygen_passphrase("/run/x/imp-1", Secret::new("pp"));
        assert!(
            p.answer("Enter passphrase for \"/run/x/other\": ")
                .is_none()
        );
        assert!(
            p.answer("Enter passphrase for \"/run/x/imp-1\": ")
                .is_some()
        );
    }

    #[test]
    fn keygen_new_passphrase_prompts() {
        // OpenSSH 10 ssh-keygen -p soruları (gerçek çıktıdan); her biri bir kez.
        let mut p = AskpassPlan::default().with_keygen_new_passphrase(Secret::new("yeni"));
        assert!(!p.is_empty());
        let first = "Enter new passphrase (empty for no passphrase): ";
        let again = "Enter same passphrase again: ";
        assert_eq!(p.answer(first).unwrap().expose(), "yeni");
        assert_eq!(p.answer(again).unwrap().expose(), "yeni");
        assert!(p.answer(first).is_none());
        assert!(p.answer(again).is_none());
        assert!(p.answer("Enter passphrase for \"/run/x/k\": ").is_none());
        assert!(p.answer("root@h's password: ").is_none());
    }

    #[test]
    fn passphrase_matches_key_path() {
        let mut p = plan();
        assert!(
            p.answer("Enter passphrase for key '/home/u/.ssh/id': ")
                .is_none()
        );
        assert_eq!(
            p.answer("Enter passphrase for key '/run/user/1000/sshalperen/key-1': ")
                .unwrap()
                .expose(),
            "pp"
        );
    }
}
