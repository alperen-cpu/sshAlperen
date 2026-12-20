//! "Tüm hostlar" ekranındaki grup kutucuğu. Düzen `resources/ui/group-card.ui`.
//! Kutucuk yalnızca gösterir; tıklama `activated` sinyalini verir (gruba
//! girme `HomePage`te), menü öğeleri `home.rename-group` /
//! `home.delete-group` eylemlerindedir. Kart `HostGrid` içinde yeniden
//! kullanılır; `bind` her şeyi baştan kurar.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use adw::subclass::prelude::*;
use domain::{GroupName, GroupSummary};
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::{gio, glib};

use super::host_card::{
    ContextMenu, action_item, actions, attach_context_menu, mirror_menu_button, on_activate,
};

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
        pub context_menu: OnceCell<ContextMenu>,
        /// Bağlı grup (bırakılan hostun taşınacağı yer).
        pub name: RefCell<Option<GroupName>>,
        /// Sayı metni (sürükleme bitince geri konur).
        pub count_text: RefCell<String>,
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
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("activated").build()])
        }

        fn constructed(&self) {
            self.parent_constructed();
            let weak = self.obj().downgrade();
            on_activate(&*self.obj(), move || {
                if let Some(card) = weak.upgrade() {
                    card.emit_by_name::<()>("activated", &[]);
                }
            });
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
        imp.name.replace(Some(group.name.clone()));
        imp.title_label.set_label(group.name.as_str());
        let count = match group.hosts {
            0 => "Boş".to_string(),
            n => format!("{n} host"),
        };
        imp.count_label.set_label(&count);
        imp.count_text.replace(count);
        self.set_tooltip_text(Some(group.name.as_str()));
        let menu = tile_menu(group.name.as_str());
        imp.menu_button.set_menu_model(Some(&menu));
        super::menus::style_button(&imp.menu_button);
    }
}

impl GroupCard {
    /// Üzerinde host sürükleniyor: kesikli yeşil çerçeve, "Bırak: bu gruba taşı".
    pub fn set_drop_hover(&self, on: bool) {
        let imp = self.imp();
        if on {
            self.add_css_class("drop-hover");
            imp.count_label.set_label("Bırak: bu gruba taşı");
        } else {
            self.remove_css_class("drop-hover");
            imp.count_label.set_label(&imp.count_text.borrow());
        }
    }

    /// Seçim kipi: menü düğmesi gizlenir; seçiliyse host kartı gibi vurgulanır.
    pub fn set_selection(&self, mode: bool, selected: bool) {
        self.imp().menu_button.set_visible(!mode);
        if mode && selected {
            self.add_css_class("selected");
        } else {
            self.remove_css_class("selected");
        }
    }

    pub fn name(&self) -> Option<GroupName> {
        self.imp().name.borrow().clone()
    }

    pub fn connect_activated<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "activated",
            false,
            glib::closure_local!(move |card: &Self| f(card)),
        )
    }
}

/// Grup kutucuğunun menüsü (tuvaldeki gibi): yeniden adlandır, sil.
fn tile_menu(name: &str) -> gio::Menu {
    use super::menus::{self, label};
    let target = name.to_variant();
    let menu = gio::Menu::new();
    menu.append_item(&action_item(
        &label("✎", "Yeniden adlandır…"),
        actions::RENAME_GROUP,
        &target,
    ));
    menu.append_item(&action_item(
        &label("✕", "Sil…"),
        actions::DELETE_GROUP,
        &target,
    ));
    menus::tag(&menu, &[menus::DANGER_LAST]);
    menu
}

/// Grup görünümünün başlığındaki menü: yeniden adlandır, bu gruba yeni host, sil.
pub fn group_menu(name: &str) -> gio::Menu {
    use super::menus::{self, label};
    let target = name.to_variant();
    let menu = gio::Menu::new();
    menu.append_item(&action_item(
        &label("✎", "Yeniden adlandır…"),
        actions::RENAME_GROUP,
        &target,
    ));
    menu.append_item(&action_item(
        &label("+", "Bu gruba yeni host"),
        actions::NEW_HOST_IN_GROUP,
        &target,
    ));
    menu.append_item(&action_item(
        &label("✕", "Grubu sil…"),
        actions::DELETE_GROUP,
        &target,
    ));
    menus::tag(&menu, &[menus::DANGER_LAST]);
    menu
}
