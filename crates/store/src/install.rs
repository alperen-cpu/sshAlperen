//! Kullanıcı kurulumunun (`~/.local/bin/sshalperen`, `make install`)
//! güncellenmesi (ADR 0012). Yeni program aynı dizinde geçici dosyaya
//! yazılır, `0755` yapılır ve atomik olarak eskisinin yerine taşınır;
//! çalışan süreç eski dosyayla sürer, yeniden başlayınca yenisi açılır.
//!
//! Dosya imzası daha önce doğrulanmış olmalıdır (`domain::update`).

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use crate::StoreError;

/// `target`: değiştirilecek program; sembolik bağ ya da başkasına ait
/// dosya değiştirilmez.
pub fn replace_executable(contents: &[u8], target: &Path) -> Result<(), StoreError> {
    let meta = fs::symlink_metadata(target).map_err(|e| StoreError::io(target, e))?;
    if !meta.file_type().is_file() {
        return Err(insecure(target, "normal dosya değil"));
    }
    if meta.uid() != rustix::process::getuid().as_raw() {
        return Err(insecure(target, "başka kullanıcıya ait"));
    }
    let dir = target
        .parent()
        .ok_or_else(|| insecure(target, "üst dizin yok"))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".sshalperen-update")
        .tempfile_in(dir)
        .map_err(|e| StoreError::io(dir, e))?;
    tmp.write_all(contents)
        .map_err(|e| StoreError::io(tmp.path(), e))?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))
        .and_then(|()| tmp.as_file().sync_all())
        .map_err(|e| StoreError::io(tmp.path(), e))?;
    tmp.persist(target)
        .map_err(|e| StoreError::io(target, e.error))?;
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| StoreError::io(dir, e))
}

fn insecure(path: &Path, reason: &str) -> StoreError {
    StoreError::InsecurePermissions {
        path: path.into(),
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_file_atomically_with_exec_mode() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("sshalperen");
        fs::write(&target, b"eski").unwrap();
        replace_executable(b"yeni", &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"yeni");
        assert_eq!(fs::metadata(&target).unwrap().mode() & 0o777, 0o755);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn refuses_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("gercek");
        fs::write(&real, b"x").unwrap();
        let link = dir.path().join("sshalperen");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(replace_executable(b"yeni", &link).is_err());
        assert_eq!(fs::read(&real).unwrap(), b"x");
    }
}
