//! Kasanın çalışan uygulamadaki sahibi (ADR 0007). Kilitliyken içerik
//! bellekte yoktur; kilit açıkken `UnlockedVault` burada durur ve kilitlenince
//! (ya da uygulama kapanınca) bellekten silinir.
//!
//! Ana parola istenirse GNOME Anahtarlığı'nda hatırlanır (ADR 0010,
//! `model::keyring`); açılışta oradan okunup kasa sorulmadan açılır.
//!
//! İstenirse uygulamada bir süre klavye/fare işlemi olmayınca kasa kendiliğinden
//! kilitlenir (ADR 0017): pencere her işlemde `note_activity()` çağırır, burada
//! seyrek bir sayaç süreyi denetler.
//!
//! Argon2 yavaş olduğu için kilit açma, oluşturma ve parola değiştirme ayrı
//! bir iş parçacığında yapılır. Değişiklikler hemen kaydedilir (şifreleme
//! hızlıdır; anahtar zaten türetilmiştir).

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use domain::{Secret, VaultData};
use gtk::glib;
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use store::vault::{UnlockedVault, VaultError, VaultFile};

/// Ana parola değişince çağrılanlar (yeni parolayla): eşitleme zarfı
/// yeniden yazılır (ADR 0027).
type PasswordHook = Rc<dyn Fn(&Secret)>;

#[derive(Default)]
pub struct PasswordHooks(Vec<PasswordHook>);

impl std::fmt::Debug for PasswordHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PasswordHooks({})", self.0.len())
    }
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct VaultService {
        /// `None`: kasa konumu belirlenemedi (HOME yok); kasa kullanılamaz.
        pub file: OnceCell<Option<VaultFile>>,
        pub unlocked: RefCell<Option<UnlockedVault>>,
        /// Hatırlanan parolayla kilit açılıyor (anahtarlık + Argon2 sürer).
        pub unlocking: Cell<bool>,
        /// Ana parola GNOME Anahtarlığı'nda hatırlanıyor (kilit açıkken
        /// kenar çubuğundaki kasa kartı bunu söyler).
        pub remembered: Cell<bool>,
        /// Otomatik kilit süresi (`None`: kapalı).
        pub auto_lock: Cell<Option<Duration>>,
        /// Son klavye/fare işleminin zamanı (`glib::monotonic_time`, µs).
        pub last_activity: Cell<i64>,
        /// Otomatik kilit sayacı; yalnızca süre seçiliyken çalışır.
        pub auto_lock_timer: RefCell<Option<glib::SourceId>>,
        pub password_hooks: RefCell<PasswordHooks>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for VaultService {
        const NAME: &'static str = "SshAlperenVaultService";
        type Type = super::VaultService;
    }

    impl ObjectImpl for VaultService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    // Kilit durumu ya da içerik değişti.
                    Signal::builder("changed").build(),
                    // İşlem yapılmadığı için kendiliğinden kilitlendi.
                    Signal::builder("auto-locked").build(),
                ]
            })
        }
    }
}

glib::wrapper! {
    pub struct VaultService(ObjectSubclass<imp::VaultService>);
}

impl VaultService {
    pub fn load() -> Self {
        let service: Self = glib::Object::new();
        let file = VaultFile::open_default()
            .map_err(|e| tracing::warn!("kasa konumu belirlenemedi: {e}"))
            .ok();
        let _ = service.imp().file.set(file);
        service
    }

    fn file(&self) -> Option<&VaultFile> {
        self.imp().file.get().and_then(Option::as_ref)
    }

    pub fn is_available(&self) -> bool {
        self.file().is_some()
    }

    /// Kasa oluşturulmuş mu?
    pub fn exists(&self) -> bool {
        self.file().is_some_and(VaultFile::exists)
    }

    pub fn is_unlocked(&self) -> bool {
        self.imp().unlocked.borrow().is_some()
    }

    /// Kilit açıksa içeriğin kopyası.
    pub fn data(&self) -> Option<VaultData> {
        self.imp()
            .unlocked
            .borrow()
            .as_ref()
            .map(|v| v.data.clone())
    }

    /// Kilit açık ve ana parola GNOME Anahtarlığı'nda hatırlanıyor.
    pub fn is_remembered(&self) -> bool {
        self.is_unlocked() && self.imp().remembered.get()
    }

    fn emit_changed(&self) {
        self.emit_by_name::<()>("changed", &[]);
    }

    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("changed", false, glib::closure_local!(move |s: &Self| f(s)))
    }

    /// Yeni kasa oluşturur ya da var olanın kilidini açar.
    pub async fn unlock(&self, password: Secret) -> Result<(), String> {
        let file = self.file().cloned().ok_or("Kasa konumu yok")?;
        let create = !file.exists();
        let result = gtk::gio::spawn_blocking(move || {
            if create {
                file.create(&password)
            } else {
                file.unlock(&password)
            }
        })
        .await
        .map_err(|_| "Kasa açılamadı".to_string())?;
        let vault = result.map_err(|e| message(&e))?;
        self.imp().unlocked.replace(Some(vault));
        self.note_activity();
        self.emit_changed();
        Ok(())
    }

    /// Kasa dosyasını olduğu gibi (şifreli) `dest`e kopyalar (ADR 0018).
    pub async fn backup(&self, dest: std::path::PathBuf) -> Result<(), String> {
        let file = self.file().cloned().ok_or("Kasa konumu yok")?;
        gtk::gio::spawn_blocking(move || file.backup_to(&dest))
            .await
            .map_err(|_| "Yedeklenemedi".to_string())?
            .map_err(|e| message(&e))
    }

    /// Yedekten geri yükler; mevcut kasa `vault.bin.onceki` olur. Başarıda
    /// kasa yedeğin içeriğiyle açık kalır. Ana parola anahtarlıkta
    /// hatırlanıyorsa yedeğin parolasıyla değiştirilir.
    pub async fn restore(&self, src: std::path::PathBuf, password: Secret) -> Result<(), String> {
        let file = self.file().cloned().ok_or("Kasa konumu yok")?;
        let remembered = password.clone();
        let vault = gtk::gio::spawn_blocking(move || file.restore_from(&src, &password))
            .await
            .map_err(|_| "Geri yüklenemedi".to_string())?
            .map_err(|e| message(&e))?;
        self.imp().unlocked.replace(Some(vault));
        self.note_activity();
        self.emit_changed();
        if let Some(path) = self.path()
            && super::keyring::load(&path).await.is_some()
        {
            super::keyring::save(&path, &remembered).await?;
        }
        Ok(())
    }

    // --- Otomatik kilit (ADR 0017) ---

    /// Sayacın denetim aralığı: kilit, süre dolduktan en geç bu kadar sonra.
    const AUTO_LOCK_TICK: Duration = Duration::from_secs(15);

    /// Otomatik kilit süresini ayarlar (`None`: kapalı).
    pub fn set_auto_lock(&self, after: Option<Duration>) {
        let imp = self.imp();
        imp.auto_lock.set(after);
        let running = imp.auto_lock_timer.borrow().is_some();
        match (after.is_some(), running) {
            (true, false) => {
                // Süre seçildiği an "işlem" sayılır; eski bir zamandan hemen kilitlenmesin.
                self.note_activity();
                let id = glib::timeout_add_local(
                    Self::AUTO_LOCK_TICK,
                    glib::clone!(
                        #[weak(rename_to = service)]
                        self,
                        #[upgrade_or]
                        glib::ControlFlow::Break,
                        move || {
                            service.check_idle();
                            glib::ControlFlow::Continue
                        }
                    ),
                );
                imp.auto_lock_timer.replace(Some(id));
            }
            (false, true) => {
                if let Some(id) = imp.auto_lock_timer.take() {
                    id.remove();
                }
            }
            _ => {}
        }
    }

    /// Kullanıcı uygulamada bir şey yaptı (tuş, tıklama, kaydırma).
    pub fn note_activity(&self) {
        self.imp().last_activity.set(glib::monotonic_time());
    }

    fn check_idle(&self) {
        let imp = self.imp();
        let Some(after) = imp.auto_lock.get() else {
            return;
        };
        if !self.is_unlocked() || imp.unlocking.get() {
            return;
        }
        let idle_us = glib::monotonic_time().saturating_sub(imp.last_activity.get());
        let limit_us = i64::try_from(after.as_micros()).unwrap_or(i64::MAX);
        if idle_us >= limit_us {
            tracing::info!("kasa işlem yapılmadığı için kilitlendi");
            self.lock();
            self.emit_by_name::<()>("auto-locked", &[]);
        }
    }

    pub fn connect_auto_locked<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "auto-locked",
            false,
            glib::closure_local!(move |s: &Self| f(s)),
        )
    }

    /// İçeriği bellekten siler.
    pub fn lock(&self) {
        if self.imp().unlocked.take().is_some() {
            self.emit_changed();
        }
    }

    /// İçeriği değiştirir ve hemen kaydeder. Kilitliyse hata.
    pub fn update(&self, f: impl FnOnce(&mut VaultData)) -> Result<(), String> {
        {
            let mut guard = self.imp().unlocked.borrow_mut();
            let vault = guard.as_mut().ok_or("Kasa kilitli")?;
            let before = vault.data.clone();
            f(&mut vault.data);
            if vault.data == before {
                return Ok(());
            }
            if let Err(e) = vault.save() {
                vault.data = before;
                tracing::warn!("kasa kaydedilemedi: {e}");
                return Err(message(&e));
            }
        }
        self.emit_changed();
        Ok(())
    }

    /// Ana parolayı değiştirir.
    /// Şu anki parola doğru değilse değiştirmez.
    pub async fn change_password(
        &self,
        current: Secret,
        new_password: Secret,
    ) -> Result<(), String> {
        let mut vault = self.imp().unlocked.take().ok_or("Kasa kilitli")?;
        let remembered = new_password.clone();
        let (vault, result) = gtk::gio::spawn_blocking(move || {
            let r = vault.change_password(&current, &new_password);
            (vault, r)
        })
        .await
        .map_err(|_| "Parola değiştirilemedi".to_string())?;
        self.imp().unlocked.replace(Some(vault));
        result.map_err(|e| message(&e))?;
        let hooks = self.imp().password_hooks.borrow().0.clone();
        for hook in hooks {
            hook(&remembered);
        }
        // Hatırlanıyorsa anahtarlıktaki parola da yenilenir.
        if let Some(path) = self.path()
            && super::keyring::load(&path).await.is_some()
        {
            super::keyring::save(&path, &remembered).await?;
        }
        Ok(())
    }

    /// Ana parola değişince `f` yeni parolayla çağrılır.
    pub fn connect_password_changed(&self, f: impl Fn(&Secret) + 'static) {
        self.imp().password_hooks.borrow_mut().0.push(Rc::new(f));
    }

    /// Parola kasayı açıyor mu? (Kasanın açık kopyasına dokunmaz.)
    pub async fn verify_password(&self, password: Secret) -> bool {
        let Some(file) = self.file().cloned() else {
            return false;
        };
        gtk::gio::spawn_blocking(move || file.unlock(&password).is_ok())
            .await
            .unwrap_or(false)
    }

    fn path(&self) -> Option<std::path::PathBuf> {
        self.file().map(|f| f.path().to_path_buf())
    }

    /// Hatırlanan ana parolayla kilidi açar. Parola artık tutmuyorsa (ör. başka
    /// yerde değiştirildi) kaydı siler. Açıldıysa `true`.
    pub async fn unlock_remembered(&self) -> bool {
        self.imp().unlocking.set(true);
        let opened = self.try_unlock_remembered().await;
        self.imp().unlocking.set(false);
        opened
    }

    /// Hatırlanan parolayla kilit açma sürüyorsa bitmesini bekler (en çok
    /// birkaç saniye). Açılışta hemen bağlanan oturum kasasız başlamasın.
    pub async fn settled(&self) {
        const STEP: Duration = Duration::from_millis(50);
        const MAX_STEPS: u32 = 300;
        for _ in 0..MAX_STEPS {
            if !self.imp().unlocking.get() {
                return;
            }
            glib::timeout_future(STEP).await;
        }
    }

    async fn try_unlock_remembered(&self) -> bool {
        let Some(path) = self.path() else {
            return false;
        };
        let Some(password) = super::keyring::load(&path).await else {
            return false;
        };
        self.imp().remembered.set(true);
        match self.unlock(password).await {
            Ok(()) => true,
            Err(e) => {
                self.imp().remembered.set(false);
                tracing::info!("hatırlanan ana parola kasayı açmadı: {e}");
                let _ = super::keyring::forget(&path).await;
                false
            }
        }
    }

    /// Ana parolayı GNOME Anahtarlığı'nda hatırlar.
    pub async fn remember(&self, password: &Secret) -> Result<(), String> {
        let path = self.path().ok_or("Kasa konumu yok")?;
        super::keyring::save(&path, password).await?;
        self.imp().remembered.set(true);
        self.emit_changed();
        Ok(())
    }

    /// Hatırlanan ana parolayı anahtarlıktan siler.
    pub async fn forget_remembered(&self) -> Result<(), String> {
        let path = self.path().ok_or("Kasa konumu yok")?;
        super::keyring::forget(&path).await?;
        self.imp().remembered.set(false);
        self.emit_changed();
        Ok(())
    }
}

fn message(e: &VaultError) -> String {
    let mut s = e.to_string();
    if let Some(first) = s.get(..1) {
        s = first.to_uppercase() + &s[1..];
    }
    s
}
