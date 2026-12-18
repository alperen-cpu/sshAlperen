//! Anahtarlıktaki kutucuk. Düzen `resources/ui/key-card.ui` içindedir.
//! Yalnızca gösterir; menü öğeleri `keychain.*` eylemlerini anahtar
//! kimliğiyle tetikler (bkz. `keychain_page.rs`). Özel anahtar buraya gelmez.

use std::cell::{OnceCell, RefCell};

use adw::subclass::prelude::*;
use domain::{KeyId, VaultKey};
use gtk::prelude::*;
use gtk::{gio, glib};

use super::host_card::{ContextMenu, action_item, attach_context_menu, mirror_menu_button};

pub mod actions {
    pub const COPY_PUBLIC: &str = "keychain.copy-public";
    pub const EDIT: &str = "keychain.edit";
    pub const DELETE: &str = "keychain.delete";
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
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        pub context_menu: OnceCell<ContextMenu>,
        pub key_id: RefCell<Option<KeyId>>,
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

    impl ObjectImpl for KeyCard {
        fn constructed(&self) {
            self.parent_constructed();
            let _ = self.context_menu.set(attach_context_menu(
                &*self.obj(),
                mirror_menu_button(&self.menu_button),
            ));
        }

        fn dispose(&self) {
            if let Some(menu) = self.context_menu.get() {
                menu.unparent();
            }
        }
    }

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

        use super::menus::{self, label};
        let menu = gio::Menu::new();
        let main = gio::Menu::new();
        main.append_item(&action_item(
            &label("⧉", "Genel anahtarı kopyala"),
            actions::COPY_PUBLIC,
            &target,
        ));
        main.append_item(&action_item(
            &label("✎", "Düzenle…"),
            actions::EDIT,
            &target,
        ));
        menu.append_section(None, &main);
        let danger = gio::Menu::new();
        danger.append_item(&action_item(&label("✕", "Sil…"), actions::DELETE, &target));
        menu.append_section(None, &danger);
        menus::tag(&menu, &[menus::DANGER_LAST]);
        imp.menu_button.set_menu_model(Some(&menu));
        menus::style_button(&imp.menu_button);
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
