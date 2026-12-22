//! Google Drive'ı bulma (ADR 0027). GNOME Çevrim İçi Hesaplar'a eklenen
//! Google hesabı GVFS ile `google-drive://` olarak görünür; uygulama
//! Google'a kendisi bağlanmaz. Bu modül yalnızca o bağlantının kökünde
//! "sshalperen" klasörünü bulur, yoksa açar; kullanıcı klasör seçmez.

use std::path::PathBuf;

use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib;

use super::SyncService;

/// Drive'da eşitlemenin kullandığı klasörün adı.
pub const FOLDER: &str = "sshalperen";
const SCHEME: &str = "google-drive";

/// Bu bilgisayara eklenmiş bir Google hesabı.
#[derive(Clone)]
pub struct Account {
    /// Hesabın görünen adı (çoğunlukla e-posta adresi).
    pub name: String,
    source: Source,
}

#[derive(Clone)]
enum Source {
    Mounted(gio::Mount),
    Volume(gio::Volume),
}

/// Bağlı ya da bağlanabilir Google Drive hesapları.
pub fn accounts() -> Vec<Account> {
    let monitor = gio::VolumeMonitor::get();
    let mut found: Vec<Account> = monitor
        .mounts()
        .into_iter()
        .filter(|m| is_drive(&m.root()))
        .map(|m| Account {
            name: m.name().to_string(),
            source: Source::Mounted(m),
        })
        .collect();
    // Hesap ekli ama Dosyalar'da henüz açılmamışsa bağlı değildir.
    for volume in monitor.volumes() {
        if volume.get_mount().is_none() && volume.activation_root().is_some_and(|r| is_drive(&r)) {
            found.push(Account {
                name: volume.name().to_string(),
                source: Source::Volume(volume),
            });
        }
    }
    found
}

fn is_drive(file: &gio::File) -> bool {
    file.uri_scheme().as_deref() == Some(SCHEME)
}

/// Adres Google Drive'daysa hesabın adı (ayarlarda yol yerine gösterilir).
pub fn account_of(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix(SCHEME)?.strip_prefix("://")?;
    let host = rest.split('/').next().unwrap_or_default();
    Some(
        glib::Uri::unescape_string(host, None::<&str>).map_or_else(|| host.to_string(), Into::into),
    )
}

/// Hesabı gerekirse bağlar, "sshalperen" klasörünü bulur ya da açar.
/// Dönen yol GVFS'nin yerel (FUSE) yolu, adres sonraki açılışlarda yeniden
/// bağlamak içindir.
pub async fn prepare(account: &Account) -> Result<(PathBuf, String), String> {
    let root = match &account.source {
        Source::Mounted(mount) => mount.root(),
        Source::Volume(volume) => {
            let mounted = volume
                .mount_future(gio::MountMountFlags::NONE, gio::MountOperation::NONE)
                .await;
            if let Err(e) = mounted
                && !e.matches(gio::IOErrorEnum::AlreadyMounted)
            {
                tracing::info!("google drive bağlanamadı: {e}");
                return Err("Google Drive bağlanamadı (internet ya da hesap bağlantısı?)".into());
            }
            volume
                .get_mount()
                .map(|m| m.root())
                .or_else(|| volume.activation_root())
                .ok_or("Google Drive bağlanamadı")?
        }
    };
    let folder = match find(&root).await? {
        Some(folder) => folder,
        None => {
            create(&root).await?;
            find(&root)
                .await?
                .ok_or("Google Drive'da “sshalperen” klasörü açılamadı")?
        }
    };
    let path = folder
        .path()
        .ok_or("Google Drive klasörüne yerel yoldan erişilemiyor (gvfs-fuse kurulu mu?)")?;
    Ok((path, folder.uri().to_string()))
}

/// Kökte "sshalperen" adlı klasör. Drive'da dosyaların gerçek adı kimliktir,
/// görünen ad ayrıdır; aynı adlı birden çok klasör de olabilir: eşitlemesi
/// olan seçilir.
async fn find(root: &gio::File) -> Result<Option<gio::File>, String> {
    let failed = |e: glib::Error| {
        tracing::info!("google drive okunamadı: {e}");
        "Google Drive okunamadı (internet ya da hesap bağlantısı?)".to_string()
    };
    let children = root
        .enumerate_children_future(
            "standard::name,standard::display-name,standard::type",
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
        )
        .await
        .map_err(failed)?;
    let mut matches = Vec::new();
    loop {
        let infos = children
            .next_files_future(64, glib::Priority::DEFAULT)
            .await
            .map_err(failed)?;
        if infos.is_empty() {
            break;
        }
        for info in infos {
            if info.file_type() == gio::FileType::Directory
                && info.display_name().eq_ignore_ascii_case(FOLDER)
            {
                matches.push(root.child(info.name()));
            }
        }
    }
    if matches.len() > 1 {
        for folder in &matches {
            if let Some(path) = folder.path()
                && SyncService::folder_has_envelope(path).await
            {
                return Ok(Some(folder.clone()));
            }
        }
    }
    Ok(matches.into_iter().next())
}

async fn create(root: &gio::File) -> Result<(), String> {
    let folder = root
        .child_for_display_name(FOLDER)
        .map_err(|e| e.to_string())?;
    match folder.make_directory_future(glib::Priority::DEFAULT).await {
        Err(e) if !e.matches(gio::IOErrorEnum::Exists) => {
            tracing::info!("google drive klasörü açılamadı: {e}");
            Err("Google Drive'da “sshalperen” klasörü açılamadı".into())
        }
        _ => Ok(()),
    }
}

/// GNOME Ayarlar'ın Çevrim İçi Hesaplar bölümü (kuruluysa).
pub fn online_accounts() -> Option<gio::AppInfo> {
    gio::AppInfo::all()
        .into_iter()
        .find(|a| a.id().as_deref() == Some("gnome-online-accounts-panel.desktop"))
}
