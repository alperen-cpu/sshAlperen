//! Host ızgarasındaki kart. Düzen `resources/ui/host-card.ui` içindedir.
//!
//! Kart yalnızca gösterir; düğme ve menü öğeleri `home.*` eylemlerini
//! (bkz. `home.rs`) host adını hedef vererek tetikler.

use std::cell::OnceCell;

use adw::subclass::prelude::*;
use domain::{GroupName, HostEntry, HostMeta};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

/// Kartın eylemleri; `HomePage` bu adlarla kurar.
pub mod actions {
    /// Hedef: host adı (`s`).
    pub const TOGGLE_FAVORITE: &str = "home.toggle-favorite";
    /// Hedef: (host adı, grup adı) (`(ss)`); boş grup adı "gruptan çıkar".
    pub const SET_GROUP: &str = "home.set-group";
    /// Hedef: host adı (`s`).
    pub const NEW_GROUP: &str = "home.new-group";
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/host-card.ui")]
    pub struct HostCard {
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub favorite_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        /// Sağ tık menüsü; ⋮ düğmesiyle aynı menü modelini gösterir.
        pub context_menu: OnceCell<gtk::PopoverMenu>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HostCard {
        const NAME: &'static str = "SshAlperenHostCard";
        type Type = super::HostCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HostCard {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            let context_menu = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
            context_menu.set_parent(&*obj);
            context_menu.set_has_arrow(false);
            context_menu.set_halign(gtk::Align::Start);
            let _ = self.context_menu.set(context_menu);

            let click = gtk::GestureClick::builder()
                .button(gdk::BUTTON_SECONDARY)
                .build();
            click.connect_pressed(glib::clone!(
                #[weak]
                obj,
                move |gesture, _, x, y| {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    obj.show_context_menu(x, y);
                }
            ));
            obj.add_controller(click);
        }

        fn dispose(&self) {
            if let Some(menu) = self.context_menu.get() {
                menu.unparent();
            }
        }
    }

    impl WidgetImpl for HostCard {}
    impl BinImpl for HostCard {}
}

glib::wrapper! {
    pub struct HostCard(ObjectSubclass<imp::HostCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for HostCard {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl HostCard {
    /// Kartı bir host'a bağlar. `groups`: menüde listelenecek mevcut gruplar.
    pub fn bind(&self, entry: &HostEntry, meta: &HostMeta, groups: &[GroupName]) {
        let imp = self.imp();
        let alias = entry.alias.as_str();
        let subtitle = entry.subtitle();

        // Etiketler düz metin gösterir (markup kapalı); config'teki değerler yorumlanmaz.
        imp.title_label.set_label(alias);
        imp.subtitle_label.set_label(&subtitle);
        self.set_tooltip_text(Some(&format!("{alias}\n{subtitle}")));

        let (icon, tooltip) = if meta.favorite {
            ("starred-symbolic", "Favorilerden çıkar")
        } else {
            ("non-starred-symbolic", "Favorilere ekle")
        };
        imp.favorite_button.set_icon_name(icon);
        imp.favorite_button.set_tooltip_text(Some(tooltip));
        imp.favorite_button
            .set_action_target_value(Some(&alias.to_variant()));
        if meta.favorite {
            imp.favorite_button.add_css_class("is-favorite");
        } else {
            imp.favorite_button.remove_css_class("is-favorite");
        }

        let menu = card_menu(alias, meta, groups);
        imp.menu_button.set_menu_model(Some(&menu));
        if let Some(context_menu) = imp.context_menu.get() {
            context_menu.set_menu_model(Some(&menu));
        }
    }

    fn show_context_menu(&self, x: f64, y: f64) {
        let Some(menu) = self.imp().context_menu.get() else {
            return;
        };
        // Koordinatlar karta göredir; tam sayıya yuvarlamak yeterli.
        menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        menu.popup();
    }
}

/// Kart menüsü: favori, gruba taşı (mevcut gruplar), yeni grup, gruptan çıkar.
fn card_menu(alias: &str, meta: &HostMeta, groups: &[GroupName]) -> gio::Menu {
    let menu = gio::Menu::new();
    let favorite_label = if meta.favorite {
        "Favorilerden çıkar"
    } else {
        "Favorilere ekle"
    };
    menu.append_item(&action_item(
        favorite_label,
        actions::TOGGLE_FAVORITE,
        &alias.to_variant(),
    ));

    let current = meta.group();
    let move_to = gio::Menu::new();
    let existing = gio::Menu::new();
    for group in groups.iter().filter(|g| Some(*g) != current.as_ref()) {
        existing.append_item(&action_item(
            &escape_mnemonic(group.as_str()),
            actions::SET_GROUP,
            &(alias, group.as_str()).to_variant(),
        ));
    }
    move_to.append_section(None, &existing);
    let manage = gio::Menu::new();
    manage.append_item(&action_item(
        "Yeni grup…",
        actions::NEW_GROUP,
        &alias.to_variant(),
    ));
    move_to.append_section(None, &manage);
    menu.append_submenu(Some("Gruba taşı"), &move_to);

    if current.is_some() {
        menu.append_item(&action_item(
            "Gruptan çıkar",
            actions::SET_GROUP,
            &(alias, "").to_variant(),
        ));
    }
    menu
}

fn action_item(label: &str, action: &str, target: &glib::Variant) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), Some(target));
    item
}

/// Menü etiketlerinde `_` kısayol harfi işaretidir; grup adındaki `_`
/// görünür kalsın diye ikiye katlanır.
fn escape_mnemonic(s: &str) -> String {
    s.replace('_', "__")
}
