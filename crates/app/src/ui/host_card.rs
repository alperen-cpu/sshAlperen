//! Host ızgarasındaki kutucuk ya da liste görünümündeki satır. Düzen
//! `resources/ui/host-card.ui` içindedir.
//!
//! Kutucuk yalnızca gösterir; düğme ve menü öğeleri `home.*` eylemlerini
//! (bkz. `home.rs`) host kimliğini (`HostKey::token`) hedef vererek tetikler.
//! Kutucuk sürüklenebilir: taşınan değer host kimliğidir (metin); bırakılan
//! yer (`HomePage::accept_host_drops`) onu `HostKey::from_token` ile doğrular.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use adw::subclass::prelude::*;
use domain::{GroupName, HostItem, HostKey, OsKind};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

/// Kartın ve kenar çubuğunun eylemleri; `HomePage` bu adlarla kurar.
/// Hedefi `s` olanlar host kimliğini (`HostKey::token`) ya da grup/etiket adını alır.
pub mod actions {
    pub const CONNECT: &str = "home.connect";
    /// Son oturum sekmesinde yan bölmede bağlan.
    pub const CONNECT_SPLIT: &str = "home.connect-split";
    pub const EDIT: &str = "home.edit";
    pub const TOGGLE_FAVORITE: &str = "home.toggle-favorite";
    /// Hedef: (host kimliği, grup adı) (`(ss)`); boş grup adı "gruptan çıkar".
    pub const SET_GROUP: &str = "home.set-group";
    /// Hedef: host kimliği; yeni grup adı sorar ve hostu oraya taşır.
    pub const MOVE_TO_NEW_GROUP: &str = "home.move-to-new-group";
    pub const DELETE_HOST: &str = "home.delete-host";
    /// Parametresiz.
    pub const NEW_GROUP: &str = "home.new-group";
    pub const RENAME_GROUP: &str = "home.rename-group";
    pub const DELETE_GROUP: &str = "home.delete-group";
    pub const RENAME_TAG: &str = "home.rename-tag";
    pub const DELETE_TAG: &str = "home.delete-tag";
}

/// Kartta gösterilen en fazla etiket; fazlası "+n" olarak yazılır.
const MAX_TAGS: usize = 3;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/host-card.ui")]
    pub struct HostCard {
        #[template_child]
        pub layout_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub header_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub text_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub avatar_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub tags_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub favorite_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        /// Sağ tık menüsü; ⋮ düğmesiyle aynı menüyü gösterir.
        pub context_menu: OnceCell<ContextMenu>,
        /// Menünün kurulacağı bilgi; menü ancak açılırken kurulur.
        pub menu_source: RefCell<Option<(HostItem, Vec<GroupName>)>>,
        /// Sürüklenirken taşınan host kimliği.
        pub token: RefCell<String>,
        /// Simgeye eklenen işletim sistemi renk sınıfı (yeniden bağlarken kaldırılır).
        pub os_class: RefCell<Option<String>>,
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
            let weak = obj.downgrade();
            let _ = self.context_menu.set(attach_context_menu(&*obj, move || {
                weak.upgrade()
                    .and_then(|card| card.menu())
                    .map(|m| m.upcast())
            }));
            // ⋮ menüsü de açılırken kurulur.
            self.menu_button.set_create_popup_func(|button| {
                let card = button
                    .ancestor(super::HostCard::static_type())
                    .and_downcast::<super::HostCard>();
                button.set_menu_model(card.and_then(|c| c.menu()).as_ref());
            });
            attach_drag_source(&obj);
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
    /// Liste görünümü: kart tek satır olur. Simge | ad, adres | etiketler |
    /// yıldız, menü. Kartlar her yeniden kurulumda yeni oluşturulduğu için
    /// yalnızca ızgaradan listeye geçiş gerekir.
    pub fn set_list_layout(&self) {
        let imp = self.imp();
        let row = &imp.layout_box;
        row.set_orientation(gtk::Orientation::Horizontal);
        row.set_spacing(14);
        // Simge başa, düğmeler sona.
        imp.header_box.remove(&*imp.avatar_icon);
        row.prepend(&*imp.avatar_icon);
        row.reorder_child_after(&*imp.header_box, Some(&*imp.tags_box));
        for child in [
            imp.avatar_icon.upcast_ref::<gtk::Widget>(),
            imp.text_box.upcast_ref(),
            imp.tags_box.upcast_ref(),
            imp.header_box.upcast_ref(),
        ] {
            child.set_valign(gtk::Align::Center);
        }
        imp.favorite_button.set_valign(gtk::Align::Center);
        imp.menu_button.set_valign(gtk::Align::Center);
        imp.text_box.set_hexpand(true);
        // Başlıktaki boşluk ızgarada düğmeleri sağa iter; satırda genişlemesin.
        imp.header_box.set_hexpand(false);
        self.add_css_class("list");
    }

    /// Kartı bir hosta bağlar. `groups`: menüde listelenecek mevcut gruplar.
    pub fn bind(&self, item: &HostItem, groups: &[GroupName]) {
        let imp = self.imp();
        let token = item.key.token();
        imp.token.replace(token.clone());

        // Etiketler düz metin gösterir (markup kapalı); config'teki değerler yorumlanmaz.
        imp.title_label.set_label(&item.label);
        imp.subtitle_label.set_label(&item.subtitle);
        let source = match item.key {
            HostKey::Config(_) => "~/.ssh/config",
            HostKey::Saved(_) => "Uygulamada kayıtlı",
        };
        let os_line = item
            .meta
            .os()
            .map(|os| format!("\n{os}"))
            .unwrap_or_default();
        self.set_tooltip_text(Some(&format!(
            "{}\n{}{os_line}\n{source}",
            item.label, item.subtitle
        )));
        let os = item.meta.os();
        let icon = match (os, &item.key) {
            (Some(os), _) => os_icon_name(os),
            (None, HostKey::Config(_)) => "network-server-symbolic".to_string(),
            (None, HostKey::Saved(_)) => "computer-symbolic".to_string(),
        };
        imp.avatar_icon.set_icon_name(Some(&icon));
        if let Some(old) = imp.os_class.take() {
            imp.avatar_icon.remove_css_class(&old);
        }
        if let Some(os) = os {
            let class = os_css_class(os);
            imp.avatar_icon.add_css_class(&class);
            imp.os_class.replace(Some(class));
        }

        while let Some(child) = imp.tags_box.first_child() {
            imp.tags_box.remove(&child);
        }
        // Grup adı ilk çip: ana ekranda hostun hangi grupta olduğu görünsün.
        let group = item.meta.group();
        if let Some(group) = &group {
            let group_chip = chip(group.as_str());
            group_chip.add_css_class("group-chip");
            imp.tags_box.append(&group_chip);
        }
        // Kasada parola/anahtar varsa küçük bir anahtar simgesi.
        if item.meta.vault {
            let key = gtk::Image::builder()
                .icon_name("sshalperen-key-symbolic")
                .pixel_size(12)
                .tooltip_text("Parola ya da anahtar kasada")
                .css_classes(["tag-chip", "vault-chip"])
                .build();
            imp.tags_box.append(&key);
        }
        let tags = item.meta.tags();
        for tag in tags.iter().take(MAX_TAGS) {
            imp.tags_box.append(&chip(tag.as_str()));
        }
        if tags.len() > MAX_TAGS {
            imp.tags_box
                .append(&chip(&format!("+{}", tags.len() - MAX_TAGS)));
        }
        imp.tags_box
            .set_visible(group.is_some() || !tags.is_empty() || item.meta.vault);

        let favorite = item.meta.favorite;
        let (icon, tooltip) = if favorite {
            ("starred-symbolic", "Favorilerden çıkar")
        } else {
            ("non-starred-symbolic", "Favorilere ekle")
        };
        imp.favorite_button.set_icon_name(icon);
        imp.favorite_button.set_tooltip_text(Some(tooltip));
        imp.favorite_button
            .set_action_target_value(Some(&token.to_variant()));
        if favorite {
            imp.favorite_button.add_css_class("is-favorite");
        } else {
            imp.favorite_button.remove_css_class("is-favorite");
        }

        imp.menu_source
            .replace(Some((item.clone(), groups.to_vec())));
    }

    /// Kartın menüsü (bağlanmadıysa `None`); her açılışta yeniden kurulur.
    fn menu(&self) -> Option<gio::Menu> {
        self.imp()
            .menu_source
            .borrow()
            .as_ref()
            .map(|(item, groups)| card_menu(item, groups))
    }
}

/// Kartı sürüklenebilir yapar; sürüklerken kartın görüntüsü imleçte durur.
fn attach_drag_source(card: &HostCard) {
    let drag = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .build();
    drag.connect_prepare(glib::clone!(
        #[weak]
        card,
        #[upgrade_or]
        None,
        move |_, _, _| {
            let token = card.imp().token.borrow().clone();
            Some(gdk::ContentProvider::for_value(&token.to_value()))
        }
    ));
    drag.connect_drag_begin(glib::clone!(
        #[weak]
        card,
        move |source, _| {
            card.add_css_class("dragging");
            source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&card))), 24, 24);
        }
    ));
    drag.connect_drag_end(glib::clone!(
        #[weak]
        card,
        move |_, _, _| card.remove_css_class("dragging")
    ));
    card.add_controller(drag);
}

/// İşletim sisteminin simge adı (`resources/icons`).
pub fn os_icon_name(os: OsKind) -> String {
    format!("sshalperen-os-{}-symbolic", os.icon_slug())
}

/// Simgenin rengi için CSS sınıfı (`style.css`: `.os-ubuntu` …).
fn os_css_class(os: OsKind) -> String {
    format!("os-{}", os.icon_slug())
}

fn chip(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(12)
        .css_classes(["tag-chip"])
        .build()
}

/// Kartın sağ tık menüsü. Menü ve modeli ilk sağ tıkta kurulur: yüzlerce
/// kartın her biri açılışta kendi `PopoverMenu`sünü kursaydı ekran
/// saniyelerce donardı. `model` tıklama anında sorulur (`None`: menü yok).
/// Kart yok edilirken `ContextMenu::unparent` çağrılmalı.
pub fn attach_context_menu(
    widget: &impl IsA<gtk::Widget>,
    model: impl Fn() -> Option<gio::MenuModel> + 'static,
) -> ContextMenu {
    let handle = ContextMenu::default();
    let popover = handle.0.clone();
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    click.connect_pressed(move |gesture, _, x, y| {
        let Some(model) = model() else {
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let Some(widget) = gesture.widget() else {
            return;
        };
        let menu = popover
            .borrow_mut()
            .get_or_insert_with(|| {
                let menu = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
                menu.set_parent(&widget);
                menu.set_has_arrow(false);
                menu.set_halign(gtk::Align::Start);
                menu
            })
            .clone();
        menu.set_menu_model(Some(&model));
        // Koordinatlar widget'a göredir; tam sayıya yuvarlamak yeterli.
        menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        menu.popup();
    });
    widget.add_controller(click);
    handle
}

/// `attach_context_menu`ün kurduğu (ya da henüz kurmadığı) menü.
#[derive(Debug, Default)]
pub struct ContextMenu(Rc<RefCell<Option<gtk::PopoverMenu>>>);

impl ContextMenu {
    /// Kart yok edilirken: menü kurulduysa karttan ayrılır.
    pub fn unparent(&self) {
        if let Some(menu) = self.0.take() {
            menu.unparent();
        }
    }
}

/// Sağ tık, ⋮ düğmesinin o anki menüsünü gösterir (küçük, sabit menülü kartlar).
pub fn mirror_menu_button(button: &gtk::MenuButton) -> impl Fn() -> Option<gio::MenuModel> + use<> {
    let button = button.downgrade();
    move || button.upgrade().and_then(|b| b.menu_model())
}

/// Kart menüsü: bağlan, düzenle; favori, gruba taşı, gruptan çıkar; sil.
fn card_menu(item: &HostItem, groups: &[GroupName]) -> gio::Menu {
    let token = item.key.token();
    let target = token.to_variant();
    let menu = gio::Menu::new();

    let main = gio::Menu::new();
    main.append_item(&action_item("Bağlan", actions::CONNECT, &target));
    main.append_item(&action_item(
        "Yan bölmede bağlan",
        actions::CONNECT_SPLIT,
        &target,
    ));
    main.append_item(&action_item("Düzenle…", actions::EDIT, &target));
    menu.append_section(None, &main);

    let organize = gio::Menu::new();
    let favorite_label = if item.meta.favorite {
        "Favorilerden çıkar"
    } else {
        "Favorilere ekle"
    };
    organize.append_item(&action_item(
        favorite_label,
        actions::TOGGLE_FAVORITE,
        &target,
    ));
    let current = item.meta.group();
    let move_to = gio::Menu::new();
    let existing = gio::Menu::new();
    for group in groups.iter().filter(|g| Some(*g) != current.as_ref()) {
        existing.append_item(&action_item(
            &escape_mnemonic(group.as_str()),
            actions::SET_GROUP,
            &(token.as_str(), group.as_str()).to_variant(),
        ));
    }
    move_to.append_section(None, &existing);
    let manage = gio::Menu::new();
    manage.append_item(&action_item(
        "Yeni grup…",
        actions::MOVE_TO_NEW_GROUP,
        &target,
    ));
    move_to.append_section(None, &manage);
    organize.append_submenu(Some("Gruba taşı"), &move_to);
    if current.is_some() {
        organize.append_item(&action_item(
            "Gruptan çıkar",
            actions::SET_GROUP,
            &(token.as_str(), "").to_variant(),
        ));
    }
    menu.append_section(None, &organize);

    if matches!(item.key, HostKey::Saved(_)) {
        let danger = gio::Menu::new();
        danger.append_item(&action_item("Sil…", actions::DELETE_HOST, &target));
        menu.append_section(None, &danger);
    }
    menu
}

pub fn action_item(label: &str, action: &str, target: &glib::Variant) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), Some(target));
    item
}

/// Menü etiketlerinde `_` kısayol harfi işaretidir; addaki `_` görünür
/// kalsın diye ikiye katlanır.
pub fn escape_mnemonic(s: &str) -> String {
    s.replace('_', "__")
}
