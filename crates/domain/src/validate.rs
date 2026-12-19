//! Dışarıdan gelen metinler için doğrulanmış tipler.
//!
//! Hepsinin ortak kuralları:
//! - boş olamaz, uzunluk sınırı vardır;
//! - boşluk ya da kontrol karakteri içeremez;
//! - `-` ile başlayamaz: aksi halde `ssh`ye argüman olarak verildiğinde seçenek
//!   gibi yorumlanabilirdi (ör. `-oProxyCommand=...` ile komut çalıştırma).
//!   Komut satırında ayrıca `--` ayracı kullanılır; bu, ikinci savunma hattıdır.

use std::fmt;
use std::num::NonZeroU16;
use std::str::FromStr;

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ValidationError {
    #[error("boş olamaz")]
    Empty,
    #[error("en fazla {max} karakter olabilir")]
    TooLong { max: usize },
    #[error("'-' ile başlayamaz")]
    LeadingDash,
    #[error("geçersiz karakter: {0:?}")]
    InvalidChar(char),
    #[error("joker karakter (*, ?, !) içeremez")]
    Wildcard,
    #[error("geçersiz port: {0:?}")]
    InvalidPort(String),
    #[error("kapanmamış IPv6 köşeli parantezi")]
    UnclosedBracket,
    #[error("tam yol olmalı (/ ya da ~/ ile başlamalı)")]
    NotAbsolutePath,
}

fn check_common(s: &str, max: usize) -> Result<(), ValidationError> {
    if s.is_empty() {
        return Err(ValidationError::Empty);
    }
    if s.chars().count() > max {
        return Err(ValidationError::TooLong { max });
    }
    if s.starts_with('-') {
        return Err(ValidationError::LeadingDash);
    }
    if let Some(c) = s.chars().find(|c| c.is_whitespace() || c.is_control()) {
        return Err(ValidationError::InvalidChar(c));
    }
    Ok(())
}

/// Sekmeye kullanıcının verdiği ad: kırpılır, boşsa `None` (sunucunun adı
/// kullanılır); en çok 60 karakter, kontrol karakteri atılır. Yalnızca
/// arayüzde gösterilir, komut satırına girmez.
pub fn tab_label(s: &str) -> Option<String> {
    let clean: String = s.chars().filter(|c| !c.is_control()).take(60).collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| clean.to_string())
}

/// Doğrulanmış metin tipleri için ortak arayüz.
macro_rules! string_newtype {
    ($(#[$meta:meta])* $name:ident, $validate:path) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Result<Self, ValidationError> {
                let s = s.into();
                $validate(&s)?;
                Ok(Self(s))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = ValidationError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::new(s)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_newtype!(
    /// `~/.ssh/config` içindeki somut bir `Host` adı (joker desen değil).
    HostAlias,
    validate_alias
);
string_newtype!(
    /// Uzak kullanıcı adı. `ssh -l` ile ayrı bir argüman olarak verilir.
    Username,
    validate_username
);
string_newtype!(
    /// Alan adı, IPv4 ya da (köşeli parantezsiz) IPv6 adresi.
    Hostname,
    validate_hostname
);

fn validate_alias(s: &str) -> Result<(), ValidationError> {
    check_common(s, 255)?;
    if s.contains(['*', '?', '!']) {
        return Err(ValidationError::Wildcard);
    }
    Ok(())
}

fn validate_username(s: &str) -> Result<(), ValidationError> {
    check_common(s, 256)
}

fn validate_hostname(s: &str) -> Result<(), ValidationError> {
    check_common(s, 253)?;
    // Harf, rakam ve alan adı/IPv6 için gereken birkaç işaret dışında hiçbir şey.
    match s
        .chars()
        .find(|c| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '%')))
    {
        Some(c) => Err(ValidationError::InvalidChar(c)),
        None => Ok(()),
    }
}

/// SSH kimlik (özel anahtar) dosyasının **yolu**; bu dosyanın içeriği okunmaz,
/// saklanmaz (kasaya alınan anahtarlar ayrıdır: ADR 0007). `ssh -i` ile ayrı bir argüman olarak verilir; `~/`
/// ile başlayan yolu OpenSSH genişletir. Boşluk içerebilir (kabuk yok).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IdentityFile(String);

impl IdentityFile {
    pub const MAX_LEN: usize = 4096;

    pub fn new(s: &str) -> Result<Self, ValidationError> {
        let s = s.trim();
        if s.is_empty() {
            return Err(ValidationError::Empty);
        }
        if s.len() > Self::MAX_LEN {
            return Err(ValidationError::TooLong { max: Self::MAX_LEN });
        }
        if let Some(c) = s.chars().find(|c| c.is_control()) {
            return Err(ValidationError::InvalidChar(c));
        }
        if !(s.starts_with('/') || s.starts_with("~/")) {
            return Err(ValidationError::NotAbsolutePath);
        }
        Ok(Self(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IdentityFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// 1–65535 arası TCP portu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Port(NonZeroU16);

impl Port {
    pub fn get(self) -> u16 {
        self.0.get()
    }
}

impl FromStr for Port {
    type Err = ValidationError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse::<NonZeroU16>()
            .map(Port)
            .map_err(|_| ValidationError::InvalidPort(s.to_string()))
    }
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_option_injection() {
        assert_eq!(
            HostAlias::new("-oProxyCommand=sh"),
            Err(ValidationError::LeadingDash)
        );
        assert_eq!(Username::new("-l"), Err(ValidationError::LeadingDash));
        assert_eq!(Hostname::new("-x"), Err(ValidationError::LeadingDash));
    }

    #[test]
    fn rejects_whitespace_control_and_empty() {
        assert_eq!(HostAlias::new(""), Err(ValidationError::Empty));
        assert_eq!(
            HostAlias::new("a b"),
            Err(ValidationError::InvalidChar(' '))
        );
        assert_eq!(
            Username::new("x\n"),
            Err(ValidationError::InvalidChar('\n'))
        );
    }

    #[test]
    fn alias_rejects_wildcards() {
        assert_eq!(HostAlias::new("*.prod"), Err(ValidationError::Wildcard));
        assert!(HostAlias::new("web-1.prod").is_ok());
    }

    #[test]
    fn hostname_charset_and_length() {
        assert!(Hostname::new("db.example.com").is_ok());
        assert!(Hostname::new("fe80::1%eth0").is_ok());
        assert_eq!(Hostname::new("a;b"), Err(ValidationError::InvalidChar(';')));
        assert_eq!(
            Hostname::new("a".repeat(254)),
            Err(ValidationError::TooLong { max: 253 })
        );
    }

    #[test]
    fn identity_file_paths() {
        assert!(IdentityFile::new("~/.ssh/id_ed25519").is_ok());
        assert_eq!(
            IdentityFile::new(" /home/a/my keys/id ").unwrap().as_str(),
            "/home/a/my keys/id"
        );
        assert_eq!(
            IdentityFile::new("-oProxyCommand=x"),
            Err(ValidationError::NotAbsolutePath)
        );
        assert_eq!(
            IdentityFile::new("id_rsa"),
            Err(ValidationError::NotAbsolutePath)
        );
        assert_eq!(
            IdentityFile::new("/a\nb"),
            Err(ValidationError::InvalidChar('\n'))
        );
    }

    #[test]
    fn port_range() {
        assert_eq!("22".parse::<Port>().map(Port::get), Ok(22));
        assert!("0".parse::<Port>().is_err());
        assert!("65536".parse::<Port>().is_err());
        assert!("ssh".parse::<Port>().is_err());
    }

    #[test]
    fn tab_labels_are_trimmed_and_bounded() {
        assert_eq!(tab_label("  canlı db  "), Some("canlı db".into()));
        assert_eq!(tab_label("   "), None);
        assert_eq!(tab_label("a\u{1b}b"), Some("ab".into()));
        assert_eq!(
            tab_label(&"x".repeat(100)).map(|s| s.chars().count()),
            Some(60)
        );
    }
}
