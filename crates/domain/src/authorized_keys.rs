//! Genel anahtarı sunucunun `~/.ssh/authorized_keys` dosyasına ekleme
//! ("Sunucuya yükle…", ADR 0020) için saf kurallar: eklenecek satırın
//! doğrulanması, satırın dosyada zaten olup olmadığı ve sona eklenecek baytlar.
//! Dosya SFTP ile okunup yalnızca sonuna eklenir; uzak kabuk kullanılmaz.

use thiserror::Error;

/// Sunucudan okunacak `authorized_keys` için üst sınır.
pub const MAX_FILE: u64 = 1024 * 1024;

/// Kabul edilen anahtar türleri (OpenSSH).
const TYPES: &[&str] = &[
    "ssh-ed25519",
    "ssh-rsa",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum KeyLineError {
    #[error("genel anahtar tanınmadı")]
    Unrecognized,
}

/// Doğrulanmış genel anahtar satırı: `tür veri [açıklama]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyLine {
    kind: String,
    blob: String,
    comment: Option<String>,
}

impl KeyLine {
    /// Kasadaki genel anahtar metninden. Tek satır olmalı; seçenek öneki
    /// (`command=…`) kabul edilmez; açıklamada denetim karakteri olamaz.
    pub fn parse(public_key: &str) -> Result<Self, KeyLineError> {
        let text = public_key.trim();
        if text.is_empty() || text.chars().any(char::is_control) {
            return Err(KeyLineError::Unrecognized);
        }
        let mut parts = text.splitn(3, ' ');
        let kind = parts.next().unwrap_or_default();
        let blob = parts.next().unwrap_or_default();
        let comment = parts.next().map(str::trim).filter(|c| !c.is_empty());
        let blob_ok = !blob.is_empty()
            && blob.len() <= 16 * 1024
            && blob
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
        if !TYPES.contains(&kind) || !blob_ok {
            return Err(KeyLineError::Unrecognized);
        }
        Ok(Self {
            kind: kind.to_string(),
            blob: blob.to_string(),
            comment: comment.map(str::to_string),
        })
    }

    /// Dosyaya yazılacak satır (satır sonu olmadan).
    pub fn line(&self) -> String {
        match &self.comment {
            Some(c) => format!("{} {} {c}", self.kind, self.blob),
            None => format!("{} {}", self.kind, self.blob),
        }
    }

    /// Dosyada aynı anahtar (tür + veri) var mı? Seçenekli satırlar ve
    /// açıklama farkı da sayılır; yorum satırları sayılmaz.
    pub fn is_in(&self, authorized_keys: &[u8]) -> bool {
        let text = String::from_utf8_lossy(authorized_keys);
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .any(|l| {
                let words: Vec<&str> = l.split_whitespace().collect();
                words
                    .windows(2)
                    .any(|w| w[0] == self.kind && w[1] == self.blob)
            })
    }

    /// `existing` içeriğinin sonuna eklenecek baytlar: dosya satır sonuyla
    /// bitmiyorsa önce bir satır sonu.
    pub fn append_to(&self, existing: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        if existing.last().is_some_and(|&b| b != b'\n') {
            out.push(b'\n');
        }
        out.extend_from_slice(self.line().as_bytes());
        out.push(b'\n');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGx0 alperen@dizüstü";

    #[test]
    fn parses_and_normalizes() {
        let k = KeyLine::parse(&format!("  {KEY}\n")).unwrap();
        assert_eq!(k.line(), KEY);
        let bare = KeyLine::parse("ssh-rsa AAAAB3Nza==").unwrap();
        assert_eq!(bare.line(), "ssh-rsa AAAAB3Nza==");
    }

    #[test]
    fn rejects_injection_and_garbage() {
        for bad in [
            "",
            "command=\"rm -rf ~\" ssh-ed25519 AAAA",
            "ssh-ed25519 AAAA\nssh-rsa BBBB",
            "ssh-ed25519 AAAA yorum\u{1b}[31m",
            "ssh-ed25519 AA;AA",
            "ssh-dss AAAA",
            "ssh-ed25519",
        ] {
            assert!(KeyLine::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn detects_existing_key() {
        let k = KeyLine::parse(KEY).unwrap();
        assert!(!k.is_in(b""));
        assert!(k.is_in(b"ssh-rsa X\nssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGx0 baska\n"));
        assert!(k.is_in(b"from=\"10.0.0.0/8\" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGx0\n"));
        assert!(!k.is_in(b"# ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGx0\n"));
        assert!(!k.is_in(b"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGx1\n"));
    }

    #[test]
    fn appends_on_its_own_line() {
        let k = KeyLine::parse("ssh-ed25519 AAAA").unwrap();
        assert_eq!(k.append_to(b""), b"ssh-ed25519 AAAA\n");
        assert_eq!(k.append_to(b"ssh-rsa B\n"), b"ssh-ed25519 AAAA\n");
        assert_eq!(k.append_to(b"ssh-rsa B"), b"\nssh-ed25519 AAAA\n");
    }
}
