//! Kalıcı belge servislerinin (`SettingsService`, `LibraryService`) ortak
//! sinyalleri ve yöntemleri.

use gtk::glib::subclass::Signal;
use gtk::prelude::*;

/// Belge değişti (`update` sonrası).
pub const CHANGED: &str = "changed";
/// Kayıt başarısız; parametre: hata metni.
pub const SAVE_FAILED: &str = "save-failed";

/// Her sınıf kendi `OnceLock`unda tutar: bir sinyal tanımı yalnızca bir
/// sınıfa kaydedilebilir.
pub fn document_signals() -> Vec<Signal> {
    vec![
        Signal::builder(CHANGED).build(),
        Signal::builder(SAVE_FAILED)
            .param_types([String::static_type()])
            .build(),
    ]
}

/// Bir belge servisinin ortak yöntemlerini üretir. Servisin `imp` yapısında
/// `doc: OnceCell<Persisted<$doc>>` alanı olmalıdır.
macro_rules! document_service_methods {
    ($service:ident, $doc:ty, $what:literal) => {
        impl $service {
            /// Standart konumdan yükler; dönen metin kullanıcıya gösterilecek uyarıdır.
            pub fn load() -> (Self, Option<String>) {
                let (doc, warning) = $crate::model::persisted::Persisted::load_default($what);
                let service: Self = glib::Object::new();
                let _ = service.imp().doc.set(doc);
                (service, warning)
            }

            /// Diske hiç yazmayan, bellekteki belge (performans testi: `perf.rs`).
            #[allow(dead_code)]
            pub fn in_memory(doc: $doc) -> Self {
                let service: Self = glib::Object::new();
                let _ = service
                    .imp()
                    .doc
                    .set($crate::model::persisted::Persisted::new(doc, None));
                service
            }

            fn doc(&self) -> &$crate::model::persisted::Persisted<$doc> {
                self.imp().doc.get().expect("load() belgeyi kurar")
            }

            pub fn get(&self) -> $doc {
                self.doc().get()
            }

            /// Değişiklikler dosyaya kaydediliyor mu?
            #[allow(dead_code)]
            pub fn is_persistent(&self) -> bool {
                self.doc().is_persistent()
            }

            /// Belgeyi değiştirir; gerçekten değiştiyse `changed` yayılır ve
            /// kayıt planlanır.
            pub fn update(&self, f: impl FnOnce(&mut $doc)) {
                if !self.doc().update(f) {
                    return;
                }
                self.emit_by_name::<()>($crate::model::signals::CHANGED, &[]);
                self.doc().schedule_save(glib::clone!(
                    #[weak(rename_to = service)]
                    self,
                    move || {
                        service.doc().take_due();
                        service.save_now();
                    }
                ));
            }

            /// Bekleyen kaydı hemen yapar (uygulama kapanırken).
            pub fn flush(&self) {
                if self.doc().cancel_pending() {
                    self.save_now();
                }
            }

            fn save_now(&self) {
                if let Err(e) = self.doc().save_now() {
                    tracing::warn!("{}: kaydedilemedi: {e}", $what);
                    self.emit_by_name::<()>($crate::model::signals::SAVE_FAILED, &[&e.to_string()]);
                }
            }

            pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
                self.connect_closure(
                    $crate::model::signals::CHANGED,
                    false,
                    glib::closure_local!(move |s: &Self| f(s)),
                )
            }

            pub fn connect_save_failed<F: Fn(&Self, &str) + 'static>(
                &self,
                f: F,
            ) -> glib::SignalHandlerId {
                self.connect_closure(
                    $crate::model::signals::SAVE_FAILED,
                    false,
                    glib::closure_local!(move |s: &Self, msg: String| f(s, &msg)),
                )
            }
        }
    };
}

pub(crate) use document_service_methods;
