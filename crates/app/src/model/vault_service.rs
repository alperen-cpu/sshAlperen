//! Kasanın çalışan uygulamadaki sahibi (ADR 0007). Kilitliyken içerik
//! bellekte yoktur; kilit açıkken `UnlockedVault` burada durur ve kilitlenince
//! (ya da uygulama kapanınca) bellekten silinir.
//!
//! Argon2 yavaş olduğu için kilit açma, oluşturma ve parola değiştirme ayrı
//! bir iş parçacığında yapılır. Değişiklikler hemen kaydedilir (şifreleme
//! hızlıdır; anahtar zaten türetilmiştir).

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use domain::{Secret, VaultData};
use gtk::glib;
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use store::vault::{UnlockedVault, VaultError, VaultFile};

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct VaultService {
        /// `None`: kasa konumu belirlenemedi (HOME yok); kasa kullanılamaz.
        pub file: OnceCell<Option<VaultFile>>,
        pub unlocked: RefCell<Option<UnlockedVault>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for VaultService {
        const NAME: &'static str = "SshAlperenVaultService";
        type Type = super::VaultService;
    }

    impl ObjectImpl for VaultService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            // Kilit durumu ya da içerik değişti.
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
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
        self.emit_changed();
        Ok(())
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
    pub async fn change_password(&self, new_password: Secret) -> Result<(), String> {
        let mut vault = self.imp().unlocked.take().ok_or("Kasa kilitli")?;
        let (vault, result) = gtk::gio::spawn_blocking(move || {
            let r = vault.change_password(&new_password);
            (vault, r)
        })
        .await
        .map_err(|_| "Parola değiştirilemedi".to_string())?;
        self.imp().unlocked.replace(Some(vault));
        result.map_err(|e| message(&e))
    }
}

fn message(e: &VaultError) -> String {
    let mut s = e.to_string();
    if let Some(first) = s.get(..1) {
        s = first.to_uppercase() + &s[1..];
    }
    s
}
