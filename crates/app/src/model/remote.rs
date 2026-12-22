//! Eşitleme dosyalarının durduğu yer (ADR 0027, 0028): seçilen bir klasör
//! (Nextcloud, Syncthing…) ya da Google Drive'ın uygulama alanı. İkisinde de
//! aynı şifreli dosyalar aynı adlarla durur; şifreleme `store::sync_file` ve
//! `store::backup`ta, burada yalnızca taşıma.

use std::path::{Path, PathBuf};

use domain::gdrive::DriveFile;
use store::sync_file::{ENVELOPE_NAME, SyncFolder};

use super::gdrive::Drive;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone)]
pub enum Remote {
    Folder(PathBuf),
    Drive(Drive),
}

/// Bir yedeğin yeri.
#[derive(Debug, Clone)]
pub enum BackupPlace {
    File(PathBuf),
    Drive(DriveFile),
}

/// Kayıtlı bir yedek.
#[derive(Debug, Clone)]
pub struct BackupItem {
    /// `YYYYMMDD-HHMMSS`.
    pub stamp: String,
    pub place: BackupPlace,
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::result::Result<T, String> + Send + 'static,
) -> Result<T> {
    gtk::gio::spawn_blocking(work)
        .await
        .map_err(|_| "İşlem yarıda kaldı".to_string())?
}

impl Remote {
    /// Eşitleme anahtarı zarfı (yoksa `None`: eşitlemeyi ilk açan bu cihaz).
    pub async fn read_envelope(&self) -> Result<Option<Vec<u8>>> {
        match self {
            Remote::Folder(dir) => {
                let dir = dir.clone();
                blocking(move || {
                    SyncFolder::new(dir)
                        .read_envelope_bytes()
                        .map_err(|e| e.to_string())
                })
                .await
            }
            Remote::Drive(drive) => match drive.find(ENVELOPE_NAME).await?.first() {
                Some(file) => drive.download(file).await.map(Some),
                None => Ok(None),
            },
        }
    }

    pub async fn write_envelope(&self, bytes: Vec<u8>) -> Result<()> {
        match self {
            Remote::Folder(dir) => {
                let dir = dir.clone();
                blocking(move || {
                    SyncFolder::new(dir)
                        .write_envelope_bytes(&bytes)
                        .map_err(|e| e.to_string())
                })
                .await
            }
            Remote::Drive(drive) => drive.put(ENVELOPE_NAME, bytes).await,
        }
    }

    /// Bütün cihaz paketleri (ad ve bayt).
    pub async fn packages(&self) -> Result<Vec<(String, Vec<u8>)>> {
        match self {
            Remote::Folder(dir) => {
                let dir = dir.clone();
                blocking(move || {
                    SyncFolder::new(dir)
                        .read_package_files()
                        .map_err(|e| e.to_string())
                })
                .await
            }
            Remote::Drive(drive) => {
                let mut out = Vec::new();
                for file in drive.list().await? {
                    if SyncFolder::is_package(&file.name) {
                        let bytes = drive.download(&file).await?;
                        out.push((file.name, bytes));
                    }
                }
                Ok(out)
            }
        }
    }

    pub async fn write_package(&self, device: &str, bytes: Vec<u8>) -> Result<()> {
        match self {
            Remote::Folder(dir) => {
                let (dir, device) = (dir.clone(), device.to_string());
                blocking(move || {
                    SyncFolder::new(dir)
                        .write_package_bytes(&device, &bytes)
                        .map_err(|e| e.to_string())
                })
                .await
            }
            Remote::Drive(drive) => drive.put(&SyncFolder::package_name(device), bytes).await,
        }
    }

    pub async fn remove_package(&self, device: &str) -> Result<()> {
        match self {
            Remote::Folder(dir) => {
                let (dir, device) = (dir.clone(), device.to_string());
                blocking(move || {
                    SyncFolder::new(dir)
                        .remove_state(&device)
                        .map_err(|e| e.to_string())
                })
                .await
            }
            Remote::Drive(drive) => {
                for file in drive.find(&SyncFolder::package_name(device)).await? {
                    drive.delete(&file).await?;
                }
                Ok(())
            }
        }
    }

    /// Yedeği yazar; `cutoff`tan eskiler silinir (en yenisi hep kalır,
    /// `store::backup::expired`).
    pub async fn write_backup(&self, stamp: &str, cutoff: &str, bytes: Vec<u8>) -> Result<()> {
        match self {
            Remote::Folder(dir) => {
                let (dir, stamp, cutoff) = (dir.clone(), stamp.to_string(), cutoff.to_string());
                blocking(move || {
                    store::backup::write_to_folder(&dir, &stamp, &cutoff, &bytes)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
            }
            Remote::Drive(drive) => {
                let name = store::backup::file_name(stamp).ok_or("Geçersiz yedek adı")?;
                drive.put(&name, bytes).await?;
                let items = self.backups().await?;
                let stamps: Vec<&str> = items.iter().map(|i| i.stamp.as_str()).collect();
                for i in store::backup::expired(&stamps, cutoff) {
                    if let BackupPlace::Drive(file) = &items[i].place
                        && let Err(e) = drive.delete(file).await
                    {
                        tracing::info!("eski yedek silinemedi: {e}");
                    }
                }
                Ok(())
            }
        }
    }

    /// Yedekler, en yeni önce.
    pub async fn backups(&self) -> Result<Vec<BackupItem>> {
        let mut items: Vec<BackupItem> = match self {
            Remote::Folder(dir) => {
                let dir = dir.clone();
                blocking(move || Ok(store::backup::list(&dir)))
                    .await?
                    .into_iter()
                    .map(|s| BackupItem {
                        stamp: s.stamp,
                        place: BackupPlace::File(s.path),
                    })
                    .collect()
            }
            Remote::Drive(drive) => drive
                .list()
                .await?
                .into_iter()
                .filter_map(|file| {
                    store::backup::stamp_of(&file.name).map(|stamp| BackupItem {
                        stamp,
                        place: BackupPlace::Drive(file),
                    })
                })
                .collect(),
        };
        items.sort_by(|a, b| b.stamp.cmp(&a.stamp));
        Ok(items)
    }
}

impl BackupItem {
    /// Kullanıcıya gösterilen yer.
    pub fn place_title(&self) -> &'static str {
        match self.place {
            BackupPlace::File(_) => "Eşitleme klasörü › sshalperen-yedekler",
            BackupPlace::Drive(_) => "Google Drive",
        }
    }
}

/// Yedek dosyasını okur (yerel dosya ya da Drive).
pub async fn read_backup(place: &BackupPlace, drive: Option<&Drive>) -> Result<Vec<u8>> {
    match place {
        BackupPlace::File(path) => {
            let path = path.clone();
            blocking(move || read_file(&path)).await
        }
        BackupPlace::Drive(file) => {
            drive
                .ok_or("Google Drive bağlı değil")?
                .download(file)
                .await
        }
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    store::backup::read(path).map_err(|e| format!("Yedek okunamadı: {e}"))
}
