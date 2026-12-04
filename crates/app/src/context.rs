//! Uygulama açılışında bir kez hazırlanan bağlam. Değişebilen tek parça
//! ayarlardır ve onların sahibi [`SettingsService`]'tir.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use domain::session::choose_shell;
use domain::{Programs, Settings};
use store::SettingsStore;

use crate::model::{HostsService, SettingsService};

#[derive(Debug)]
pub struct AppContext {
    pub settings: SettingsService,
    pub hosts: HostsService,
    pub programs: Programs,
    /// Açılışta kullanıcıya gösterilecek uyarılar (ör. bozuk ayar dosyası).
    pub startup_warnings: Vec<String>,
}

impl AppContext {
    pub fn load() -> Self {
        let mut warnings = Vec::new();

        // Dosya okunamadıysa servis kalıcı olmayan kipte çalışır: kullanıcının
        // bozuk/yeni sürüm dosyası, düzeltene kadar asla ezilmez.
        let (initial, store) = match SettingsStore::open_default() {
            Err(e) => {
                tracing::warn!("ayar konumu belirlenemedi: {e}");
                warnings.push(format!("Ayarlar kaydedilemeyecek: {e}"));
                (Settings::default(), None)
            }
            Ok(store) => match store.load() {
                Ok(settings) => (settings, Some(store)),
                Err(e) => {
                    tracing::warn!("ayarlar yüklenemedi: {e}");
                    warnings.push(format!(
                        "Ayar dosyası okunamadı; varsayılanlar kullanılıyor ve değişiklikler kaydedilmeyecek: {e}"
                    ));
                    (Settings::default(), None)
                }
            },
        };
        let settings = SettingsService::new(initial, store);

        let ssh = find_program("ssh").unwrap_or_else(|| {
            warnings.push(
                "ssh bulunamadı. OpenSSH istemcisini kur: sudo apt install openssh-client".into(),
            );
            "/usr/bin/ssh".into()
        });
        let etc_shells = std::fs::read_to_string("/etc/shells").unwrap_or_default();
        let shell = choose_shell(std::env::var("SHELL").ok().as_deref(), &etc_shells);

        tracing::debug!(ssh, shell, "programlar seçildi");
        Self {
            settings,
            hosts: HostsService::default(),
            programs: Programs { ssh, shell },
            startup_warnings: warnings,
        }
    }
}

/// Programın mutlak yolunu bulur. Önce sistem dizinlerine bakılır; böylece
/// `PATH` başına eklenmiş bir dizindeki aynı adlı program öncelik kazanamaz.
/// Süreçler her zaman bu mutlak yolla başlatılır, `PATH` araması yapılmaz.
fn find_program(name: &str) -> Option<String> {
    let path_dirs = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default();
    ["/usr/bin", "/bin"]
        .into_iter()
        .map(PathBuf::from)
        .chain(path_dirs.into_iter().filter(|d| d.is_absolute()))
        .map(|dir| dir.join(name))
        .find(|p| is_executable(p))
        .and_then(|p| p.into_os_string().into_string().ok())
}

fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
