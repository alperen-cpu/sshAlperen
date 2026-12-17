//! Kapanışta açık olan oturumların (`sessions.toml`, ADR 0016) tek sahibi.
//! Kalıcılık kuralları: [`Persisted`](super::persisted::Persisted).

use std::cell::OnceCell;
use std::sync::OnceLock;

use domain::OpenSessions;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::persisted::Persisted;
use super::signals::{self, document_service_methods};

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct SessionsService {
        pub doc: OnceCell<Persisted<OpenSessions>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SessionsService {
        const NAME: &'static str = "SshAlperenSessionsService";
        type Type = super::SessionsService;
    }

    impl ObjectImpl for SessionsService {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(signals::document_signals)
        }
    }
}

glib::wrapper! {
    pub struct SessionsService(ObjectSubclass<imp::SessionsService>);
}

document_service_methods!(SessionsService, OpenSessions, "Oturum listesi dosyası");
