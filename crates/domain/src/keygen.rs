//! `ssh-keygen` komutları ve çıktılarının okunması (ADR 0007).
//!
//! Anahtar biçimlerini kendimiz çözmeyiz; üretme, parmak izi ve genel anahtar
//! OpenSSH'nin kendi aracına yaptırılır. Anahtar, uygulamanın çalışma
//! dizininde geçici bir dosyadır ([`RuntimePath`]); parola hiçbir zaman komut
//! satırına yazılmaz (başka kullanıcılar `ps` ile görebilir): gerekiyorsa
//! askpass köprüsüyle verilir (`askpass::AskpassPlan::with_keygen_passphrase`).

use crate::library::HostLabel;
use crate::session::{CommandLine, Programs, RuntimePath};

/// İçe aktarılacak anahtar metni için üst sınır (bayt).
pub const MAX_KEY_LEN: usize = 64 * 1024;

/// Yeni Ed25519 anahtar, parolasız (kasa zaten şifreli).
pub fn generate(programs: &Programs, path: &RuntimePath, comment: &HostLabel) -> CommandLine {
    CommandLine::new(vec![
        programs.ssh_keygen.clone(),
        "-q".into(),
        "-t".into(),
        "ed25519".into(),
        "-N".into(),
        String::new(),
        "-C".into(),
        comment.to_string(),
        "-f".into(),
        path.as_str().into(),
    ])
}

/// Parolasız anahtara parola koyar. Yeni parola komut satırında değil,
/// askpass köprüsüyle verilir (`AskpassPlan::with_keygen_new_passphrase`);
/// eski parola boş olduğu için sorulmaz.
pub fn set_passphrase(programs: &Programs, path: &RuntimePath) -> CommandLine {
    CommandLine::new(vec![
        programs.ssh_keygen.clone(),
        "-q".into(),
        "-p".into(),
        "-f".into(),
        path.as_str().into(),
    ])
}

/// Parmak izi; şifreli anahtarda da parola istemez.
pub fn fingerprint(programs: &Programs, path: &RuntimePath) -> CommandLine {
    CommandLine::new(vec![
        programs.ssh_keygen.clone(),
        "-l".into(),
        "-E".into(),
        "sha256".into(),
        "-f".into(),
        path.as_str().into(),
    ])
}

/// Genel anahtar. `with_passphrase`: anahtar şifreli ve parolası askpass ile
/// verilecek; değilse boş parolayla denenir (şifreliyse başarısız olur, soru
/// sorulmaz).
pub fn public_key(programs: &Programs, path: &RuntimePath, with_passphrase: bool) -> CommandLine {
    let mut argv = vec![programs.ssh_keygen.clone(), "-y".into()];
    if !with_passphrase {
        argv.extend(["-P".into(), String::new()]);
    }
    argv.extend(["-f".into(), path.as_str().into()]);
    CommandLine::new(argv)
}

/// `ssh-keygen -l` çıktısı: `256 SHA256:… yorum (ED25519)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint {
    pub fingerprint: String,
    pub algorithm: String,
}

impl Fingerprint {
    pub fn parse(output: &str) -> Option<Self> {
        let line = output.lines().next()?.trim();
        let mut parts = line.split_whitespace();
        parts.next()?.parse::<u32>().ok()?;
        let fingerprint = parts.next()?.to_string();
        if !fingerprint.starts_with("SHA256:") {
            return None;
        }
        let algorithm = line
            .rsplit_once('(')
            .and_then(|(_, rest)| rest.strip_suffix(')'))
            .filter(|a| a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))?
            .to_string();
        Some(Self {
            fingerprint,
            algorithm,
        })
    }
}

/// `ssh-keygen -y` çıktısından `authorized_keys` satırı.
pub fn parse_public_key(output: &str) -> Option<String> {
    let line = output.lines().next()?.trim();
    let mut parts = line.split_whitespace();
    let kind = parts.next()?;
    let blob = parts.next()?;
    let known = kind.starts_with("ssh-") || kind.starts_with("ecdsa-") || kind.starts_with("sk-");
    let base64 = blob
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='));
    (known && base64 && !line.chars().any(char::is_control)).then(|| line.to_string())
}

/// Metin bir özel anahtar gibi görünüyor mu? (Asıl doğrulamayı `ssh-keygen`
/// yapar; bu yalnızca açık hataları erkenden yakalar.)
pub fn looks_like_private_key(text: &str) -> bool {
    let t = text.trim();
    t.len() <= MAX_KEY_LEN && t.starts_with("-----BEGIN ") && t.contains("PRIVATE KEY-----")
}

/// Özel anahtar metnini ssh'nin okuyabileceği biçime getirir: Windows satır
/// sonları (`\r\n`) ve tek `\r`ler `\n` olur, baştaki ve sondaki boşluk
/// atılır, sona tek satır sonu eklenir. (Windows'tan gelen anahtarı ssh
/// "error in libcrypto" diyerek okumaz.)
pub fn normalize_private_key(text: &str) -> zeroize::Zeroizing<String> {
    let mut out = zeroize::Zeroizing::new(String::with_capacity(text.len() + 1));
    let mut chars = text.trim().chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() != Some(&'\n') {
                out.push('\n');
            }
        } else {
            out.push(c);
        }
    }
    out.push('\n');
    out
}

/// Metinde Windows satır sonu var mı?
pub fn has_carriage_returns(text: &[u8]) -> bool {
    text.contains(&b'\r')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs() -> Programs {
        Programs {
            ssh: "/usr/bin/ssh".into(),
            ssh_keygen: "/usr/bin/ssh-keygen".into(),
            shell: "/bin/sh".into(),
        }
    }

    #[test]
    fn commands_never_carry_passphrase() {
        let path = RuntimePath::new("/run/user/1/sshalperen/9/k").unwrap();
        let label = HostLabel::new("iş anahtarı").unwrap();
        assert_eq!(
            generate(&programs(), &path, &label).argv(),
            [
                "/usr/bin/ssh-keygen",
                "-q",
                "-t",
                "ed25519",
                "-N",
                "",
                "-C",
                "iş anahtarı",
                "-f",
                "/run/user/1/sshalperen/9/k"
            ]
        );
        assert_eq!(
            public_key(&programs(), &path, true).argv(),
            [
                "/usr/bin/ssh-keygen",
                "-y",
                "-f",
                "/run/user/1/sshalperen/9/k"
            ]
        );
        assert_eq!(
            public_key(&programs(), &path, false).argv()[2..4],
            ["-P", ""]
        );
        assert_eq!(
            set_passphrase(&programs(), &path).argv(),
            [
                "/usr/bin/ssh-keygen",
                "-q",
                "-p",
                "-f",
                "/run/user/1/sshalperen/9/k"
            ]
        );
    }

    #[test]
    fn parses_outputs() {
        let fp = Fingerprint::parse("256 SHA256:hQPOyPhh/c9+eZ acik yorum (ED25519)\n").unwrap();
        assert_eq!(fp.fingerprint, "SHA256:hQPOyPhh/c9+eZ");
        assert_eq!(fp.algorithm, "ED25519");
        assert!(Fingerprint::parse("garbage").is_none());
        assert_eq!(
            parse_public_key("ssh-ed25519 AAAAC3Nza+/= yorum\n").as_deref(),
            Some("ssh-ed25519 AAAAC3Nza+/= yorum")
        );
        assert!(parse_public_key("Load key: incorrect passphrase").is_none());
        assert!(parse_public_key("ssh-ed25519 AAAA\u{1b}[31m").is_none());
    }

    #[test]
    fn private_key_shape() {
        assert!(looks_like_private_key(
            "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n"
        ));
        assert!(looks_like_private_key("-----BEGIN RSA PRIVATE KEY-----\n"));
        assert!(!looks_like_private_key("ssh-ed25519 AAAA"));
    }

    #[test]
    fn windows_line_endings_are_normalized() {
        let crlf =
            "-----BEGIN OPENSSH PRIVATE KEY-----\r\nabc\r\n-----END OPENSSH PRIVATE KEY-----\r\n";
        let lf = "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n";
        assert_eq!(normalize_private_key(crlf).as_str(), lf);
        assert_eq!(normalize_private_key(lf).as_str(), lf);
        assert_eq!(normalize_private_key(lf.trim_end()).as_str(), lf);
        assert_eq!(normalize_private_key("a\rb").as_str(), "a\nb\n");
        assert!(has_carriage_returns(crlf.as_bytes()));
        assert!(!has_carriage_returns(lf.as_bytes()));
    }
}
