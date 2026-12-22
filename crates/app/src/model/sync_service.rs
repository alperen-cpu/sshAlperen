//! Cihazlar arası eşitleme (ADR 0027, 0028): Google Drive ya da klasör,
//! eşitleme anahtarı, "Şimdi eşitle", genel yedek. Birleştirme kuralları `domain::sync`te, dosyalar
//! `store::sync_file`te; burada yalnızca servisler arasında taşınır.
//!
//! Bir eşitleme turu:
//! 1. Hostlar, parçacıklar ve kasa anlık görüntüye çevrilir.
//! 2. Ayrı iş parçacığında: son eşitlenen durumla karşılaştırılır, öbür
//!    cihazların paketleri okunur, birleştirilir.
//! 3. Bu arada yerelde değişiklik olduysa tur baştan alınır (yeni değişiklik
//!    ezilmesin).
//! 4. Sonuç yerel belgelere uygulanır, belgeler hemen kaydedilir.
//! 5. Ancak ondan sonra bu cihazın paketi ve son durum yazılır: arada
//!    kapanırsa bir sonraki tur yerel belgeleri yeniden görür, veri kaybolmaz.
//!
//! Otomatik turlar (aşama 4): yerel değişiklikten birkaç saniye sonra, kasa
//! açılınca, klasörde başka cihazın paketi değişince ve aralıklarla. Hiçbir
//! şey değişmediyse dosya yazılmaz (izleyici kendi yazdığımızla döngüye
//! girmesin).

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use domain::Secret;
use domain::library::HostKey;
use domain::settings::SyncSettings;
use domain::sync::{self, Conflict, SyncState};
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};
use store::backup::Bundle;
use store::sync_file::{self as sync_file, ConflictLog, LocalBase, SyncError, SyncFolder, SyncKey};

use super::gdrive::{self, Drive};
use super::remote::{self, BackupItem, Remote};
use super::{LibraryService, SettingsService, SnippetService, VaultService};

/// Yerel değişiklik yüzünden en çok bu kadar kez baştan alınır.
const MAX_ATTEMPTS: u32 = 3;
/// Yerel değişiklikten sonra bekleme (art arda değişiklikler tek tur olsun).
const AFTER_CHANGE: Duration = Duration::from_secs(5);
/// Başka cihazın paketi değişince bekleme (bulut aracı yazmayı bitirsin).
const AFTER_REMOTE: Duration = Duration::from_secs(3);
/// Düzenli tur aralığı: Drive'da değişiklik bildirimi yok, her dakika
/// bakılır (değişmeyen dosya indirilmez, hiçbir şey yazılmaz).
const TICK_SECS: u32 = 60;
/// Klasörde izleyici var; izleyici çalışmayan ağ klasörleri için bu kadar
/// tikte bir tur.
const FOLDER_TICKS: u32 = 3;
/// Eşitleme klasörüne genel yedek bu sıklıkla (günde bir).
const BACKUP_EVERY_SECS: u64 = 24 * 60 * 60;
/// Geri yüklemeden önce şu anki hâl (veri dizininde).
pub const SAFETY_BACKUP: &str = "geri-yukleme-oncesi.bak";

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct SyncService {
        pub settings: OnceCell<SettingsService>,
        pub library: OnceCell<LibraryService>,
        pub snippets: OnceCell<SnippetService>,
        pub vault: OnceCell<VaultService>,
        /// Eşitleme sürüyor.
        pub running: Cell<bool>,
        /// Son turun hatası ya da uyarısı (kullanıcıya gösterilir).
        pub problem: RefCell<Option<String>>,
        /// Başka cihazın sürümüne yenilen yerel değişiklikler (son turda
        /// dosyadan okunan liste).
        pub conflicts: RefCell<Vec<Conflict>>,
        /// Tur sonucu yerel belgelere yazılıyor: bu sırada gelen değişiklik
        /// sinyalleri yeni tur istemez.
        pub applying: Cell<bool>,
        /// Bekleyen otomatik tur.
        pub pending: RefCell<Option<glib::SourceId>>,
        /// Klasör izleyicisi ve izlenen klasör.
        pub monitor: RefCell<Option<gio::FileMonitor>>,
        pub monitored: RefCell<Option<String>>,
        /// Son turda klasörde paketi okunan öbür bilgisayarlar.
        pub peers: RefCell<Vec<Peer>>,
        /// Google Drive oturumu (erişim belirteci ve indirme önbelleği).
        pub drive: RefCell<Option<Drive>>,
        pub ticks: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SyncService {
        const NAME: &'static str = "SshAlperenSyncService";
        type Type = super::SyncService;
    }

    impl ObjectImpl for SyncService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    // Durum değişti (açıldı, kapandı, tur başladı/bitti).
                    Signal::builder("changed").build(),
                    // Bir turda yerel değişiklikler başka cihazın sürümüne yenildi.
                    Signal::builder("new-conflicts")
                        .param_types([u32::static_type()])
                        .build(),
                ]
            })
        }
    }
}

glib::wrapper! {
    pub struct SyncService(ObjectSubclass<imp::SyncService>);
}

/// Eşitlemedeki başka bir bilgisayar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub device: String,
    /// Okunur ad (bilgisayar adı); eski sürümün paketinde boş.
    pub name: String,
    /// Paketini son yazdığı an.
    pub written_at: u64,
}

impl Peer {
    pub fn title(&self) -> String {
        if self.name.is_empty() {
            format!("Bilgisayar {}", &self.device[..self.device.len().min(6)])
        } else {
            self.name.clone()
        }
    }
}

/// Bir turun sonucu.
#[derive(Debug, Default)]
pub struct Report {
    /// Okunan öbür cihaz paketi sayısı.
    pub devices: usize,
    /// Bu turda yenilen yerel değişiklikler.
    pub conflicts: usize,
    /// Okunamayan paketler (dosya adı: neden).
    pub unreadable: Vec<String>,
}

/// Eşitlemenin açılacağı yer.
#[derive(Debug, Clone)]
pub enum Target {
    /// Seçilen klasör (Nextcloud, Syncthing…); `uri` ağ klasörünü yeniden
    /// bağlamak için.
    Folder { path: PathBuf, uri: Option<String> },
    /// Google Drive'ın uygulama alanı.
    Drive {
        drive: Drive,
        refresh: Secret,
        account: String,
    },
}

impl Target {
    fn remote(&self) -> Remote {
        match self {
            Target::Folder { path, .. } => Remote::Folder(path.clone()),
            Target::Drive { drive, .. } => Remote::Drive(drive.clone()),
        }
    }
}

impl SyncService {
    pub fn new(
        settings: &SettingsService,
        library: &LibraryService,
        snippets: &SnippetService,
        vault: &VaultService,
    ) -> Self {
        let service: Self = glib::Object::new();
        let imp = service.imp();
        let _ = imp.settings.set(settings.clone());
        let _ = imp.library.set(library.clone());
        let _ = imp.snippets.set(snippets.clone());
        let _ = imp.vault.set(vault.clone());
        vault.connect_password_changed(glib::clone!(
            #[weak]
            service,
            move |password| service.rewrite_envelope(password.clone())
        ));
        service.watch();
        service
    }

    // --- Otomatik eşitleme ---

    fn watch(&self) {
        self.library().connect_changed(glib::clone!(
            #[weak(rename_to = service)]
            self,
            move |_| service.local_changed()
        ));
        self.snippets().connect_changed(glib::clone!(
            #[weak(rename_to = service)]
            self,
            move |_| service.local_changed()
        ));
        // Kilit açılınca da (açılışta hatırlanan parolayla) tur çalışır.
        self.vault().connect_changed(glib::clone!(
            #[weak(rename_to = service)]
            self,
            move |_| {
                service.local_changed();
                service.emit_changed();
            }
        ));
        self.settings().connect_changed(glib::clone!(
            #[weak(rename_to = service)]
            self,
            move |_| service.update_monitor()
        ));
        glib::timeout_add_seconds_local(
            TICK_SECS,
            glib::clone!(
                #[weak(rename_to = service)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let tick = service.imp().ticks.get().wrapping_add(1);
                    service.imp().ticks.set(tick);
                    if service.sync_settings().uses_drive() || tick % FOLDER_TICKS == 0 {
                        service.schedule(Duration::ZERO);
                    }
                    glib::ControlFlow::Continue
                }
            ),
        );
        self.update_monitor();
    }

    fn local_changed(&self) {
        if !self.imp().applying.get() {
            self.schedule(AFTER_CHANGE);
        }
    }

    fn can_run_automatically(&self) -> bool {
        self.is_enabled() && self.vault().is_unlocked()
    }

    /// `delay` sonra bir tur; bekleyen varsa yerine geçer.
    fn schedule(&self, delay: Duration) {
        if !self.can_run_automatically() {
            return;
        }
        if let Some(id) = self.imp().pending.take() {
            id.remove();
        }
        let id = glib::timeout_add_local_once(
            delay,
            glib::clone!(
                #[weak(rename_to = service)]
                self,
                move || {
                    service.imp().pending.take();
                    service.run_automatically();
                }
            ),
        );
        self.imp().pending.replace(Some(id));
    }

    fn run_automatically(&self) {
        if !self.can_run_automatically() {
            return;
        }
        if self.is_running() {
            self.schedule(AFTER_CHANGE);
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = service)]
            self,
            async move {
                let _ = service.sync_now().await;
            }
        ));
    }

    /// Klasörde başka cihazın paketi değişince tur. Klasör değişince
    /// izleyici yenilenir.
    fn update_monitor(&self) {
        let settings = self.sync_settings();
        let folder = settings.folder.clone().filter(|_| settings.is_enabled());
        if *self.imp().monitored.borrow() == folder {
            return;
        }
        self.imp().monitored.replace(folder.clone());
        if let Some(old) = self.imp().monitor.take() {
            old.cancel();
        }
        let (Some(folder), Some(device)) = (folder, settings.device) else {
            return;
        };
        let own = SyncFolder::package_name(&device);
        let monitor = match gio::File::for_path(&folder)
            .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        {
            Ok(m) => m,
            Err(e) => {
                tracing::debug!("eşitleme klasörü izlenemiyor: {e}");
                return;
            }
        };
        monitor.connect_changed(glib::clone!(
            #[weak(rename_to = service)]
            self,
            move |_, file, _, event| {
                use gio::FileMonitorEvent as E;
                if !matches!(
                    event,
                    E::Created | E::ChangesDoneHint | E::MovedIn | E::Renamed
                ) {
                    return;
                }
                let name = file
                    .basename()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name != own && SyncFolder::is_package(&name) {
                    service.schedule(AFTER_REMOTE);
                }
            }
        ));
        self.imp().monitor.replace(Some(monitor));
    }

    fn settings(&self) -> &SettingsService {
        self.imp().settings.get().expect("new() ayarlar")
    }

    fn library(&self) -> &LibraryService {
        self.imp().library.get().expect("new() ayarlar")
    }

    fn snippets(&self) -> &SnippetService {
        self.imp().snippets.get().expect("new() ayarlar")
    }

    fn vault(&self) -> &VaultService {
        self.imp().vault.get().expect("new() ayarlar")
    }

    fn emit_changed(&self) {
        self.emit_by_name::<()>("changed", &[]);
    }

    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("changed", false, glib::closure_local!(move |s: &Self| f(s)))
    }

    pub fn connect_new_conflicts<F: Fn(&Self, u32) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "new-conflicts",
            false,
            glib::closure_local!(move |s: &Self, n: u32| f(s, n)),
        )
    }

    /// Bekleyen ya da süren tur var mı (kapanışta beklenir)?
    pub fn has_pending(&self) -> bool {
        self.imp().pending.borrow().is_some() || self.is_running()
    }

    /// Kapanışta: süren tur bitsin, bekleyen tur hemen çalışsın. En çok
    /// `limit` beklenir; bulut klasörü yanıt vermezse kapanış takılmaz.
    pub async fn finish_pending(&self, limit: Duration) {
        let had_pending = match self.imp().pending.take() {
            Some(id) => {
                id.remove();
                true
            }
            None => false,
        };
        let service = self.clone();
        let work = async move {
            while service.is_running() {
                glib::timeout_future(Duration::from_millis(100)).await;
            }
            if had_pending && service.can_run_automatically() {
                let _ = service.sync_now().await;
            }
        };
        if glib::future_with_timeout(limit, work).await.is_err() {
            tracing::info!("kapanışta eşitleme yetişmedi; sonraki açılışta gider");
        }
    }

    pub fn sync_settings(&self) -> SyncSettings {
        self.settings().get().sync
    }

    pub fn is_enabled(&self) -> bool {
        self.sync_settings().is_enabled()
    }

    pub fn is_running(&self) -> bool {
        self.imp().running.get()
    }

    pub fn problem(&self) -> Option<String> {
        self.imp().problem.borrow().clone()
    }

    pub fn conflict_count(&self) -> usize {
        self.imp().conflicts.borrow().len()
    }

    /// Kasadaki eşitleme anahtarı (kasa açıksa).
    fn key(&self) -> Result<SyncKey, String> {
        let data = self.vault().data().ok_or("Kasa kilitli")?;
        data.sync_key
            .as_ref()
            .and_then(SyncKey::from_secret)
            .ok_or_else(|| {
                "Eşitleme anahtarı bu kasada yok; eşitlemeyi kapatıp yeniden aç".to_string()
            })
    }

    /// Eşitlemenin yazılacağı yer.
    fn remote(&self) -> Result<Remote, String> {
        let settings = self.sync_settings();
        if settings.uses_drive() {
            if let Some(drive) = self.imp().drive.borrow().as_ref() {
                return Ok(Remote::Drive(drive.clone()));
            }
            let token = self
                .vault()
                .data()
                .ok_or("Kasa kilitli")?
                .drive_token
                .clone()
                .ok_or(gdrive::EXPIRED)?;
            let drive = Drive::new(token);
            self.imp().drive.replace(Some(drive.clone()));
            return Ok(Remote::Drive(drive));
        }
        let enabled = settings.is_enabled();
        settings
            .folder
            .filter(|_| enabled)
            .map(|f| Remote::Folder(f.into()))
            .ok_or_else(|| "Eşitleme açık değil".into())
    }

    /// Yer hazır (ağ klasörü bağlı değilse bağlanır).
    async fn ready_remote(&self) -> Result<Remote, String> {
        let remote = self.remote()?;
        if let Remote::Folder(path) = &remote {
            let folder = path.to_string_lossy().into_owned();
            self.ensure_mounted(&folder, self.sync_settings().folder_uri.as_deref())
                .await?;
        }
        Ok(remote)
    }

    /// Orada başka bir cihaz eşitlemeyi açmış mı (anahtar zarfı var mı)?
    pub async fn has_envelope(target: &Target) -> Result<bool, String> {
        Ok(target.remote().read_envelope().await?.is_some())
    }

    /// Eşitlemeyi açar. Zarf varsa `password` onu açar (eşitlemeyi ilk açan
    /// cihazın ana parolası); yoksa bu kasanın ana parolası olmalıdır ve yeni
    /// bir eşitleme anahtarı üretilir. Ardından ilk tur çalışır.
    pub async fn enable(&self, target: Target, password: Secret) -> Result<Report, String> {
        if !self.vault().is_unlocked() {
            return Err("Önce kasanın kilidini aç".into());
        }
        let remote = target.remote();
        let envelope = remote.read_envelope().await?;
        let joining = envelope.is_some();
        if !joining && !self.vault().verify_password(password.clone()).await {
            return Err("Ana parola yanlış".into());
        }
        let (key, new_envelope) = gtk::gio::spawn_blocking(move || match envelope {
            Some(bytes) => sync_file::open_envelope(&bytes, &password).map(|k| (k, None)),
            None => {
                let key = SyncKey::generate()?;
                let sealed = sync_file::seal_envelope(&key, &password)?;
                Ok((key, Some(sealed)))
            }
        })
        .await
        .map_err(|_| "Eşitleme açılamadı".to_string())?
        .map_err(|e| sync_message(&e))?;
        if let Some(bytes) = new_envelope {
            remote.write_envelope(bytes).await?;
        }

        // Eski sıralı kayıt numaraları cihazlar arasında çakışır; bir kez
        // yenilerine taşınır, kasadaki kimlik bilgileri de birlikte.
        let mut moved_hosts = Vec::new();
        self.library()
            .update(|lib| moved_hosts = lib.reassign_legacy_ids());
        self.snippets().update(|s| {
            s.reassign_legacy_ids();
        });
        let secret = key.to_secret();
        let drive_token = match &target {
            Target::Drive { refresh, .. } => Some(refresh.clone()),
            Target::Folder { .. } => None,
        };
        self.vault().update(move |v| {
            for (old, new) in &moved_hosts {
                v.move_credential(&HostKey::Saved(*old), &HostKey::Saved(*new));
            }
            v.sync_key = Some(secret);
            v.drive_token = drive_token;
        })?;
        // Eski son durum başka bir anahtarla yazılmış olabilir: ilk tur sayılır.
        let _ = gtk::gio::spawn_blocking(|| {
            LocalBase::open_default()?.remove()?;
            ConflictLog::open_default()?.remove()
        })
        .await;

        let (folder, folder_uri, drive_account) = match &target {
            Target::Folder { path, uri } => (
                Some(path.to_str().ok_or("Klasör yolu okunamıyor")?.to_string()),
                uri.clone().filter(|u| !u.starts_with("file://")),
                None,
            ),
            Target::Drive { account, .. } => (None, None, Some(account.clone())),
        };
        self.imp().drive.replace(match target {
            Target::Drive { drive, .. } => Some(drive),
            Target::Folder { .. } => None,
        });
        let device = self.sync_settings().device.unwrap_or_else(new_device_id);
        self.settings().update(|s| {
            s.sync = SyncSettings {
                folder,
                folder_uri,
                drive_account,
                device: Some(device),
                last_sync: None,
                never_offer: s.sync.never_offer,
                last_backup: None,
            };
        });
        self.imp().conflicts.borrow_mut().clear();
        self.emit_changed();
        self.sync_now().await
    }

    /// Eşitlemeyi kapatır: bu cihazın paketi oradan, son durum, eşitleme
    /// anahtarı ve Google oturumu bu cihazdan silinir. Hostlar yerinde kalır.
    pub async fn disable(&self) {
        let settings = self.sync_settings();
        if let (Ok(remote), Some(device)) = (self.remote(), settings.device) {
            if let Err(e) = remote.remove_package(&device).await {
                tracing::warn!("eşitleme dosyası silinemedi: {e}");
            }
            if let Remote::Drive(drive) = &remote {
                drive.revoke().await;
            }
        }
        let removed = gtk::gio::spawn_blocking(|| {
            LocalBase::open_default()?.remove()?;
            ConflictLog::open_default()?.remove()?;
            Ok::<(), SyncError>(())
        })
        .await;
        if let Ok(Err(e)) = removed {
            tracing::warn!("eşitleme dosyaları silinemedi: {e}");
        }
        // Kasa kilitliyse anahtar kalır; zararsızdır, yeniden açınca ezilir.
        let _ = self.vault().update(|v| {
            v.sync_key = None;
            v.drive_token = None;
        });
        self.imp().drive.replace(None);
        self.settings().update(|s| {
            s.sync = SyncSettings {
                never_offer: s.sync.never_offer,
                ..SyncSettings::default()
            };
        });
        self.imp().problem.replace(None);
        self.imp().conflicts.borrow_mut().clear();
        self.emit_changed();
    }

    /// Bir eşitleme turu. Sürüyorsa yenisi başlamaz.
    pub async fn sync_now(&self) -> Result<Report, String> {
        if self.imp().running.replace(true) {
            return Err("Eşitleme zaten sürüyor".into());
        }
        self.emit_changed();
        let result = self.run().await;
        self.imp().running.set(false);
        match &result {
            Ok(report) => {
                let problem = (!report.unreadable.is_empty()).then(|| {
                    format!(
                        "Okunamayan eşitleme dosyası: {}",
                        report.unreadable.join("; ")
                    )
                });
                self.imp().problem.replace(problem);
                if report.conflicts > 0 {
                    let n = u32::try_from(report.conflicts).unwrap_or(u32::MAX);
                    self.emit_by_name::<()>("new-conflicts", &[&n]);
                }
                let now = unix_now();
                self.settings().update(|s| s.sync.last_sync = Some(now));
                self.backup_if_due();
            }
            Err(e) => {
                tracing::info!("eşitleme olmadı: {e}");
                self.imp().problem.replace(Some(e.clone()));
            }
        }
        self.emit_changed();
        result
    }

    async fn run(&self) -> Result<Report, String> {
        let device = self.sync_settings().device.ok_or("Eşitleme açık değil")?;
        let remote = self.ready_remote().await?;
        let name = computer_name();
        for _ in 0..MAX_ATTEMPTS {
            let key = self.key()?;
            let vault = self.vault().data().ok_or("Kasa kilitli")?;
            let library = self.library().get();
            let snippets = self.snippets().get();
            let current = sync::snapshot(&library, &snippets, &vault);

            let files = remote.packages().await?;
            let (device_c, current_c, key_c, name_c) =
                (device.clone(), current.clone(), key.clone(), name.clone());
            let round = gtk::gio::spawn_blocking(move || {
                read_and_merge(files, &device_c, &name_c, &current_c, &key_c)
            })
            .await
            .map_err(|_| "Eşitleme yarıda kaldı".to_string())?
            .map_err(|e| sync_message(&e))?;

            // Okurken kullanıcı bir şey değiştirdiyse yeniden başla.
            let Some(vault_now) = self.vault().data() else {
                return Err("Kasa kilitlendi".into());
            };
            if sync::snapshot(&self.library().get(), &self.snippets().get(), &vault_now) != current
            {
                continue;
            }

            let Round {
                merged,
                unchanged,
                peers,
                unreadable,
                mut saved_conflicts,
            } = round;
            let devices = peers.len();
            self.imp().peers.replace(peers);
            let report = Report {
                devices,
                conflicts: merged.conflicts.len(),
                unreadable,
            };
            if unchanged {
                self.imp().conflicts.replace(saved_conflicts);
                return Ok(report);
            }

            let snapshot = merged.state.snapshot();
            let (mut lib, snips, data) = sync::apply(&snapshot, &library, &snippets, &vault_now);
            lib.sync_vault_flags(|k| data.credential(k).is_some());
            self.imp().applying.set(true);
            self.library().update(|l| *l = lib);
            self.snippets().update(|s| *s = snips);
            let saved = self.vault().update(|v| *v = data);
            self.library().flush();
            self.snippets().flush();
            self.imp().applying.set(false);
            saved?;

            let new_conflicts = !merged.conflicts.is_empty();
            saved_conflicts.extend(merged.conflicts);
            let (state, conflicts) = (merged.state, saved_conflicts.clone());
            let (key_c, state_c) = (key.clone(), state.clone());
            let package = gtk::gio::spawn_blocking(move || key_c.seal_state(&state_c))
                .await
                .map_err(|_| "Eşitleme yarıda kaldı".to_string())?
                .map_err(|e| sync_message(&e))?;
            remote.write_package(&device, package).await?;
            gtk::gio::spawn_blocking(move || {
                LocalBase::open_default()?.save(&key, &state)?;
                if new_conflicts {
                    ConflictLog::open_default()?.save(&key, &conflicts)?;
                }
                Ok::<(), SyncError>(())
            })
            .await
            .map_err(|_| "Eşitleme yarıda kaldı".to_string())?
            .map_err(|e| sync_message(&e))?;
            self.imp().conflicts.replace(saved_conflicts);
            return Ok(report);
        }
        Err("Eşitleme sırasında değişiklik sürüyor; biraz sonra yeniden dene".into())
    }

    // --- Genel yedek (ADR 0018 eki) ---

    /// Hostlar, parçacıklar ve kasa; kasanın anahtarıyla şifreli.
    fn create_backup(&self) -> Result<Vec<u8>, String> {
        let vault = self.vault().data().ok_or("Önce kasanın kilidini aç")?;
        let bundle = Bundle {
            version: Bundle::CURRENT_VERSION,
            created_at: unix_now(),
            computer: computer_name(),
            snapshot: sync::snapshot(&self.library().get(), &self.snippets().get(), &vault),
        };
        self.vault().seal_backup(&bundle)
    }

    /// Eşitlemenin yerine (Drive ya da klasör) yedek alır; 3 günden eskiler
    /// silinir (en yenisi hep kalır).
    pub async fn backup_now(&self) -> Result<(), String> {
        let remote = self.ready_remote().await?;
        let bytes = self.create_backup()?;
        remote
            .write_backup(&stamp_now(), &backup_cutoff(), bytes)
            .await
            .map_err(|e| format!("Yedeklenemedi: {e}"))?;
        let now = unix_now();
        self.settings().update(|s| s.sync.last_backup = Some(now));
        self.emit_changed();
        Ok(())
    }

    /// Yedeklerin durduğu yerin adı.
    pub fn backup_place(&self) -> String {
        match self.remote() {
            Ok(Remote::Drive(_)) => "Google Drive".into(),
            _ => "eşitleme klasörü › sshalperen-yedekler".into(),
        }
    }

    /// Seçilen dosyaya yedek alır (eşitleme kapalıyken).
    pub async fn backup_to_file(&self, path: PathBuf) -> Result<(), String> {
        let bytes = self.create_backup()?;
        gtk::gio::spawn_blocking(move || store::secure_fs::export_private(&path, &bytes))
            .await
            .map_err(|_| "Yedeklenemedi".to_string())?
            .map_err(|e| format!("Yedeklenemedi: {e}"))
    }

    /// Kayıtlı yedekler, en yeni önce.
    pub async fn list_backups(&self) -> Vec<BackupItem> {
        let Ok(remote) = self.ready_remote().await else {
            return Vec::new();
        };
        remote.backups().await.unwrap_or_else(|e| {
            tracing::info!("yedekler listelenemedi: {e}");
            Vec::new()
        })
    }

    /// Kayıtlı bir yedeği okur.
    pub async fn read_backup_item(&self, item: &BackupItem) -> Result<Vec<u8>, String> {
        let drive = self.imp().drive.borrow().clone();
        remote::read_backup(&item.place, drive.as_ref()).await
    }

    /// Yedek dosyasını okur.
    pub async fn read_backup(path: PathBuf) -> Result<Vec<u8>, String> {
        remote::read_backup(&remote::BackupPlace::File(path), None).await
    }

    /// Yedeği ana parolayla açar (Argon2: ayrı iş parçacığında).
    pub async fn open_backup(bytes: Vec<u8>, password: Secret) -> Result<Bundle, String> {
        gtk::gio::spawn_blocking(move || store::backup::open(&bytes, &password))
            .await
            .map_err(|_| "Açılamadı".to_string())?
            .map_err(|e| match e {
                store::vault::VaultError::WrongPassword => {
                    "Parola yanlış (yedeğin alındığı andaki ana parola gerekir)".to_string()
                }
                e => format!("Yedek açılamadı: {e}"),
            })
    }

    /// Yedeği uygular: hostlar, parçacıklar ve kasa yedekteki hâline döner;
    /// cihaza özgü olanlar korunur. Önce şu anki hâl veri dizinine yedeklenir.
    /// Eşitleme açıksa sonraki turda öbür bilgisayarlara da gider.
    pub async fn restore_backup(&self, bundle: Bundle) -> Result<(), String> {
        let safety = self.create_backup()?;
        gtk::gio::spawn_blocking(move || {
            let path = store::paths::data_dir()?.join(SAFETY_BACKUP);
            store::secure_fs::write_private_atomic(&path, &safety)
        })
        .await
        .map_err(|_| "Şu anki hâl yedeklenemedi".to_string())?
        .map_err(|e| format!("Şu anki hâl yedeklenemedi: {e}"))?;
        let vault = self.vault().data().ok_or("Önce kasanın kilidini aç")?;
        let (mut lib, snips, data) = sync::apply(
            &bundle.snapshot,
            &self.library().get(),
            &self.snippets().get(),
            &vault,
        );
        lib.sync_vault_flags(|k| data.credential(k).is_some());
        self.vault().update(|v| *v = data)?;
        self.library().update(|l| *l = lib);
        self.snippets().update(|s| *s = snips);
        self.library().flush();
        self.snippets().flush();
        Ok(())
    }

    /// Eşitleme turundan sonra: son yedek bir günden eskiyse klasöre yedek.
    fn backup_if_due(&self) {
        let settings = self.sync_settings();
        let due = settings
            .last_backup
            .is_none_or(|at| unix_now().saturating_sub(at) >= BACKUP_EVERY_SECS);
        if !due || !self.can_run_automatically() {
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = service)]
            self,
            async move {
                if let Err(e) = service.backup_now().await {
                    tracing::info!("günlük yedek alınamadı: {e}");
                }
            }
        ));
    }

    // --- Bilgisayarlar ---

    /// Son turda görülen öbür bilgisayarlar (en son yazan önce).
    pub fn peers(&self) -> Vec<Peer> {
        let mut peers = self.imp().peers.borrow().clone();
        peers.sort_by_key(|p| std::cmp::Reverse(p.written_at));
        peers
    }

    /// Bu bilgisayarın listede görünen adı.
    pub fn own_name(&self) -> String {
        computer_name()
    }

    /// Kazanan cihazın adı (çakışmalarda); bilinmiyorsa "başka bilgisayar".
    pub fn peer_title(&self, device: &str) -> String {
        self.imp()
            .peers
            .borrow()
            .iter()
            .find(|p| p.device == device)
            .map(Peer::title)
            .unwrap_or_else(|| "başka bilgisayar".into())
    }

    /// Artık kullanılmayan bir bilgisayarın paketini klasörden siler. Hâlâ
    /// eşitliyorsa sonraki turunda yeniden yazar; kayıtlar zaten birleşmiştir.
    pub async fn remove_peer(&self, device: &str) -> Result<(), String> {
        if !SyncSettings::is_device_id(device) {
            return Err("Geçersiz cihaz kimliği".into());
        }
        self.ready_remote().await?.remove_package(device).await?;
        self.imp().peers.borrow_mut().retain(|p| p.device != device);
        self.emit_changed();
        Ok(())
    }

    /// Klasör yoksa ve bir ağ adresi biliniyorsa bağlar (GNOME'un Google
    /// Drive'ı Dosyalar'da açılana kadar bağlı olmayabilir).
    async fn ensure_mounted(&self, folder: &str, uri: Option<&str>) -> Result<(), String> {
        if std::path::Path::new(folder).is_dir() {
            return Ok(());
        }
        let Some(uri) = uri else {
            return Err("Eşitleme klasörü bulunamadı (bağlı değil ya da silinmiş)".into());
        };
        let file = gio::File::for_uri(uri);
        let mounted = file
            .mount_enclosing_volume_future(gio::MountMountFlags::NONE, gio::MountOperation::NONE)
            .await;
        if let Err(e) = mounted
            && !e.matches(gio::IOErrorEnum::AlreadyMounted)
        {
            tracing::info!("eşitleme klasörü bağlanamadı: {e}");
            return Err("Eşitleme klasörü bağlanamadı (internet ya da hesap bağlantısı?)".into());
        }
        if !std::path::Path::new(folder).is_dir() {
            return Err("Eşitleme klasörü bulunamadı (bağlı değil ya da silinmiş)".into());
        }
        // İzleyici klasör yokken kurulmuştu; yeniden kur.
        if let Some(old) = self.imp().monitor.take() {
            old.cancel();
        }
        self.imp().monitored.replace(None);
        self.update_monitor();
        Ok(())
    }

    // --- Çakışmalar ---

    pub fn conflicts(&self) -> Vec<Conflict> {
        self.imp().conflicts.borrow().clone()
    }

    /// Kullanıcıya gösterilecek tür ve ad (içerik değil).
    pub fn describe(&self, conflict: &Conflict) -> (&'static str, String) {
        sync::describe(conflict, &self.library().get())
    }

    /// Yenilen sürümü geri getirir; sonraki turda öbür cihazlara gider.
    pub fn restore_conflict(&self, conflict: &Conflict) -> Result<(), String> {
        let vault = self.vault().data().ok_or("Kasa kilitli")?;
        let (mut lib, snips, data) = sync::restore(
            conflict,
            &self.library().get(),
            &self.snippets().get(),
            &vault,
        );
        lib.sync_vault_flags(|k| data.credential(k).is_some());
        self.vault().update(|v| *v = data)?;
        self.library().update(|l| *l = lib);
        self.snippets().update(|s| *s = snips);
        self.forget_conflicts(|c| c == conflict);
        Ok(())
    }

    /// Çakışmayı listeden siler (kazanan sürüm kalır).
    pub fn dismiss_conflict(&self, conflict: &Conflict) {
        self.forget_conflicts(|c| c == conflict);
    }

    pub fn dismiss_all_conflicts(&self) {
        self.forget_conflicts(|_| true);
    }

    fn forget_conflicts(&self, remove: impl Fn(&Conflict) -> bool) {
        self.imp().conflicts.borrow_mut().retain(|c| !remove(c));
        self.emit_changed();
        let Ok(key) = self.key() else {
            return;
        };
        let conflicts = self.conflicts();
        glib::spawn_future_local(async move {
            let saved = gtk::gio::spawn_blocking(move || {
                ConflictLog::open_default()?.save(&key, &conflicts)
            })
            .await;
            if let Ok(Err(e)) = saved {
                tracing::warn!("çakışma listesi kaydedilemedi: {e}");
            }
        });
    }

    /// Ana parola değişti: zarf yeni parolayla yazılır (öbür cihazlar
    /// katılırken yeni parolayı girer).
    fn rewrite_envelope(&self, password: Secret) {
        let Ok(remote) = self.remote() else {
            return;
        };
        let Ok(key) = self.key() else {
            return;
        };
        glib::spawn_future_local(async move {
            let sealed =
                gtk::gio::spawn_blocking(move || sync_file::seal_envelope(&key, &password)).await;
            let written = match sealed {
                Ok(Ok(bytes)) => remote.write_envelope(bytes).await,
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => Err("yarıda kaldı".into()),
            };
            if let Err(e) = written {
                tracing::warn!("eşitleme anahtarı zarfı yeniden yazılamadı: {e}");
            }
        });
    }
}

struct Round {
    merged: sync::Merged,
    /// Ne yerelde ne klasörde değişiklik var: hiçbir şey yazılmaz.
    unchanged: bool,
    peers: Vec<Peer>,
    unreadable: Vec<String>,
    /// Daha önce saklanan çakışmalar.
    saved_conflicts: Vec<Conflict>,
}

/// İş parçacığında: son durumla karşılaştır, öbür paketleri oku, birleştir.
fn read_and_merge(
    files: Vec<(String, Vec<u8>)>,
    device: &str,
    name: &str,
    current: &sync::Snapshot,
    key: &SyncKey,
) -> Result<Round, SyncError> {
    let base = LocalBase::open_default()?.load(key)?;
    let now = unix_now();
    let (mine, changed) = match &base {
        Some(base) => sync::track(base, current, now),
        // İlk tur (bu cihaz yeni katılıyor ya da eşitlemeyi ilk açan): yerel
        // kayıtlar en eski sayılır; klasörde aynı kaydın sürümü varsa o
        // kazanır, yalnızca bu cihazda olanlar eklenir. Çakışma sayılmaz.
        None => {
            let (state, _) = sync::track(&SyncState::new(device), current, 1);
            (state, Default::default())
        }
    };
    let (others, bad) = sync_file::open_others(key, device, files);
    let peers = others
        .iter()
        .map(|o| Peer {
            device: o.device.clone(),
            name: o.name.clone(),
            written_at: o.written_at,
        })
        .collect();
    let mut merged = sync::merge(&mine, &others, &changed, now);
    let unchanged = base
        .as_ref()
        .is_some_and(|b| b.same_content(&merged.state) && b.name == name)
        && merged.state.snapshot() == *current;
    merged.state.name = name.to_string();
    merged.state.written_at = now;
    let unreadable = bad
        .into_iter()
        .map(|u| format!("{}: {}", u.file, u.error))
        .collect();
    // Başka anahtarla yazılmış eski liste okunamaz; yok sayılır.
    let saved_conflicts = ConflictLog::open_default()?.load(key).unwrap_or_default();
    Ok(Round {
        merged,
        unchanged,
        peers,
        unreadable,
        saved_conflicts,
    })
}

/// Bu bilgisayarın okunur adı (paket başlığında; öbür bilgisayarlarda
/// listede görünür). Denetim karakterleri atılır, uzunluk sınırlıdır.
fn computer_name() -> String {
    glib::host_name()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Yedek dosyası adındaki an: `YYYYMMDD-HHMMSS` (yerel saat).
fn stamp_now() -> String {
    glib::DateTime::now_local()
        .and_then(|d| d.format("%Y%m%d-%H%M%S"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| unix_now().to_string())
}

/// Bundan eski yedekler silinir (`store::backup::KEEP_DAYS` gün önce).
fn backup_cutoff() -> String {
    glib::DateTime::now_local()
        .and_then(|d| d.add_days(-store::backup::KEEP_DAYS))
        .and_then(|d| d.format("%Y%m%d-%H%M%S"))
        .map(|s| s.to_string())
        // Saat okunamazsa hiçbir şey süre aşımıyla silinmez.
        .unwrap_or_else(|_| "0".into())
}

/// `YYYYMMDD-HHMMSS` → `22.12.2026 14:05`.
pub fn stamp_text(stamp: &str) -> String {
    let d = |a: usize, b: usize| stamp.get(a..b).unwrap_or("");
    if stamp.len() >= 13 {
        format!(
            "{}.{}.{} {}:{}",
            d(6, 8),
            d(4, 6),
            d(0, 4),
            d(9, 11),
            d(11, 13)
        )
    } else {
        stamp.to_string()
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 16 onaltılık rakamlı rastgele cihaz kimliği.
fn new_device_id() -> String {
    format!("{:08x}{:08x}", glib::random_int(), glib::random_int())
}

fn sync_message(e: &SyncError) -> String {
    let mut s = e.to_string();
    if let Some(first) = s.get(..1) {
        s = first.to_uppercase() + &s[1..];
    }
    s
}
