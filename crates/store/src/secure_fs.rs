//! İzin denetimli, atomik dosya işlemleri. Uygulamanın kendi dosyalarına
//! erişimin tek yolu budur.

use std::fs::{self, DirBuilder, File};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::Path;

use crate::StoreError;

/// Okunacak dosyalar için üst sınır: ayar dosyaları küçüktür; büyük bir dosya
/// bozulma ya da kötüye kullanım belirtisidir.
pub const MAX_FILE_SIZE: u64 = 1024 * 1024;

const PRIVATE_DIR_MODE: u32 = 0o700;
const GROUP_OTHER_WRITE: u32 = 0o022;
const GROUP_OTHER_ALL: u32 = 0o077;

fn current_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Dizini (gerekirse) `0700` olarak oluşturur ve güvenli olduğunu doğrular.
///
/// Dizin bize aitse ama izinleri gevşekse sıkılaştırılır; başka bir kullanıcıya
/// aitse reddedilir.
pub fn ensure_private_dir(dir: &Path) -> Result<(), StoreError> {
    DirBuilder::new()
        .recursive(true)
        .mode(PRIVATE_DIR_MODE)
        .create(dir)
        .map_err(|e| StoreError::io(dir, e))?;
    let meta = fs::metadata(dir).map_err(|e| StoreError::io(dir, e))?;
    if !meta.is_dir() {
        return Err(insecure(dir, "dizin değil"));
    }
    if meta.uid() != current_uid() {
        return Err(insecure(dir, "başka bir kullanıcıya ait"));
    }
    if meta.mode() & GROUP_OTHER_ALL != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(PRIVATE_DIR_MODE))
            .map_err(|e| StoreError::io(dir, e))?;
    }
    Ok(())
}

/// Bize ait bir dosyayı okur. Dosya yoksa `None` döner.
///
/// Sembolik bağlara izin verilir (dotfile yöneticileri kullanır) ama hedef
/// dosya bize ait olmalı ve başkalarınca yazılabilir olmamalıdır.
pub fn read_private(path: &Path) -> Result<Option<String>, StoreError> {
    let Some(bytes) = read_private_bytes(path)? else {
        return Ok(None);
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| StoreError::Parse {
            path: path.into(),
            message: "UTF-8 değil".into(),
        })
}

/// [`read_private`] gibi, ikili içerik için.
pub fn read_private_bytes(path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
    read_private_bytes_up_to(path, MAX_FILE_SIZE)
}

/// [`read_private_bytes`], belgeye göre üst sınırla: kasa yüzlerce anahtarla
/// 1 MB'ı geçebilir.
pub fn read_private_bytes_up_to(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, StoreError> {
    let Some((file, meta)) = open_owned(path)? else {
        return Ok(None);
    };
    if meta.len() > limit {
        return Err(StoreError::TooLarge {
            path: path.into(),
            size: meta.len(),
            limit,
        });
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| StoreError::io(path, e))?;
    Ok(Some(bytes))
}

/// Açar ve sahiplik/izin denetimini **açılmış dosya üzerinde** yapar:
/// kontrol ile okuma arasında dosya değiştirilemez. Dosya yoksa `None`.
fn open_owned(path: &Path) -> Result<Option<(File, fs::Metadata)>, StoreError> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(StoreError::io(path, e)),
    };
    let meta = check_owned(path, &file)?;
    Ok(Some((file, meta)))
}

/// Açılmış dosya normal, bize ait ve başkalarınca yazılamaz mı?
fn check_owned(path: &Path, file: &File) -> Result<fs::Metadata, StoreError> {
    let meta = file.metadata().map_err(|e| StoreError::io(path, e))?;
    if !meta.is_file() {
        return Err(insecure(path, "normal dosya değil"));
    }
    if meta.uid() != current_uid() {
        return Err(insecure(path, "başka bir kullanıcıya ait"));
    }
    if meta.mode() & GROUP_OTHER_WRITE != 0 {
        return Err(insecure(path, "başka kullanıcılar yazabiliyor"));
    }
    Ok(meta)
}

/// Büyük olabilen bir dosyanın önizlemesi ([`read_private_preview`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// Dosyanın başı.
    pub head: Vec<u8>,
    /// Dosya `limit`ten büyükse sonu (aradaki kısım okunmaz).
    pub tail: Option<Vec<u8>>,
    /// Dosyanın gerçek boyutu.
    pub size: u64,
}

/// [`read_private_bytes`] denetimleriyle, en çok `limit` bayt okur: dosya
/// büyükse yarısı baştan, yarısı sondan (oturum kayıtları 64 MB olabilir).
pub fn read_private_preview(path: &Path, limit: u64) -> Result<Option<Preview>, StoreError> {
    use std::io::{Seek, SeekFrom};
    let Some((mut file, meta)) = open_owned(path)? else {
        return Ok(None);
    };
    let size = meta.len();
    let read = |file: &mut File, max: u64| -> Result<Vec<u8>, StoreError> {
        let mut bytes = Vec::new();
        file.take(max)
            .read_to_end(&mut bytes)
            .map_err(|e| StoreError::io(path, e))?;
        Ok(bytes)
    };
    if size <= limit {
        let head = read(&mut file, limit)?;
        return Ok(Some(Preview {
            head,
            tail: None,
            size,
        }));
    }
    let half = limit / 2;
    let head = read(&mut file, half)?;
    file.seek(SeekFrom::Start(size - half))
        .map_err(|e| StoreError::io(path, e))?;
    let tail = read(&mut file, half)?;
    Ok(Some(Preview {
        head,
        tail: Some(tail),
        size,
    }))
}

/// Yeni bir dosyayı `0600` izinle oluşturup yazar; dosya varsa hata verir
/// (`O_EXCL`, sembolik bağ izlenmez). Geçici, gizli dosyalar için: oturum
/// anahtarı. Dizin [`ensure_private_dir`] ile hazırlanmış olmalı.
pub fn create_private_new(path: &Path, contents: &[u8]) -> Result<(), StoreError> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .map_err(|e| StoreError::io(path, e))?;
    file.write_all(contents)
        .and_then(|()| file.sync_all())
        .map_err(|e| StoreError::io(path, e))
}

/// Yeni bir dosyayı `0600` izinle oluşturur ve yazmak için açık döner
/// (`O_EXCL`, sembolik bağ izlenmez). Uzun süre eklenerek yazılan dosyalar
/// için: oturum kaydı. Dizin [`ensure_private_dir`] ile hazırlanmış olmalı.
pub fn create_private_writer(path: &Path) -> Result<File, StoreError> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .map_err(|e| StoreError::io(path, e))
}

/// Bize ait bir dosyanın sonuna ekler; yoksa `0600` izinle oluşturup önce
/// `header`ı yazar. Sembolik bağ izlenmez; sahiplik ve izin açılmış dosyada
/// denetlenir. Dosya `limit` baytı aşacaksa yazılmaz, hata döner. Dizin
/// [`ensure_private_dir`] ile hazırlanmış olmalı.
pub fn append_private(
    path: &Path,
    header: &str,
    contents: &str,
    limit: u64,
) -> Result<(), StoreError> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .map_err(|e| StoreError::io(path, e))?;
    let size = check_owned(path, &file)?.len();
    let text = if size == 0 {
        format!("{header}{contents}")
    } else {
        contents.to_string()
    };
    if size.saturating_add(text.len() as u64) > limit {
        return Err(insecure(path, "boyut sınırına ulaştı"));
    }
    file.write_all(text.as_bytes())
        .map_err(|e| StoreError::io(path, e))
}

/// Dosyayı siler; zaten yoksa hata saymaz.
pub fn remove_private(path: &Path) -> Result<(), StoreError> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(StoreError::io(path, e)),
        _ => Ok(()),
    }
}

/// Dosyayı atomik olarak `0600` izinle yazar: önce aynı dizinde geçici dosya,
/// sonra `fsync` ve `rename`. Çökme ya da elektrik kesintisinde eski ya da yeni
/// içerikten biri kalır, asla yarım dosya kalmaz.
pub fn write_private_atomic(path: &Path, contents: &[u8]) -> Result<(), StoreError> {
    let dir = path
        .parent()
        .ok_or_else(|| insecure(path, "üst dizin yok"))?;
    ensure_private_dir(dir)?;
    // tempfile dosyayı O_EXCL ve 0600 ile oluşturur.
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| StoreError::io(dir, e))?;
    tmp.write_all(contents)
        .map_err(|e| StoreError::io(tmp.path(), e))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| StoreError::io(tmp.path(), e))?;
    tmp.persist(path)
        .map_err(|e| StoreError::io(path, e.error))?;
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| StoreError::io(dir, e))?;
    Ok(())
}

/// Kullanıcının seçtiği yere (uygulama dizini dışında) `0600` izinle, atomik
/// yazar: aynı dizinde geçici dosya, `fsync`, `rename`. Varsa dosyanın yerine
/// geçer (üzerine yazma onayı dosya seçicide alınır). [`write_private_atomic`]
/// tersine dizin oluşturmaz ve dizinin izinlerine dokunmaz: kullanıcının
/// klasörüdür. Kasa yedeği için (ADR 0018).
pub fn export_private(path: &Path, contents: &[u8]) -> Result<(), StoreError> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| insecure(path, "üst dizin yok"))?;
    if !fs::metadata(dir)
        .map_err(|e| StoreError::io(dir, e))?
        .is_dir()
    {
        return Err(insecure(dir, "dizin değil"));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| StoreError::io(dir, e))?;
    tmp.write_all(contents)
        .map_err(|e| StoreError::io(tmp.path(), e))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| StoreError::io(tmp.path(), e))?;
    tmp.persist(path)
        .map_err(|e| StoreError::io(path, e.error))?;
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| StoreError::io(dir, e))?;
    Ok(())
}

/// Eşitleme klasöründeki (ADR 0027) bir dosyayı okur. Bu klasör bulut aracının
/// ya da başka cihazların yazdığı yerdir: sahiplik ve izin denetlenmez (bulut
/// bağlantıları izinleri farklı gösterebilir). İçeriğin bütünlüğünü şifreleme
/// (AEAD) doğrular; yalnızca normal dosya olması ve boyut sınırı denetlenir.
/// Dosya yoksa `None`.
pub fn read_shared_bytes(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, StoreError> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(StoreError::io(path, e)),
    };
    let meta = file.metadata().map_err(|e| StoreError::io(path, e))?;
    if !meta.is_file() {
        return Err(insecure(path, "normal dosya değil"));
    }
    if meta.len() > limit {
        return Err(StoreError::TooLarge {
            path: path.into(),
            size: meta.len(),
            limit,
        });
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| StoreError::io(path, e))?;
    Ok(Some(bytes))
}

/// Eşitleme klasörüne yazar: önce [`export_private`] gibi atomik; bazı bulut
/// bağlantıları (ör. GVFS Google Drive) geçici dosya + `rename`i
/// desteklemez, o zaman doğrudan yazılır.
pub fn write_shared(path: &Path, contents: &[u8]) -> Result<(), StoreError> {
    match export_private(path, contents) {
        Ok(()) => Ok(()),
        Err(_) => {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(path)
                .map_err(|e| StoreError::io(path, e))?;
            file.write_all(contents)
                .and_then(|()| file.sync_all())
                .map_err(|e| StoreError::io(path, e))
        }
    }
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

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o777
    }

    #[test]
    fn export_is_private_and_leaves_directory_alone() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("Belgeler");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let path = dir.join("yedek.bin");
        fs::write(&path, b"eski").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        export_private(&path, b"yeni").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"yeni");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&dir), 0o755);
        assert!(export_private(&root.path().join("yok/yedek.bin"), b"x").is_err());
    }

    #[test]
    fn write_then_read_with_private_modes() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("app");
        let file = dir.join("settings.toml");
        write_private_atomic(&file, b"hello").unwrap();
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&file), 0o600);
        assert_eq!(read_private(&file).unwrap().as_deref(), Some("hello"));

        write_private_atomic(&file, b"world").unwrap();
        assert_eq!(read_private(&file).unwrap().as_deref(), Some("world"));
        // Geçici dosya geride kalmamalı.
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn missing_file_is_none() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(read_private(&root.path().join("nope")).unwrap(), None);
    }

    #[test]
    fn rejects_group_writable_file() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("f");
        fs::write(&file, "x").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(matches!(
            read_private(&file),
            Err(StoreError::InsecurePermissions { .. })
        ));
    }

    #[test]
    fn tightens_loose_own_dir() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("d");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        ensure_private_dir(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    fn rejects_oversized_file() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("big");
        fs::write(&file, vec![b'a'; (MAX_FILE_SIZE + 1) as usize]).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(matches!(
            read_private(&file),
            Err(StoreError::TooLarge { .. })
        ));
    }

    #[test]
    fn append_writes_header_once_and_checks_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.log");
        append_private(&path, "# bas\n", "bir\n", 100).unwrap();
        append_private(&path, "# bas\n", "iki\n", 100).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "# bas\nbir\niki\n");
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert!(append_private(&path, "", "uzun", 16).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "# bas\nbir\niki\n");

        let link = dir.path().join("b.log");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(append_private(&link, "", "x", 100).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(append_private(&path, "", "x", 100).is_err());
    }
}
