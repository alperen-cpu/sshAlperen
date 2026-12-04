//! "Tüm hostlar" ekranındaki grup kutucuğu. Düzen `resources/ui/group-card.ui`.
//! Kutucuk yalnızca gösterir; tıklama (gruba girme) `HomePage`te, menü
//! öğeleri `home.rename-group` / `home.delete-group` eylemlerindedir.

use std::cell::OnceCell;

use adw::subclass::prelude::*;
use domain::GroupSummary;
use gtk::prelude::*;
use gtk::{gio, glib};

use super::host_card::{action_item, actions, attach_context_menu};

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/group-card.ui")]
    pub struct GroupCard {
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        /// Sağ tık menüsü; ⋮ düğmesiyle aynı menüyü gösterir.
        pub context_menu: OnceCell<gtk::PopoverMenu>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GroupCard {
        const NAME: &'static str = "SshAlperenGroupCard";
        type Type = super::GroupCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for GroupCard {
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

    impl WidgetImpl for GroupCard {}
    impl BinImpl for GroupCard {}
}

glib::wrapper! {
    pub struct GroupCard(ObjectSubclass<imp::GroupCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for GroupCard {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl GroupCard {
    pub fn bind(&self, group: &GroupSummary) {
        let imp = self.imp();
        imp.title_label.set_label(group.name.as_str());
        imp.count_label.set_label(&match group.hosts {
            0 => "Boş".to_string(),
            n => format!("{n} host"),
        });
        self.set_tooltip_text(Some(group.name.as_str()));
        let menu = group_menu(group.name.as_str());
        imp.menu_button.set_menu_model(Some(&menu));
        if let Some(context_menu) = imp.context_menu.get() {
            context_menu.set_menu_model(Some(&menu));
        }
    }
}

/// Grup menüsü: yeniden adlandır, sil. Grup görünümünün başlığında da kullanılır.
pub fn group_menu(name: &str) -> gio::Menu {
    let target = name.to_variant();
    let menu = gio::Menu::new();
    menu.append_item(&action_item(
        "Yeniden adlandır…",
        actions::RENAME_GROUP,
        &target,
    ));
    menu.append_item(&action_item("Sil…", actions::DELETE_GROUP, &target));
    menu
}
