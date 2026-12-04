//! Hostlara uygulamanın eklediği bilgilerin (favori, grup) tek sahibi
//! (`hosts.toml`). Izgara ve kart menüleri `changed` sinyalini dinler.
//! Kalıcılık kuralları: [`Persisted`](super::persisted::Persisted).

use std::cell::OnceCell;
use std::sync::OnceLock;

use domain::HostLibrary;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::persisted::Persisted;
use super::signals::{self, document_service_methods};

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct LibraryService {
        pub doc: OnceCell<Persisted<HostLibrary>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LibraryService {
        const NAME: &'static str = "SshAlperenLibraryService";
        type Type = super::LibraryService;
    }

    impl ObjectImpl for LibraryService {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(signals::document_signals)
        }
    }
}

glib::wrapper! {
    pub struct LibraryService(ObjectSubclass<imp::LibraryService>);
}

document_service_methods!(LibraryService, HostLibrary, "Host bilgileri dosyası");
