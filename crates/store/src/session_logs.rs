//! Otomatik oturum kayıtlarının dosyaları (ADR 0024):
//! `$XDG_DATA_HOME/sshalperen/oturum-kayitlari/` (`0700`), dosyalar `0600`.
//! Biçim `domain::session_log`ta; burada yalnızca dizin, oluşturma ve
//! süresi dolanların silinmesi.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use domain::session_log;

use crate::{StoreError, paths, secure_fs};

const DIR_NAME: &str = "oturum-kayitlari";

/// Kayıt dizini (oluşturulmaz).
pub fn dir() -> Result<PathBuf, StoreError> {
    Ok(paths::data_dir()?.join(DIR_NAME))
}

/// Yeni kayıt dosyası: dizin hazırlanır, `name` geçerli bir kayıt adı
/// olmalıdır ([`session_log::file_name`]). Aynı adlı dosya varsa sonuna
/// sayı eklenir.
pub fn create(name: &str) -> Result<(File, PathBuf), StoreError> {
    create_in(&dir()?, name)
}

fn create_in(dir: &Path, name: &str) -> Result<(File, PathBuf), StoreError> {
    secure_fs::ensure_private_dir(dir)?;
    let stem = name
        .strip_suffix(&format!(".{}", session_log::EXTENSION))
        .unwrap_or(name);
    let mut last = None;
    for n in 0..20 {
        let candidate = if n == 0 {
            name.to_string()
        } else {
            format!("{stem}-{n}.{}", session_log::EXTENSION)
        };
        if !session_log::is_log_file_name(&candidate) {
            break;
        }
        let path = dir.join(&candidate);
        match secure_fs::create_private_writer(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| {
        StoreError::io(
            dir.join(name),
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "geçersiz kayıt adı"),
        )
    }))
}

/// `keep_days` günden eski kayıtları siler; silinen sayısını döner.
/// Yalnızca uygulamanın adlandırdığı düz dosyalara dokunur (sembolik bağ,
/// dizin ya da başka dosya silinmez).
pub fn prune(keep_days: u32) -> Result<usize, StoreError> {
    let dir = dir()?;
    if !dir.exists() {
        return Ok(0);
    }
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(u64::from(keep_days) * 24 * 60 * 60))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    prune_in(&dir, cutoff)
}

fn prune_in(dir: &Path, cutoff: SystemTime) -> Result<usize, StoreError> {
    let entries = fs::read_dir(dir).map_err(|e| StoreError::io(dir, e))?;
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !session_log::is_log_file_name(name) {
            continue;
        }
        let Ok(meta) = entry.path().symlink_metadata() else {
            continue;
        };
        let old = meta.modified().is_ok_and(|m| m < cutoff);
        if meta.file_type().is_file() && old && secure_fs::remove_private(&entry.path()).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn create_is_private_and_unique_and_prune_keeps_others() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("kayit");
        let (mut a, pa) = create_in(&dir, "2026-12-19_101500_web-1.log").unwrap();
        a.write_all(b"x").unwrap();
        let (_, pb) = create_in(&dir, "2026-12-19_101500_web-1.log").unwrap();
        assert_ne!(pa, pb);
        assert!(pb.to_str().unwrap().ends_with("web-1-1.log"));
        let mode = fs::metadata(&pa).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        fs::write(dir.join("notlar.txt"), "kalsın").unwrap();
        // Gelecekteki bir sınır: her şey "eski" sayılır, yalnızca kayıtlar silinir.
        let future = SystemTime::now() + Duration::from_secs(60);
        assert_eq!(prune_in(&dir, future).unwrap(), 2);
        assert!(dir.join("notlar.txt").exists());
        assert!(create_in(&dir, "../kacis.log").is_err());
    }
}
