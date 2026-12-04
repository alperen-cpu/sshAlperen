//! Çalışan uygulamadaki ayarların tek sahibi. Ayar okuyan `get()`, değiştiren
//! `update()` kullanır; pencere, terminaller ve tema `changed` sinyalini dinler.
//! Kalıcılık kuralları: [`Persisted`](super::persisted::Persisted).

use std::cell::OnceCell;
use std::sync::OnceLock;

use domain::Settings;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::persisted::Persisted;
use super::signals::{self, document_service_methods};

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct SettingsService {
        pub doc: OnceCell<Persisted<Settings>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SettingsService {
        const NAME: &'static str = "SshAlperenSettingsService";
        type Type = super::SettingsService;
    }

    impl ObjectImpl for SettingsService {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(signals::document_signals)
        }
    }
}

glib::wrapper! {
    pub struct SettingsService(ObjectSubclass<imp::SettingsService>);
}

document_service_methods!(SettingsService, Settings, "Ayar dosyası");
