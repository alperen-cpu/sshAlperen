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

use crate::vault::Secret;

/// Yardımcının bağlanacağı soket (ortam değişkeni).
pub const ENV_SOCKET: &str = "SSHALPEREN_ASKPASS_SOCKET";
/// Oturumu tanıtan tek kullanımlık olmayan, tahmin edilemez belirteç.
pub const ENV_TOKEN: &str = "SSHALPEREN_ASKPASS_TOKEN";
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
    prefix: Option<String>,
    secret: Secret,
    used: bool,
}

impl Answer {
    fn take(&mut self, prompt: &str) -> Option<Secret> {
        let matches = prompt == self.exact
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
}

impl AskpassPlan {
    pub fn is_empty(&self) -> bool {
        self.password.is_none() && self.passphrase.is_none()
    }

    /// `user@host` için parola. `ssh` (OpenSSH 10) soruyu `"%s@%s's password: "`
    /// ya da klavye etkileşimlide `"(user@host) Password:"` biçiminde sorar.
    pub fn with_password(mut self, user: &str, host: &str, secret: Secret) -> Self {
        let target = format!("{user}@{host}").to_lowercase();
        self.password = Some(Answer {
            exact: format!("{target}'s password:"),
            prefix: Some(format!("({target}) ")),
            secret,
            used: false,
        });
        self
    }

    /// Anahtar dosyasının parolası: `"Enter passphrase for key '%.100s': "`
    /// (`ssh` yolu 100 karakterde keser).
    pub fn with_passphrase(mut self, key_path: &str, secret: Secret) -> Self {
        let key_path: String = key_path.chars().take(100).collect();
        self.passphrase = Some(Answer {
            exact: format!("enter passphrase for key '{key_path}':").to_lowercase(),
            prefix: None,
            secret,
            used: false,
        });
        self
    }

    /// `ssh-keygen -y`nin sorusu: `Enter passphrase for "<yol>": `. Yalnızca
    /// o tek `ssh-keygen` sürecine verilen belirteçle kullanılır.
    pub fn with_keygen_passphrase(mut self, key_path: &str, secret: Secret) -> Self {
        self.passphrase = Some(Answer {
            exact: format!("enter passphrase for \"{key_path}\":").to_lowercase(),
            prefix: None,
            secret,
            used: false,
        });
        self
    }

    /// Yeniden bağlanırken: her cevap bir kez daha verilebilir.
    pub fn rearm(&mut self) {
        for a in [&mut self.password, &mut self.passphrase]
            .into_iter()
            .flatten()
        {
            a.used = false;
        }
    }

    /// Soruya kasadan verilecek değer; `None` ise kullanıcıya sorulur.
    pub fn answer(&mut self, prompt: &str) -> Option<Secret> {
        let lower = prompt.trim().to_lowercase();
        if lower.contains("passphrase") {
            return self.passphrase.as_mut()?.take(&lower);
        }
        if lower.contains("password") {
            return self.password.as_mut()?.take(&lower);
        }
        None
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
