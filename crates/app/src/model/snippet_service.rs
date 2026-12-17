//! Komut parçacıklarının (`snippets.toml`, ADR 0015) tek sahibi. Parçacık menüsü ve
//! yönetim penceresi `changed` sinyalini dinler.
//! Kalıcılık kuralları: [`Persisted`](super::persisted::Persisted).

use std::cell::OnceCell;
use std::sync::OnceLock;

use domain::SnippetLibrary;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::persisted::Persisted;
use super::signals::{self, document_service_methods};

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct SnippetService {
        pub doc: OnceCell<Persisted<SnippetLibrary>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SnippetService {
        const NAME: &'static str = "SshAlperenSnippetService";
        type Type = super::SnippetService;
    }

    impl ObjectImpl for SnippetService {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(signals::document_signals)
        }
    }
}

glib::wrapper! {
    pub struct SnippetService(ObjectSubclass<imp::SnippetService>);
}

document_service_methods!(SnippetService, SnippetLibrary, "Parçacıklar dosyası");
