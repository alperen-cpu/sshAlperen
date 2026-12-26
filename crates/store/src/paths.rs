//! Standart dosya konumları (XDG Base Directory).

use std::path::{Path, PathBuf};

use crate::StoreError;

/// Uygulama dizin adı.
pub const APP_DIR: &str = "sshalperen";

/// `$XDG_CONFIG_HOME/sshalperen`, yoksa `~/.config/sshalperen`.
/// XDG belirtimine göre göreli bir `XDG_CONFIG_HOME` yok sayılır.
pub fn config_dir() -> Result<PathBuf, StoreError> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_config_dir(xdg.as_deref(), home.as_deref())
}

fn resolve_config_dir(xdg: Option<&Path>, home: Option<&Path>) -> Result<PathBuf, StoreError> {
    let base = match xdg.filter(|p| p.is_absolute()) {
        Some(x) => x.to_path_buf(),
        None => home
            .filter(|p| p.is_absolute())
            .ok_or(StoreError::NoHome)?
            .join(".config"),
    };
    Ok(base.join(APP_DIR))
}

/// `$XDG_DATA_HOME/sshalperen`, yoksa `~/.local/share/sshalperen`
/// (oturum kayıtları gibi biriken veriler; ayarlar değil).
pub fn data_dir() -> Result<PathBuf, StoreError> {
    let xdg = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let base = match xdg {
        Some(x) => x,
        None => std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or(StoreError::NoHome)?
            .join(".local/share"),
    };
    Ok(base.join(APP_DIR))
}

/// Oturum süresince yaşayan dosyalar (ssh bağlantı paylaşım soketleri):
/// `$XDG_RUNTIME_DIR/sshalperen`. Değişken yoksa ya da göreliyse `None`;
/// `/tmp` gibi paylaşılan bir dizine düşülmez.
pub fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(APP_DIR))
}

/// Yapay zekâ köprüsünün soketi (ADR 0029). Köprü ayrı bir süreçtir ve
/// uygulamanın numarasını bilmez; bu yüzden ad sabittir. Geliştirme sürümü
/// günlük sürümün soketine dokunmasın diye ayrı ad kullanır.
pub fn ai_socket(devel: bool) -> Option<PathBuf> {
    let name = if devel { "ai-devel.sock" } else { "ai.sock" };
    runtime_dir().map(|d| d.join(name))
}

/// Kullanıcının OpenSSH dizini (`~/.ssh`).
pub fn ssh_dir() -> Result<PathBuf, StoreError> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|h| h.join(".ssh"))
        .ok_or(StoreError::NoHome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_takes_precedence_only_when_absolute() {
        let home = Path::new("/home/u");
        assert_eq!(
            resolve_config_dir(Some(Path::new("/x")), Some(home)).unwrap(),
            Path::new("/x/sshalperen")
        );
        assert_eq!(
            resolve_config_dir(Some(Path::new("rel")), Some(home)).unwrap(),
            Path::new("/home/u/.config/sshalperen")
        );
        assert!(matches!(
            resolve_config_dir(None, None),
            Err(StoreError::NoHome)
        ));
    }
}
