//! Anahtarlıktaki kutucuk. Düzen `resources/ui/key-card.ui` içindedir.
//! Yalnızca gösterir; menü öğeleri `keychain.*` eylemlerini anahtar
//! kimliğiyle tetikler (bkz. `keychain_page.rs`). Özel anahtar buraya gelmez.

use std::cell::{OnceCell, RefCell};

use adw::subclass::prelude::*;
use domain::{KeyId, VaultKey};
use gtk::prelude::*;
use gtk::{gio, glib};

use super::host_card::{action_item, attach_context_menu};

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
        pub context_menu: OnceCell<gtk::PopoverMenu>,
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
            let _ = self.context_menu.set(attach_context_menu(&*self.obj()));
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
        imp.fingerprint_label.set_label(&key.fingerprint);
        imp.fingerprint_label
            .set_tooltip_text(Some(&key.fingerprint));
        imp.copy_button.set_action_target_value(Some(&target));

        while let Some(child) = imp.chips_box.first_child() {
            imp.chips_box.remove(&child);
        }
        let algorithm = key
            .algorithm
            .strip_prefix("ssh-")
            .unwrap_or(&key.algorithm)
            .to_uppercase();
        let mut chips = vec![algorithm];
        if key.passphrase.is_some() {
            chips.push("parolalı".into());
        }
        chips.push(match usage {
            0 => "kullanılmıyor".to_string(),
            n => format!("{n} host"),
        });
        for (i, text) in chips.iter().enumerate() {
            let chip = gtk::Label::builder()
                .label(text)
                .css_classes(if i == 0 {
                    vec!["tag-chip", "group-chip"]
                } else {
                    vec!["tag-chip"]
                })
                .build();
            imp.chips_box.append(&chip);
        }

        let menu = gio::Menu::new();
        let main = gio::Menu::new();
        main.append_item(&action_item(
            "Genel anahtarı kopyala",
            actions::COPY_PUBLIC,
            &target,
        ));
        main.append_item(&action_item("Düzenle (ad, parola)", actions::EDIT, &target));
        menu.append_section(None, &main);
        let danger = gio::Menu::new();
        danger.append_item(&action_item("Sil…", actions::DELETE, &target));
        menu.append_section(None, &danger);
        imp.menu_button.set_menu_model(Some(&menu));
        if let Some(context) = imp.context_menu.get() {
            context.set_menu_model(Some(&menu));
        }
    }
}
