//! Uygulama açılışında bir kez hazırlanan bağlam. Değişebilen durumun
//! sahipleri `model` servisleridir (ayarlar, host listesi, host bilgileri).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use domain::Programs;
use domain::session::choose_shell;

use crate::model::askpass::AskpassServer;
use crate::model::{
    AiService, HostsService, LibraryService, ReachService, SessionsService, SettingsService,
    SnippetService, SyncService, VaultService,
};

#[derive(Debug)]
pub struct AppContext {
    pub settings: SettingsService,
    pub hosts: HostsService,
    pub library: LibraryService,
    pub vault: VaultService,
    /// Kartlardaki erişilebilirlik noktası (ADR 0014).
    pub reach: ReachService,
    /// Komut parçacıkları (ADR 0015).
    pub snippets: SnippetService,
    /// Kapanışta açık olan oturumlar (ADR 0016).
    pub sessions: SessionsService,
    /// Cihazlar arası eşitleme (ADR 0027).
    pub sync: SyncService,
    /// Kasadaki parolaları ssh'ye veren köprü; açılamadıysa `None` (ADR 0008).
    pub askpass: Option<Rc<AskpassServer>>,
    /// Yapay zekâ erişimi (ADR 0029).
    pub ai: AiService,
    pub programs: Programs,
    /// Açılışta kullanıcıya gösterilecek uyarılar (ör. bozuk ayar dosyası).
    pub startup_warnings: Vec<String>,
}

impl AppContext {
    pub fn load() -> Self {
        let mut warnings = Vec::new();

        // Okunamayan dosya varsayılanla ve kalıcı olmayan kipte açılır;
        // kullanıcının dosyası düzeltilene kadar asla ezilmez (bkz. Persisted).
        let (settings, warning) = SettingsService::load();
        warnings.extend(warning);
        let (library, warning) = match crate::perf::hosts() {
            // Performans testi: gerçek kütüphane yerine bellekte sahte hostlar.
            Some(n) => (
                LibraryService::in_memory(crate::perf::fake_library(n)),
                None,
            ),
            None => LibraryService::load(),
        };
        warnings.extend(warning);
        let (snippets, warning) = SnippetService::load();
        warnings.extend(warning);
        let (sessions, warning) = SessionsService::load();
        warnings.extend(warning);

        let ssh = find_program("ssh").unwrap_or_else(|| {
            warnings.push(
                "ssh bulunamadı. OpenSSH istemcisini kur: sudo apt install openssh-client".into(),
            );
            "/usr/bin/ssh".into()
        });
        // ssh ile aynı pakette (openssh-client); yoksa anahtar işleri hata verir.
        let ssh_keygen = find_program("ssh-keygen").unwrap_or_else(|| "/usr/bin/ssh-keygen".into());
        let etc_shells = std::fs::read_to_string("/etc/shells").unwrap_or_default();
        let shell = choose_shell(std::env::var("SHELL").ok().as_deref(), &etc_shells);

        tracing::debug!(ssh, shell, "programlar seçildi");
        let vault = VaultService::load();
        let sync = SyncService::new(&settings, &library, &snippets, &vault);
        let ai = AiService::new(&settings, &vault);
        Self {
            ai,
            settings,
            hosts: HostsService::default(),
            library,
            vault,
            sync,
            reach: ReachService::default(),
            snippets,
            sessions,
            askpass: AskpassServer::start().map(Rc::new),
            programs: Programs {
                ssh,
                ssh_keygen,
                shell,
            },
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
