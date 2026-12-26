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

/// Yapay zekâ işlem kaydına (ADR 0029) ekler; dosya yoksa `header` ile
/// oluşturulur. `name`: `domain::ai::log_file_name`.
pub fn append(name: &str, header: &str, text: &str) -> Result<(), StoreError> {
    let dir = dir()?;
    let path = checked_path(&dir, name)?;
    secure_fs::ensure_private_dir(&dir)?;
    secure_fs::append_private(&path, header, text, session_log::MAX_LOG_BYTES)
}

/// Listedeki bir kayıt (Oturum kayıtları ekranı).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    /// Dosya adı (`session_log::is_log_file_name`den geçmiş).
    pub name: String,
    pub size: u64,
    pub modified: SystemTime,
    /// Dosyanın başlığı; okunamazsa addan çıkarılır.
    pub info: session_log::HeaderInfo,
}

/// Ekranda gösterilen en büyük kayıt parçası: büyük kayıtların başı ve sonu.
pub const PREVIEW_LIMIT: u64 = 4 * 1024 * 1024;

/// Kayıtlar, en yenisi başta. Dizin yoksa boş.
pub fn list() -> Result<Vec<LogFile>, StoreError> {
    list_in(&dir()?)
}

fn list_in(dir: &Path) -> Result<Vec<LogFile>, StoreError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(dir).map_err(|e| StoreError::io(dir, e))?;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !session_log::is_log_file_name(&name) {
            continue;
        }
        let Ok(meta) = entry.path().symlink_metadata() else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        // Başlık ilk birkaç yüz bayttadır.
        let mut info = secure_fs::read_private_preview(&entry.path(), 1024)
            .ok()
            .flatten()
            .map(|p| session_log::parse_header(&String::from_utf8_lossy(&p.head)))
            .unwrap_or_default();
        if (info.title.is_empty() || info.started.is_empty())
            && let Some((when, title)) = session_log::parse_file_name(&name)
        {
            if info.title.is_empty() {
                info.title = title;
            }
            if info.started.is_empty() {
                info.started = when;
            }
        }
        files.push(LogFile {
            name,
            size: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            info,
        });
    }
    files.sort_by(|a, b| b.modified.cmp(&a.modified).then(b.name.cmp(&a.name)));
    Ok(files)
}

/// Bir kaydın metni (büyükse başı ve sonu, arada not). `name` geçerli bir
/// kayıt adı olmalıdır; yol ayıracı içeremez.
pub fn read(name: &str) -> Result<String, StoreError> {
    read_in(&dir()?, name)
}

fn read_in(dir: &Path, name: &str) -> Result<String, StoreError> {
    let path = checked_path(dir, name)?;
    let Some(preview) = secure_fs::read_private_preview(&path, PREVIEW_LIMIT)? else {
        return Ok(String::new());
    };
    let mut text = String::from_utf8_lossy(&preview.head).into_owned();
    if let Some(tail) = preview.tail {
        let skipped = preview.size.saturating_sub(PREVIEW_LIMIT);
        text.push_str(&format!(
            "\n# … kaydın ortası gösterilmiyor ({} MB); tamamı için dosyayı aç …\n",
            skipped.div_ceil(1024 * 1024)
        ));
        text.push_str(&String::from_utf8_lossy(&tail));
    }
    Ok(text)
}

/// Bir kaydı siler (yalnızca uygulamanın adlandırdığı düz dosya).
pub fn remove(name: &str) -> Result<(), StoreError> {
    let path = checked_path(&dir()?, name)?;
    let meta = path
        .symlink_metadata()
        .map_err(|e| StoreError::io(&path, e))?;
    if !meta.file_type().is_file() {
        return Err(StoreError::io(
            &path,
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "düz dosya değil"),
        ));
    }
    secure_fs::remove_private(&path)
}

/// Kaydın tam yolu (dosya yöneticisinde göstermek için).
pub fn path_of(name: &str) -> Result<PathBuf, StoreError> {
    checked_path(&dir()?, name)
}

fn checked_path(dir: &Path, name: &str) -> Result<PathBuf, StoreError> {
    if !session_log::is_log_file_name(name) {
        return Err(StoreError::io(
            dir.join(name),
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "geçersiz kayıt adı"),
        ));
    }
    Ok(dir.join(name))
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

    #[test]
    fn list_reads_headers_and_read_previews_large_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("kayit");
        let (mut a, _) = create_in(&dir, "2026-12-19_101500_web-1.log").unwrap();
        a.write_all(session_log::header("web 1", "u@h", "2026-12-19 10:15:00").as_bytes())
            .unwrap();
        let (mut b, _) = create_in(&dir, "2026-12-18_090000_db.log").unwrap();
        b.write_all(&vec![b'x'; usize::try_from(PREVIEW_LIMIT).unwrap() + 10])
            .unwrap();
        fs::write(dir.join("notlar.txt"), "liste dışı").unwrap();
        let files = list_in(&dir).unwrap();
        assert_eq!(files.len(), 2);
        let web = files.iter().find(|f| f.name.contains("web-1")).unwrap();
        assert_eq!(web.info.title, "web 1");
        assert_eq!(web.info.address, "u@h");
        let db = files.iter().find(|f| f.name.contains("db")).unwrap();
        assert_eq!(db.info.title, "db");
        assert_eq!(db.info.started, "2026-12-18 09:00:00");
        let text = read_in(&dir, "2026-12-18_090000_db.log").unwrap();
        assert!(text.contains("ortası gösterilmiyor"));
        assert!(text.len() < usize::try_from(PREVIEW_LIMIT).unwrap() + 200);
        assert!(read_in(&dir, "../hosts.toml").is_err());
    }
}
