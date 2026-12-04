//! Çalışan uygulamadaki ayarların tek sahibi.
//!
//! - Ayarları okuyan herkes `get()` kullanır, değiştiren herkes `update()`.
//! - Her değişiklik `changed` sinyaliyle duyurulur; pencere, terminaller ve tema
//!   bunu dinleyip kendini günceller.
//! - Diske yazma kısa bir gecikmeyle toplanır (kaydırıcı sürüklenirken her adımda
//!   yazılmaz) ve uygulama kapanırken `flush()` ile tamamlanır.
//! - Ayar dosyası açılışta okunamadıysa servis "kalıcı değil" kipindedir:
//!   değişiklikler oturum boyunca geçerlidir ama dosyaya yazılmaz.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;
use std::time::Duration;

use domain::Settings;
use gtk::glib;
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use store::SettingsStore;

/// Son değişiklikten sonra diske yazmadan önce beklenen süre.
const SAVE_DELAY: Duration = Duration::from_millis(400);

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct SettingsService {
        pub current: RefCell<Settings>,
        /// `None`: ayarlar diske yazılmaz.
        pub store: OnceCell<Option<SettingsStore>>,
        pub pending_save: RefCell<Option<glib::SourceId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SettingsService {
        const NAME: &'static str = "SshAlperenSettingsService";
        type Type = super::SettingsService;
    }

    impl ObjectImpl for SettingsService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("changed").build(),
                    Signal::builder("save-failed")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }
    }
}

glib::wrapper! {
    pub struct SettingsService(ObjectSubclass<imp::SettingsService>);
}

impl SettingsService {
    pub fn new(initial: Settings, store: Option<SettingsStore>) -> Self {
        let service: Self = glib::Object::new();
        service.imp().current.replace(initial.sanitized());
        let _ = service.imp().store.set(store);
        service
    }

    pub fn get(&self) -> Settings {
        self.imp().current.borrow().clone()
    }

    /// Değişiklikler dosyaya kaydediliyor mu?
    pub fn is_persistent(&self) -> bool {
        matches!(self.imp().store.get(), Some(Some(_)))
    }

    /// Ayarları değiştirir. Sonuç her zaman `sanitized()` edilir; değer
    /// gerçekten değiştiyse `changed` yayılır ve kayıt planlanır.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) {
        let mut next = self.get();
        f(&mut next);
        let next = next.sanitized();
        if next == *self.imp().current.borrow() {
            return;
        }
        self.imp().current.replace(next);
        self.emit_by_name::<()>("changed", &[]);
        self.schedule_save();
    }

    /// Bekleyen kaydı hemen yapar (uygulama kapanırken çağrılır).
    pub fn flush(&self) {
        if let Some(source) = self.imp().pending_save.take() {
            source.remove();
            self.save_now();
        }
    }

    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("changed", false, glib::closure_local!(move |s: &Self| f(s)))
    }

    pub fn connect_save_failed<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "save-failed",
            false,
            glib::closure_local!(move |s: &Self, msg: String| f(s, &msg)),
        )
    }

    fn schedule_save(&self) {
        if !self.is_persistent() {
            return;
        }
        if let Some(source) = self.imp().pending_save.take() {
            source.remove();
        }
        let source = glib::timeout_add_local_once(
            SAVE_DELAY,
            glib::clone!(
                #[weak(rename_to = service)]
                self,
                move || {
                    // Kaynak şu an çalışıyor; kimliği bırak ki tekrar kaldırılmasın.
                    service.imp().pending_save.take();
                    service.save_now();
                }
            ),
        );
        self.imp().pending_save.replace(Some(source));
    }

    fn save_now(&self) {
        let Some(Some(store)) = self.imp().store.get() else {
            return;
        };
        if let Err(e) = store.save(&self.get()) {
            tracing::warn!("ayarlar kaydedilemedi: {e}");
            self.emit_by_name::<()>("save-failed", &[&e.to_string()]);
        } else {
            tracing::debug!(path = %store.path().display(), "ayarlar kaydedildi");
        }
    }
}
