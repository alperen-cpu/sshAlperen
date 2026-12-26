//! Yapay zekânın istediği dosya aktarımının kuralları (ADR 0029 eki): yolların
//! doğrulanması, bu bilgisayarda dokunulmayan yerler, kayıt metni. IO yoktur;
//! aktarım `app`teki `model::ai_transfer`dedir.

use std::path::{Component, Path};

use crate::ai::is_deceptive;

/// Tek dosyanın en büyük boyutu.
pub const MAX_FILE: u64 = 1024 * 1024 * 1024;

const MAX_PATH: usize = 4096;

/// Onay penceresinde olduğu gibi gösterilebilen dosya yolu: `/` ya da `~/` ile
/// başlar, bir dosya adıyla biter, `.`/`..` ve görünmeyen karakter içermez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePath(String);

impl FilePath {
    pub fn new(input: &str) -> Result<Self, String> {
        if input.len() > MAX_PATH {
            return Err("yol çok uzun".into());
        }
        if let Some(c) = input
            .chars()
            .find(|&c| c.is_control() || is_deceptive(c) || c == '\u{FFFD}')
        {
            return Err(format!("yolda geçersiz karakter var: {c:?}"));
        }
        let Some(rest) = input.strip_prefix("~/").or_else(|| input.strip_prefix('/')) else {
            return Err("tam yol olmalı (/ ya da ~/ ile başlamalı)".into());
        };
        if rest.is_empty() || rest.ends_with('/') {
            return Err("yol dosya adıyla bitmeli".into());
        }
        if rest
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.len() > 255 || p.trim() != p)
        {
            return Err("yol sade olmalı (., .., // ve ad başında/sonunda boşluk olmaz)".into());
        }
        Ok(Self(input.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `~/` ile başlıyorsa ev dizininden sonrası.
    pub fn in_home(&self) -> Option<&str> {
        self.0.strip_prefix("~/")
    }

    /// SFTP'ye verilecek yol: oturum ev dizininde açılır, göreli yol oradandır.
    pub fn remote(&self) -> &str {
        self.in_home().unwrap_or(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Bu bilgisayardan sunucuya.
    Send,
    /// Sunucudan bu bilgisayara.
    Fetch,
}

/// Doğrulanmış aktarım isteği.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRequest {
    pub direction: Direction,
    pub local: FilePath,
    pub remote: FilePath,
    /// Yalnızca göndermede: sunucudaki dosyanın yerine geçebilir.
    pub overwrite: bool,
}

impl FileRequest {
    pub fn new(
        direction: Direction,
        local: &str,
        remote: &str,
        overwrite: bool,
    ) -> Result<Self, String> {
        let request = Self {
            direction,
            local: FilePath::new(local).map_err(|e| format!("Yerel yol kabul edilmedi: {e}."))?,
            remote: FilePath::new(remote)
                .map_err(|e| format!("Sunucudaki yol kabul edilmedi: {e}."))?,
            overwrite: overwrite && direction == Direction::Send,
        };
        if is_device(Path::new(request.remote.as_str())) {
            return Err("Sunucuda /dev, /proc ve /sys altına ya da altından aktarım yasak.".into());
        }
        Ok(request)
    }
}

/// Onay penceresinde ve kayıtta görünen metin. `local`: bağlantıları çözülmüş
/// gerçek yol.
pub fn describe(request: &FileRequest, local: &str) -> String {
    let remote = request.remote.as_str();
    match request.direction {
        Direction::Send => format!("Bu bilgisayardan: {local}\nSunucuya: {remote}"),
        Direction::Fetch => format!("Sunucudan: {remote}\nBu bilgisayara: {local}"),
    }
}

/// Gönderilemeyecek yerel dosyalar: anahtar, parola ve oturum bilgisi tutan
/// bilinen yerler (ev dizinine göre).
const SECRET_PLACES: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker/config.json",
    ".netrc",
    ".pgpass",
    ".git-credentials",
    ".password-store",
    ".mozilla",
    ".claude.json",
    ".claude/.credentials.json",
    ".config/sshalperen",
    ".config/sshalperen-devel",
    ".config/sshalperen-release",
    ".config/gcloud",
    ".config/gh",
    ".config/google-chrome",
    ".config/chromium",
    ".config/Claude",
    ".local/share/sshalperen",
    ".local/share/sshalperen-devel",
    ".local/share/keyrings",
];

/// Bu yerel dosya (gerçek yolu) gönderilemezse nedeni.
pub fn source_refusal(path: &Path, home: &Path) -> Option<&'static str> {
    if is_device(path) || path.starts_with("/run") {
        return Some("/dev, /proc, /sys ve /run altından dosya gönderilemez.");
    }
    let secret = path
        .strip_prefix(home)
        .is_ok_and(|rest| SECRET_PLACES.iter().any(|s| rest.starts_with(s)));
    secret.then_some(
        "Bu yer anahtar ya da parola tutar; yapay zekâ buradan dosya gönderemez. Gerekiyorsa \
         kullanıcı SFTP sekmesinden kendisi göndersin.",
    )
}

/// Bu yerel yola (dizini çözülmüş) indirilemezse nedeni. Gizli dosya ve
/// dizinler kapalıdır: `~/.bashrc`, `~/.config/autostart`, `~/.ssh` gibi yere
/// konan dosya sonradan kendiliğinden çalışabilir.
pub fn target_refusal(path: &Path) -> Option<&'static str> {
    if is_device(path) {
        return Some("/dev, /proc ve /sys altına indirilemez.");
    }
    let hidden = path.components().any(|c| match c {
        Component::Normal(name) => name.as_encoded_bytes().starts_with(b"."),
        _ => false,
    });
    hidden.then_some("Gizli dosya ya da klasöre (adı . ile başlayan) indirilemez; başka yer seç.")
}

fn is_device(path: &Path) -> bool {
    ["/dev", "/proc", "/sys"]
        .iter()
        .any(|d| path.starts_with(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_validated() {
        for ok in [
            "/srv/app/a.txt",
            "~/a b.txt",
            "~/.env",
            "/a",
            "/x/ş-ü.tar.gz",
        ] {
            assert!(FilePath::new(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "/",
            "~",
            "~/",
            "a.txt",
            "./a",
            "../a",
            "-a",
            "~root/a",
            "/a/",
            "/a//b",
            "/a/../b",
            "/a/./b",
            "/a\nb",
            "/a\u{202e}b",
            "/a\0",
            "/a ",
            "/a/ b",
            "$HOME/a",
        ] {
            assert!(FilePath::new(bad).is_err(), "{bad:?}");
        }
        assert!(FilePath::new(&format!("/{}", "a/".repeat(3000))).is_err());
        assert_eq!(FilePath::new("~/a/b").unwrap().remote(), "a/b");
        assert_eq!(FilePath::new("/a/b").unwrap().remote(), "/a/b");
    }

    #[test]
    fn requests_are_checked_and_described() {
        let new = |d, l: &str, r: &str| FileRequest::new(d, l, r, true);
        assert!(new(Direction::Send, "~/a", "/dev/sda").is_err());
        assert!(new(Direction::Fetch, "~/a", "/proc/1/environ").is_err());
        assert!(
            new(Direction::Send, "a", "/b")
                .unwrap_err()
                .contains("Yerel")
        );
        let send = new(Direction::Send, "~/a", "/b").unwrap();
        assert!(send.overwrite);
        assert_eq!(
            describe(&send, "/home/x/a"),
            "Bu bilgisayardan: /home/x/a\nSunucuya: /b"
        );
        assert!(!new(Direction::Fetch, "~/a", "/b").unwrap().overwrite);
    }

    #[test]
    fn sensitive_local_places_are_closed() {
        let home = Path::new("/home/x");
        for bad in [
            "/home/x/.ssh/id_ed25519",
            "/home/x/.config/sshalperen/vault.toml",
            "/home/x/.netrc",
            "/proc/self/environ",
            "/run/user/1000/sshalperen/1/key",
        ] {
            assert!(source_refusal(Path::new(bad), home).is_some(), "{bad}");
        }
        for ok in ["/home/x/proje/.env", "/home/x/.sshfoo/a", "/tmp/a"] {
            assert!(source_refusal(Path::new(ok), home).is_none(), "{ok}");
        }
        for bad in [
            "/home/x/.bashrc",
            "/home/x/.config/autostart/a.desktop",
            "/dev/shm/a",
        ] {
            assert!(target_refusal(Path::new(bad)).is_some(), "{bad}");
        }
        assert!(target_refusal(Path::new("/home/x/İndirilenler/a.log")).is_none());
    }
}
