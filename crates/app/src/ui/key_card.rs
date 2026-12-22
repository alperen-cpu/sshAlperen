//! Anahtarlıktaki kutucuk. Düzen `resources/ui/key-card.ui` içindedir.
//! Yalnızca gösterir: karta tıklamak düzenleme panelini açar, ⧉ genel
//! anahtarı kopyalar (bkz. `keychain_page.rs`). Silme panelde. Özel anahtar
//! buraya gelmez.

use std::cell::RefCell;

use adw::subclass::prelude::*;
use domain::{KeyId, VaultKey};
use gtk::glib;
use gtk::prelude::*;

pub mod actions {
    pub const COPY_PUBLIC: &str = "keychain.copy-public";
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/key-card.ui")]
    pub struct KeyCard {
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub fingerprint_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub chips_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub copy_button: TemplateChild<gtk::Button>,
        pub key_id: RefCell<Option<KeyId>>,
        /// Aramada bakılan metinler: ad, parmak izi, tür.
        pub search: RefCell<Vec<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for KeyCard {
        const NAME: &'static str = "SshAlperenKeyCard";
        type Type = super::KeyCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for KeyCard {}
    impl WidgetImpl for KeyCard {}
    impl BinImpl for KeyCard {}
}

glib::wrapper! {
    pub struct KeyCard(ObjectSubclass<imp::KeyCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for KeyCard {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl KeyCard {
    pub fn key_id(&self) -> Option<KeyId> {
        self.imp().key_id.borrow().clone()
    }

    /// Arama kutusunun bakacağı metinler.
    pub fn search_texts(&self) -> std::cell::Ref<'_, Vec<String>> {
        self.imp().search.borrow()
    }

    /// `usage`: bu anahtarı kullanan host sayısı.
    pub fn bind(&self, key: &VaultKey, usage: usize) {
        let imp = self.imp();
        let target = key.id.as_str().to_variant();
        self.imp().key_id.replace(Some(key.id.clone()));
        imp.title_label.set_label(key.label().as_str());
        // Tuvaldeki gibi: "ED25519 · SHA256:…" ve gri çipler ("Ed25519", "parolalı", "3 host").
        let algorithm = algorithm_name(&key.algorithm);
        let subtitle = format!("{} · {}", algorithm.to_uppercase(), key.fingerprint);
        imp.fingerprint_label.set_label(&subtitle);
        imp.fingerprint_label.set_tooltip_text(Some(&subtitle));
        imp.copy_button.set_action_target_value(Some(&target));
        imp.search.replace(vec![
            key.label().to_string(),
            key.fingerprint.clone(),
            algorithm.clone(),
        ]);

        while let Some(child) = imp.chips_box.first_child() {
            imp.chips_box.remove(&child);
        }
        let mut chips = vec![algorithm];
        if key.passphrase.is_some() {
            chips.push("parolalı".into());
        }
        chips.push(match usage {
            0 => "kullanılmıyor".to_string(),
            n => format!("{n} host"),
        });
        for text in &chips {
            let chip = gtk::Label::builder()
                .label(text)
                .css_classes(["tag-chip", "key-chip"])
                .build();
            imp.chips_box.append(&chip);
        }
    }
}

/// Algoritmanın okunur adı: `ssh-ed25519` → "Ed25519", `ssh-rsa` → "RSA".
pub fn algorithm_name(algorithm: &str) -> String {
    match algorithm {
        "ssh-ed25519" => "Ed25519".into(),
        "sk-ssh-ed25519@openssh.com" => "Ed25519-SK".into(),
        "ssh-rsa" => "RSA".into(),
        "ssh-dss" => "DSA".into(),
        a if a.starts_with("ecdsa-") => "ECDSA".into(),
        a if a.starts_with("sk-ecdsa-") => "ECDSA-SK".into(),
        a => a.strip_prefix("ssh-").unwrap_or(a).to_uppercase(),
    }
}
