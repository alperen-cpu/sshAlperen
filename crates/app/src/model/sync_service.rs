//! Cihazlar arası eşitleme (ADR 0027): klasör seçimi, eşitleme anahtarı,
//! "Şimdi eşitle". Birleştirme kuralları `domain::sync`te, dosyalar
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

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::sync::OnceLock;

use domain::Secret;
use domain::library::HostKey;
use domain::settings::SyncSettings;
use domain::sync::{self, Conflict, SyncState};
use gtk::glib;
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use store::sync_file::{LocalBase, SyncError, SyncFolder, SyncKey};

use super::{LibraryService, SettingsService, SnippetService, VaultService};

/// Yerel değişiklik yüzünden en çok bu kadar kez baştan alınır.
const MAX_ATTEMPTS: u32 = 3;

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
        /// Bu oturumda başka cihazın sürümüne yenilen yerel değişiklikler
        /// (aşama 4'te listelenecek).
        pub conflicts: RefCell<Vec<Conflict>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SyncService {
        const NAME: &'static str = "SshAlperenSyncService";
        type Type = super::SyncService;
    }

    impl ObjectImpl for SyncService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            // Durum değişti (açıldı, kapandı, tur başladı/bitti).
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }
}

glib::wrapper! {
    pub struct SyncService(ObjectSubclass<imp::SyncService>);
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
        service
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

    /// Klasörde başka bir cihaz eşitlemeyi açmış mı (anahtar zarfı var mı)?
    pub async fn folder_has_envelope(folder: PathBuf) -> bool {
        gtk::gio::spawn_blocking(move || SyncFolder::new(folder).has_envelope())
            .await
            .unwrap_or(false)
    }

    /// Eşitlemeyi açar. Klasörde zarf varsa `password` onu açar (eşitlemeyi
    /// ilk açan cihazın ana parolası); yoksa bu kasanın ana parolası olmalıdır
    /// ve yeni bir eşitleme anahtarı üretilir. Ardından ilk tur çalışır.
    pub async fn enable(&self, folder: PathBuf, password: Secret) -> Result<Report, String> {
        if !self.vault().is_unlocked() {
            return Err("Önce kasanın kilidini aç".into());
        }
        let folder_text = folder
            .to_str()
            .map(str::to_string)
            .ok_or("Klasör yolu okunamıyor")?;
        let target = SyncFolder::new(folder.clone());
        let joining = Self::folder_has_envelope(folder.clone()).await;
        if !joining && !self.vault().verify_password(password.clone()).await {
            return Err("Ana parola yanlış".into());
        }
        let key = gtk::gio::spawn_blocking(move || {
            if joining {
                target.open_envelope(&password)
            } else {
                let key = SyncKey::generate()?;
                target.write_envelope(&key, &password)?;
                Ok(key)
            }
        })
        .await
        .map_err(|_| "Eşitleme açılamadı".to_string())?
        .map_err(|e| sync_message(&e))?;

        // Eski sıralı kayıt numaraları cihazlar arasında çakışır; bir kez
        // yenilerine taşınır, kasadaki kimlik bilgileri de birlikte.
        let mut moved_hosts = Vec::new();
        self.library()
            .update(|lib| moved_hosts = lib.reassign_legacy_ids());
        self.snippets().update(|s| {
            s.reassign_legacy_ids();
        });
        let secret = key.to_secret();
        self.vault().update(move |v| {
            for (old, new) in &moved_hosts {
                v.move_credential(&HostKey::Saved(*old), &HostKey::Saved(*new));
            }
            v.sync_key = Some(secret);
        })?;
        // Eski son durum başka bir anahtarla yazılmış olabilir: ilk tur sayılır.
        let _ = gtk::gio::spawn_blocking(|| LocalBase::open_default().map(|b| b.remove())).await;

        let device = self.sync_settings().device.unwrap_or_else(new_device_id);
        self.settings().update(|s| {
            s.sync = SyncSettings {
                folder: Some(folder_text),
                device: Some(device),
                last_sync: None,
            };
        });
        self.imp().conflicts.borrow_mut().clear();
        self.emit_changed();
        self.sync_now().await
    }

    /// Eşitlemeyi kapatır: bu cihazın paketi klasörden, son durum ve
    /// eşitleme anahtarı bu cihazdan silinir. Hostlar yerinde kalır.
    pub async fn disable(&self) {
        let settings = self.sync_settings();
        if let (Some(folder), Some(device)) = (settings.folder, settings.device) {
            let removed = gtk::gio::spawn_blocking(move || {
                SyncFolder::new(folder).remove_state(&device)?;
                LocalBase::open_default()?.remove()?;
                Ok::<(), SyncError>(())
            })
            .await;
            if let Ok(Err(e)) = removed {
                tracing::warn!("eşitleme dosyaları silinemedi: {e}");
            }
        }
        // Kasa kilitliyse anahtar kalır; zararsızdır, yeniden açınca ezilir.
        let _ = self.vault().update(|v| v.sync_key = None);
        self.settings().update(|s| s.sync = SyncSettings::default());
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
                let now = unix_now();
                self.settings().update(|s| s.sync.last_sync = Some(now));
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
        let settings = self.sync_settings();
        let (Some(folder), Some(device)) = (settings.folder, settings.device) else {
            return Err("Eşitleme açık değil".into());
        };
        for _ in 0..MAX_ATTEMPTS {
            let key = self.key()?;
            let vault = self.vault().data().ok_or("Kasa kilitli")?;
            let library = self.library().get();
            let snippets = self.snippets().get();
            let current = sync::snapshot(&library, &snippets, &vault);

            let (folder_c, device_c, current_c, key_c) =
                (folder.clone(), device.clone(), current.clone(), key.clone());
            let round = gtk::gio::spawn_blocking(move || {
                read_and_merge(&folder_c, &device_c, &current_c, &key_c)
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

            let merged = round.merged.state.snapshot();
            let (mut lib, snips, data) = sync::apply(&merged, &library, &snippets, &vault_now);
            lib.sync_vault_flags(|k| data.credential(k).is_some());
            self.library().update(|l| *l = lib);
            self.snippets().update(|s| *s = snips);
            self.vault().update(|v| *v = data)?;
            self.library().flush();
            self.snippets().flush();

            let state = round.merged.state;
            gtk::gio::spawn_blocking(move || {
                SyncFolder::new(folder).write_state(&key, &state)?;
                LocalBase::open_default()?.save(&key, &state)
            })
            .await
            .map_err(|_| "Eşitleme yarıda kaldı".to_string())?
            .map_err(|e| sync_message(&e))?;

            let conflicts = round.merged.conflicts.len();
            self.imp()
                .conflicts
                .borrow_mut()
                .extend(round.merged.conflicts);
            return Ok(Report {
                devices: round.devices,
                conflicts,
                unreadable: round.unreadable,
            });
        }
        Err("Eşitleme sırasında değişiklik sürüyor; biraz sonra yeniden dene".into())
    }

    /// Ana parola değişti: zarf yeni parolayla yazılır (öbür cihazlar
    /// katılırken yeni parolayı girer).
    fn rewrite_envelope(&self, password: Secret) {
        let Some(folder) = self.sync_settings().folder else {
            return;
        };
        let Ok(key) = self.key() else {
            return;
        };
        glib::spawn_future_local(async move {
            let written = gtk::gio::spawn_blocking(move || {
                SyncFolder::new(folder).write_envelope(&key, &password)
            })
            .await;
            if let Ok(Err(e)) = written {
                tracing::warn!("eşitleme anahtarı zarfı yeniden yazılamadı: {e}");
            }
        });
    }
}

struct Round {
    merged: sync::Merged,
    devices: usize,
    unreadable: Vec<String>,
}

/// İş parçacığında: son durumla karşılaştır, öbür paketleri oku, birleştir.
fn read_and_merge(
    folder: &str,
    device: &str,
    current: &sync::Snapshot,
    key: &SyncKey,
) -> Result<Round, SyncError> {
    let base = LocalBase::open_default()?.load(key)?;
    let now = unix_now();
    let (mine, changed) = match base {
        Some(base) => sync::track(&base, current, now),
        // İlk tur (bu cihaz yeni katılıyor ya da eşitlemeyi ilk açan): yerel
        // kayıtlar en eski sayılır; klasörde aynı kaydın sürümü varsa o
        // kazanır, yalnızca bu cihazda olanlar eklenir. Çakışma sayılmaz.
        None => {
            let (state, _) = sync::track(&SyncState::new(device), current, 1);
            (state, Default::default())
        }
    };
    let (others, bad) = SyncFolder::new(folder).read_others(key, device)?;
    let devices = others.len();
    let merged = sync::merge(&mine, &others, &changed, now);
    let unreadable = bad
        .into_iter()
        .map(|u| format!("{}: {}", u.file, u.error))
        .collect();
    Ok(Round {
        merged,
        devices,
        unreadable,
    })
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
