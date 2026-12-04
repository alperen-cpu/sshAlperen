//! Host listesinin tek sahibi. `~/.ssh/config`ten okur ve sonucu tüm
//! ekranların bağlandığı bir `gio::ListStore` içinde tutar. Yenileme modeli
//! yerinde günceller; ona bağlı görünümler kendiliğinden yenilenir.

use std::cell::OnceCell;

use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib;
use gtk::subclass::prelude::*;

use super::HostObject;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct HostsService {
        pub model: OnceCell<gio::ListStore>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HostsService {
        const NAME: &'static str = "SshAlperenHostsService";
        type Type = super::HostsService;
    }

    impl ObjectImpl for HostsService {
        fn constructed(&self) {
            self.parent_constructed();
            let _ = self.model.set(gio::ListStore::new::<HostObject>());
        }
    }
}

glib::wrapper! {
    pub struct HostsService(ObjectSubclass<imp::HostsService>);
}

impl Default for HostsService {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl HostsService {
    /// `HostObject` öğelerinden oluşan model.
    pub fn model(&self) -> gio::ListStore {
        self.imp()
            .model
            .get()
            .expect("constructed() modeli kurar")
            .clone()
    }

    /// Config'i yeniden okur. Başarıda kullanıcıya gösterilecek uyarıları
    /// döner (atlanan hostlar vb.). Hata durumunda mevcut liste korunur.
    pub fn reload(&self) -> Result<Vec<String>, String> {
        let dir = store::paths::ssh_dir().map_err(|e| e.to_string())?;
        let result = ssh_config::load(&dir.join("config"), &dir).map_err(|e| e.to_string())?;
        for w in &result.warnings {
            tracing::warn!("ssh config: {w}");
        }
        let objects: Vec<HostObject> = result.hosts.into_iter().map(HostObject::new).collect();
        let model = self.model();
        model.splice(0, model.n_items(), &objects);
        tracing::debug!(count = objects.len(), "hostlar yüklendi");
        Ok(result.warnings)
    }
}
