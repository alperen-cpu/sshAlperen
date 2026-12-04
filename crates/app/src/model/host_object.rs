//! `HostEntry`'yi GTK liste modellerinde (`gio::ListStore`) taşıyan GObject.

use std::cell::OnceCell;

use domain::HostEntry;
use gtk::glib;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct HostObject {
        pub entry: OnceCell<HostEntry>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HostObject {
        const NAME: &'static str = "SshAlperenHostObject";
        type Type = super::HostObject;
    }

    impl ObjectImpl for HostObject {}
}

glib::wrapper! {
    pub struct HostObject(ObjectSubclass<imp::HostObject>);
}

impl HostObject {
    pub fn new(entry: HostEntry) -> Self {
        let obj: Self = glib::Object::new();
        let _ = obj.imp().entry.set(entry);
        obj
    }

    pub fn entry(&self) -> &HostEntry {
        self.imp()
            .entry
            .get()
            .expect("HostObject yalnızca new() ile oluşturulur")
    }
}
