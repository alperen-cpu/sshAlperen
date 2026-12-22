//! Host ızgarasındaki kutucuk ya da liste görünümündeki satır. Düzen
//! `resources/ui/host-card.ui` içindedir.
//!
//! Kutucuk yalnızca gösterir; düğme ve menü öğeleri `home.*` eylemlerini
//! (bkz. `home.rs`) host kimliğini (`HostKey::token`) hedef vererek tetikler.
//! Kutucuk sürüklenebilir: taşınan değer host kimliğidir (metin); bırakılan
//! yer (`HomePage::accept_host_drops`) onu `HostKey::from_token` ile doğrular.
//!
//! Kartlar `HostGrid` içinde yeniden kullanılır: `bind` her çağrıda kartın
//! tüm görünür durumunu baştan kurar. Tıklama ya da Enter `activated`
//! sinyalini verir; ne olacağına (bağlan ya da seç) ızgara karar verir.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use adw::subclass::prelude::*;
use domain::{GroupName, HostItem, HostKey, OsKind, Reachability};
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::columns_layout::ColumnsLayout;

/// Kartın ve kenar çubuğunun eylemleri; `HomePage` bu adlarla kurar.
/// Hedefi `s` olanlar host kimliğini (`HostKey::token`) ya da grup/etiket adını alır.
pub mod actions {
    pub const CONNECT: &str = "home.connect";
    /// Son oturum sekmesinde yan bölmede bağlan.
    pub const CONNECT_SPLIT: &str = "home.connect-split";
    pub const EDIT: &str = "home.edit";
    /// Hostun bilgileriyle dolu "Yeni host" paneli.
    pub const DUPLICATE: &str = "home.duplicate";
    /// Kayıtlı hostu `~/.ssh/config` bloğu olarak panoya kopyalar.
    pub const COPY_CONFIG: &str = "home.copy-config";
    pub const TOGGLE_FAVORITE: &str = "home.toggle-favorite";
    /// Hedef: (host kimliği, grup adı) (`(ss)`); boş grup adı "gruptan çıkar".
    pub const SET_GROUP: &str = "home.set-group";
    /// Hedef: host kimliği; yeni grup adı sorar ve hostu oraya taşır.
    pub const MOVE_TO_NEW_GROUP: &str = "home.move-to-new-group";
    pub const DELETE_HOST: &str = "home.delete-host";
    /// Parametresiz.
    pub const NEW_GROUP: &str = "home.new-group";
    /// Parametresiz: Anahtarlık / Parçacıklar ekranına geçip yenisini açar.
    pub const NEW_KEY: &str = "home.new-key";
    pub const NEW_SNIPPET: &str = "home.new-snippet";
    /// Parametresiz: kasanın kilidini açar.
    pub const UNLOCK_VAULT: &str = "home.unlock-vault";
    /// Parametresiz: diskteki anahtar dosyalarını kasaya alır (ADR 0026).
    pub const ADOPT_KEYS: &str = "home.adopt-keys";
    /// Parametresiz: aramaya yazılan adresi yeni host formuna doldurur.
    pub const SAVE_ADDRESS: &str = "home.save-address";
    pub const RENAME_GROUP: &str = "home.rename-group";
    /// Hedef: grup adı; yeni host o grupta başlar.
    pub const NEW_HOST_IN_GROUP: &str = "home.new-host-in-group";
    pub const DELETE_GROUP: &str = "home.delete-group";
    /// Seçim kipi (parametresiz; seçili hostlara uygulanır).
    pub const SELECT_ALL: &str = "home.select-all";
    pub const SELECTION_DONE: &str = "home.selection-done";
    /// Hedef: grup adı; boş ad "gruptan çıkar".
    pub const BULK_GROUP: &str = "home.bulk-group";
    pub const BULK_NEW_GROUP: &str = "home.bulk-new-group";
    pub const BULK_TAG: &str = "home.bulk-tag";
    pub const BULK_FAVORITE: &str = "home.bulk-favorite";
    pub const BULK_DELETE: &str = "home.bulk-delete";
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
        pub avatar_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub vault_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub missing_key_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub tags_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub last_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub select_check: TemplateChild<gtk::CheckButton>,
        #[template_child]
        pub status_dot: TemplateChild<gtk::Box>,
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
        /// Avatara eklenen işletim sistemi renk sınıfı (yeniden bağlarken kaldırılır).
        pub os_class: Cell<&'static str>,
        /// Avatarda gösterilen sistem (kart yeniden bağlanınca boşuna kurulmasın).
        pub shown_os: Cell<Option<Option<OsKind>>>,
        /// Etiket çipleri; ilk bağlamada kurulur, sonra yeniden kullanılır.
        pub chips: OnceCell<Chips>,
        /// Gösterilen erişilebilirlik durumu (`set_reach` aynıysa dokunmaz).
        pub reach: Cell<Reachability>,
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
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("activated").build()])
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            let weak = obj.downgrade();
            on_activate(&*obj, move || {
                if let Some(card) = weak.upgrade() {
                    card.emit_by_name::<()>("activated", &[]);
                }
            });
            let weak = obj.downgrade();
            let _ = self.context_menu.set(attach_context_menu(&*obj, move || {
                weak.upgrade()
                    .and_then(|card| card.menu())
                    .map(|m| m.upcast())
            }));
            // ⋯ menüsü de açılırken kurulur.
            self.menu_button.set_create_popup_func(|button| {
                let card = button
                    .ancestor(super::HostCard::static_type())
                    .and_downcast::<super::HostCard>();
                button.set_menu_model(card.and_then(|c| c.menu()).as_ref());
                super::super::menus::style_button(button);
            });
            // Menü açıkken kart vurgulu kalır (tuvaldeki gibi).
            self.menu_button.connect_active_notify(glib::clone!(
                #[weak]
                obj,
                move |button| {
                    if button.is_active() {
                        obj.add_css_class("menu-open");
                    } else {
                        obj.remove_css_class("menu-open");
                    }
                }
            ));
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
    /// Liste görünümü: kart tablonun bir satırı olur (tuvaldeki sütunlar,
    /// `columns_layout::HOST_COLUMNS`): onay | avatar | ad | adres |
    /// etiketler | son bağlantı | düğmeler. Izgara görünüm değişince kartları
    /// yeniden kurduğu için yalnızca ızgaradan listeye geçiş gerekir.
    pub fn set_list_layout(&self) {
        let imp = self.imp();
        let row = &imp.layout_box;
        row.set_orientation(gtk::Orientation::Horizontal);
        imp.header_box.remove(&*imp.avatar_box);
        imp.header_box.remove(&*imp.select_check);
        imp.text_box.remove(&*imp.subtitle_label);
        // Başlıktaki boşluk ızgarada düğmeleri sağa iter; satırda gerekmez.
        if let Some(spacer) = imp.header_box.first_child() {
            spacer.set_visible(false);
        }
        row.prepend(&*imp.avatar_box);
        row.prepend(&*imp.select_check);
        row.insert_child_after(&*imp.subtitle_label, Some(&*imp.text_box));
        row.reorder_child_after(&*imp.tags_box, Some(&*imp.subtitle_label));
        row.reorder_child_after(&*imp.last_label, Some(&*imp.tags_box));
        row.reorder_child_after(&*imp.header_box, Some(&*imp.last_label));
        row.set_layout_manager(Some(ColumnsLayout::default()));
        imp.last_label.set_visible(true);
        imp.last_label.remove_css_class("dim-label");
        imp.last_label.remove_css_class("caption");
        imp.last_label.set_xalign(0.0);
        imp.last_label.set_width_chars(-1);
        for child in [
            imp.select_check.upcast_ref::<gtk::Widget>(),
            imp.avatar_box.upcast_ref(),
            imp.text_box.upcast_ref(),
            imp.subtitle_label.upcast_ref(),
            imp.tags_box.upcast_ref(),
            imp.last_label.upcast_ref(),
            imp.header_box.upcast_ref(),
        ] {
            child.set_valign(gtk::Align::Center);
        }
        imp.select_check.set_halign(gtk::Align::Start);
        imp.avatar_box.set_halign(gtk::Align::Start);
        imp.header_box.set_halign(gtk::Align::End);
        imp.header_box.set_spacing(2);
        imp.favorite_button.set_valign(gtk::Align::Center);
        imp.menu_button.set_valign(gtk::Align::Center);
        imp.vault_icon.set_valign(gtk::Align::Center);
        imp.missing_key_icon.set_valign(gtk::Align::Center);
        self.add_css_class("list");
        // Durum henüz bilinmiyorsa da listede gri nokta görünür.
        if imp.reach.get() == Reachability::Unknown {
            imp.status_dot.set_visible(true);
            imp.status_dot
                .set_tooltip_text(Some("Erişilebilirlik bilinmiyor"));
        }
    }

    /// Kartı bir hosta bağlar. `groups`: menüde listelenecek mevcut gruplar.
    pub fn bind(&self, item: &HostItem, groups: &[GroupName]) {
        let imp = self.imp();
        // Izgara aynı kartı sık sık aynı hostla yeniden bağlar: değişiklik yoksa dokunma.
        if imp
            .menu_source
            .borrow()
            .as_ref()
            .is_some_and(|(i, g)| i == item && g == groups)
        {
            return;
        }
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
        let (letter, class) = os_badge(os);
        if imp.shown_os.replace(Some(os)) != Some(os) {
            let size = if self.has_css_class("list") { 16 } else { 20 };
            fill_avatar(
                &imp.avatar_box,
                letter,
                os.map(os_icon_name).as_deref(),
                size,
            );
        }
        let old = imp.os_class.replace(class);
        if old != class {
            if !old.is_empty() {
                imp.avatar_box.remove_css_class(old);
            }
            imp.avatar_box.add_css_class(class);
        }
        // Kasada parola/anahtar varsa başlıkta kilit.
        imp.vault_icon.set_visible(item.meta.vault);
        // Anahtar dosyası yolu var ama dosya bu bilgisayarda yok (kasada da
        // kimlik yok): bağlanınca ssh anahtarsız dener.
        let missing = item
            .identity
            .as_ref()
            .filter(|_| !item.meta.vault)
            .filter(|f| {
                !std::path::Path::new(&super::key_adoption::expand_home(f.as_str())).exists()
            });
        imp.missing_key_icon.set_visible(missing.is_some());
        if let Some(file) = missing {
            imp.missing_key_icon.set_tooltip_text(Some(&format!(
                "Anahtar dosyası bu bilgisayarda yok: {}\nDosyanın olduğu bilgisayarda \
                 Anahtarlık › Kasaya al; eşitlemeyle buraya da gelir.",
                file.as_str()
            )));
        }

        // Çipler yeniden kullanılır (kart kaydırırken sık bağlanır):
        // en fazla MAX_TAGS etiket ve "+n".
        let chips = imp.chips.get_or_init(|| Chips::new(&imp.tags_box));
        let tags = item.meta.tags();
        for (i, chip) in chips.tags.iter().enumerate() {
            match tags.get(i) {
                Some(tag) => chip.set(tag.as_str()),
                None => chip.root.set_visible(false),
            }
        }
        chips.more.set_visible(tags.len() > MAX_TAGS);
        if tags.len() > MAX_TAGS {
            chips.more.set_label(&format!("+{}", tags.len() - MAX_TAGS));
        }
        let has_chips = !tags.is_empty();
        let list_mode = self.has_css_class("list");
        if list_mode {
            let text = item
                .meta
                .last_used()
                .map(|then| domain::browse::last_used_text(then, unix_now()))
                .unwrap_or_else(|| "—".to_string());
            imp.last_label.set_label(&text);
        }
        chips.spacer.set_visible(!has_chips && !list_mode);
        imp.tags_box.set_visible(has_chips || !list_mode);

        let favorite = item.meta.favorite;
        let tooltip = if favorite {
            "Favorilerden çıkar"
        } else {
            "Favorilere ekle"
        };
        imp.favorite_button.set_tooltip_text(Some(tooltip));
        // Hedef önce: kart hedefsiz bir eyleme bağlı kalmasın (GTK uyarır).
        imp.favorite_button
            .set_action_target_value(Some(&token.to_variant()));
        imp.favorite_button
            .set_action_name(Some(actions::TOGGLE_FAVORITE));
        if favorite {
            imp.favorite_button.add_css_class("is-favorite");
        } else {
            imp.favorite_button.remove_css_class("is-favorite");
        }

        imp.menu_source
            .replace(Some((item.clone(), groups.to_vec())));
    }

    /// Bağlı hostun kimliği (`HostKey::token`).
    pub fn token(&self) -> String {
        self.imp().token.borrow().clone()
    }

    /// Kart tıklanınca ya da odaktayken Enter/boşluk basılınca.
    pub fn connect_activated<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "activated",
            false,
            glib::closure_local!(move |card: &Self| f(card)),
        )
    }

    /// Seçim kipi: onay kutusu görünür, yıldız ve menü gizlenir.
    pub fn set_selection(&self, mode: bool, selected: bool) {
        let imp = self.imp();
        imp.select_check.set_visible(mode);
        imp.select_check.set_active(selected);
        imp.favorite_button.set_visible(!mode);
        imp.menu_button.set_visible(!mode);
        if mode && selected {
            self.add_css_class("selected");
        } else {
            self.remove_css_class("selected");
        }
    }

    /// Erişilebilirlik noktası (ADR 0014); `Unknown`: gizli.
    pub fn set_reach(&self, reach: Reachability) {
        // Izgara kartları yerleşim sırasında da günceller: aynı durumda
        // stile dokunmak yeniden yerleşim ister (sonsuz döngü).
        if self.imp().reach.replace(reach) == reach {
            return;
        }
        let dot = &self.imp().status_dot;
        dot.remove_css_class("up");
        dot.remove_css_class("down");
        // Listede bilinmeyen durum da gri noktayla gösterilir (tuvaldeki gibi).
        let list = self.has_css_class("list");
        let tooltip = match reach {
            Reachability::Unknown if list => Some("Erişilebilirlik bilinmiyor"),
            Reachability::Unknown => None,
            Reachability::Up => {
                dot.add_css_class("up");
                Some("Erişilebilir: SSH portu bağlantı kabul ediyor")
            }
            Reachability::Down => {
                dot.add_css_class("down");
                Some("Erişilemiyor: SSH portuna bağlanılamadı")
            }
        };
        dot.set_visible(tooltip.is_some());
        dot.set_tooltip_text(tooltip);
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
        move |_, drag| {
            card.add_css_class("dragging");
            let icon = gtk::DragIcon::for_drag(drag);
            icon.set_child(Some(&drag_preview(&card)));
        }
    ));
    drag.connect_drag_end(glib::clone!(
        #[weak]
        card,
        move |_, _, _| card.remove_css_class("dragging")
    ));
    card.add_controller(drag);
}

/// Birincil tıklama ya da (odaktayken) Enter/boşluk `f`yi çağırır. Kartın
/// içindeki düğmeler tıklamayı kendileri alır; sürükleme tıklamayı iptal eder.
pub fn on_activate(widget: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let f = Rc::new(f);
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    let on_click = f.clone();
    click.connect_released(move |gesture, n_press, _, _| {
        if n_press == 1 {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            on_click();
        }
    });
    widget.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        if matches!(
            key,
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter | gdk::Key::space
        ) {
            f();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    widget.add_controller(keys);
}

/// İşletim sisteminin simge adı (`resources/icons`).
/// Harf avatarı: işletim sisteminin baş harfi ve renk sınıfı (`os-badge-*`,
/// `style.css`). Tasarımdaki eşleme: Ubuntu U, Debian D, Alma A, Rocky R,
/// Linux ve Raspberry Pi L, Windows W, bilinmeyen ?; yerel kabuk $.
pub fn os_badge(os: Option<OsKind>) -> (&'static str, &'static str) {
    match os {
        Some(OsKind::Ubuntu) => ("U", "os-badge-u"),
        Some(OsKind::Debian) => ("D", "os-badge-d"),
        Some(OsKind::Alma) => ("A", "os-badge-a"),
        Some(OsKind::Rocky) => ("R", "os-badge-r"),
        Some(OsKind::Linux | OsKind::Raspbian) => ("L", "os-badge-l"),
        Some(OsKind::Windows) => ("W", "os-badge-w"),
        Some(OsKind::Centos) => ("C", "os-badge-c"),
        Some(OsKind::Rhel) => ("R", "os-badge-h"),
        Some(OsKind::Fedora) => ("F", "os-badge-f"),
        Some(OsKind::Suse) => ("S", "os-badge-s"),
        Some(OsKind::Arch) => ("A", "os-badge-arch"),
        Some(OsKind::Alpine) => ("A", "os-badge-alpine"),
        Some(OsKind::Freebsd) => ("F", "os-badge-bsd"),
        Some(OsKind::Macos) => ("M", "os-badge-mac"),
        None => ("?", "os-badge-unknown"),
    }
}

/// Yerel kabuk sekmesinin avatarı.
pub const LOCAL_BADGE: (&str, &str) = ("$", "os-badge-local");

pub fn os_icon_name(os: OsKind) -> String {
    format!("sshalperen-os-{}-symbolic", os.icon_slug())
}

/// Avatar kutusunun içi: işletim sistemi biliniyorsa renkli zeminde
/// sistemin simgesi (Ubuntu, Debian…), değilse harf (`?`, `$`). Kutu renk ve
/// boyut sınıflarını (`.os-badge-*`) kendisi taşır.
pub fn fill_avatar(avatar: &gtk::Box, letter: &str, icon: Option<&str>, icon_size: i32) {
    // Tek çocuk kutunun tamamını alsın: yoksa doğal genişliğinde sola
    // yaslanır, simge ortalanmaz.
    avatar.set_homogeneous(true);
    while let Some(child) = avatar.first_child() {
        avatar.remove(&child);
    }
    let child: gtk::Widget = match icon {
        Some(name) => gtk::Image::builder()
            .icon_name(name)
            .pixel_size(icon_size)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build()
            .upcast(),
        None => gtk::Label::builder()
            .label(letter)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build()
            .upcast(),
    };
    avatar.append(&child);
}

/// Hazır avatar kutusu (sekme, sürükleme önizlemesi).
pub fn avatar_box(letter: &str, icon: Option<&str>, icon_size: i32, classes: &[&str]) -> gtk::Box {
    let avatar = gtk::Box::builder()
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .hexpand(false)
        .css_classes(classes.to_vec())
        .build();
    fill_avatar(&avatar, letter, icon, icon_size);
    avatar
}

/// Şu an, Unix saniyesi (saat bozuksa 0: metin "az önce" olur).
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Etiket renkleri (`style.css`: `.tag-c0` … `.tag-c7`).
const TAG_CLASSES: [&str; 8] = [
    "tag-c0", "tag-c1", "tag-c2", "tag-c3", "tag-c4", "tag-c5", "tag-c6", "tag-c7",
];

/// Etiketin rengi için CSS sınıfı. Renk adından türetilir: aynı etiket her
/// yerde (kenar çubuğu, kart) ve her açılışta aynı renktedir; saklanmaz.
pub fn tag_color_class(tag: &str) -> &'static str {
    // FNV-1a: küçük, kararlı; büyük/küçük harf farkı aynı etikettir.
    let hash = tag.to_lowercase().bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    TAG_CLASSES[(hash as usize) % TAG_CLASSES.len()]
}

/// Sürüklenen kartın önizlemesi: avatar, ad ve adres; hafif eğik (tuvaldeki gibi).
fn drag_preview(card: &HostCard) -> gtk::Widget {
    let imp = card.imp();
    let os = imp.shown_os.get().flatten();
    let avatar = avatar_box(
        os_badge(os).0,
        os.map(os_icon_name).as_deref(),
        18,
        &["host-avatar", "letter-avatar", imp.os_class.get()],
    );
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .build();
    text.append(
        &gtk::Label::builder()
            .label(imp.title_label.label())
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["card-title"])
            .build(),
    );
    text.append(
        &gtk::Label::builder()
            .label(imp.subtitle_label.label())
            .xalign(0.0)
            .max_width_chars(16)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["card-address"])
            .build(),
    );
    let row = gtk::Box::builder()
        .spacing(10)
        .width_request(210)
        .css_classes(["drag-preview-card"])
        .build();
    row.append(&avatar);
    row.append(&text);
    // Döndürülünce köşeler kesilmesin diye çevresinde boşluk.
    let frame = gtk::Box::builder()
        .css_classes(["drag-preview-frame"])
        .build();
    frame.append(&row);
    frame.upcast()
}

/// Kartın çipleri: sıraları sabit, görünürlükleri bağlanan hosta göre.
#[derive(Debug)]
pub struct Chips {
    tags: Vec<TagChip>,
    more: gtk::Label,
    /// Izgarada çipi olmayan kartta yer tutar: tüm kartlar aynı yükseklikte
    /// kalsın (sanal ızgara satır yüksekliğini türe göre bilir).
    spacer: gtk::Label,
}

impl Chips {
    fn new(container: &gtk::Box) -> Self {
        let tags: Vec<TagChip> = (0..MAX_TAGS).map(|_| TagChip::new()).collect();
        let more = chip("");
        let spacer = chip(" ");
        spacer.set_opacity(0.0);
        spacer.set_can_target(false);
        spacer.set_accessible_role(gtk::AccessibleRole::Presentation);
        container.append(&spacer);
        for tag in &tags {
            container.append(&tag.root);
        }
        container.append(&more);
        Self { tags, more, spacer }
    }
}

/// Etiket çipi: gri zeminde renkli kare nokta ve ad (tuvaldeki gibi).
#[derive(Debug)]
struct TagChip {
    root: gtk::Box,
    dot: gtk::Box,
    label: gtk::Label,
    color: Cell<&'static str>,
}

impl TagChip {
    fn new() -> Self {
        let dot = gtk::Box::builder()
            .valign(gtk::Align::Center)
            .css_classes(["chip-dot"])
            .build();
        let label = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(12)
            .build();
        let root = gtk::Box::builder()
            .spacing(5)
            .css_classes(["tag-chip", "card-chip"])
            .build();
        root.append(&dot);
        root.append(&label);
        Self {
            root,
            dot,
            label,
            color: Cell::new(""),
        }
    }

    fn set(&self, tag: &str) {
        self.label.set_label(tag);
        let class = tag_color_class(tag);
        let old = self.color.replace(class);
        if old != class {
            if !old.is_empty() {
                self.dot.remove_css_class(old);
            }
            self.dot.add_css_class(class);
        }
        self.root.set_visible(true);
    }
}

fn chip(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(12)
        .css_classes(["tag-chip", "card-chip"])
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
        super::menus::style_popover(&menu, Some(&model));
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

/// Kart menüsü (tuvaldeki gibi): bağlan, yan bölme, SFTP; düzenle, favori,
/// gruba taşı, gruptan çıkar; sil (yalnızca uygulamada kayıtlı hostlarda).
fn card_menu(item: &HostItem, groups: &[GroupName]) -> gio::Menu {
    use super::menus::{self, label};
    let token = item.key.token();
    let target = token.to_variant();
    let menu = gio::Menu::new();

    let main = gio::Menu::new();
    main.append_item(&action_item(
        &label("▶", "Bağlan"),
        actions::CONNECT,
        &target,
    ));
    main.append_item(&action_item(
        &label("◫", "Yan bölmede bağlan"),
        actions::CONNECT_SPLIT,
        &target,
    ));
    main.append_item(&action_item(
        &label("⇄", "SFTP'de aç"),
        "win.open-sftp",
        &target,
    ));
    menu.append_section(None, &main);

    let organize = gio::Menu::new();
    organize.append_item(&action_item(
        &label("✎", "Düzenle…"),
        actions::EDIT,
        &target,
    ));
    organize.append_item(&action_item(
        &label("⧉", "Kopyasını oluştur…"),
        actions::DUPLICATE,
        &target,
    ));
    let favorite_label = if item.meta.favorite {
        label("★", "Favorilerden çıkar")
    } else {
        label("☆", "Favorilere ekle")
    };
    organize.append_item(&action_item(
        &favorite_label,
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
        &label("+", "Yeni grup…"),
        actions::MOVE_TO_NEW_GROUP,
        &target,
    ));
    move_to.append_section(None, &manage);
    organize.append_submenu(Some(&label("▭", "Gruba taşı")), &move_to);
    if current.is_some() {
        organize.append_item(&action_item(
            &label("↩", "Gruptan çıkar"),
            actions::SET_GROUP,
            &(token.as_str(), "").to_variant(),
        ));
    }
    menu.append_section(None, &organize);

    if matches!(item.key, HostKey::Saved(_)) {
        let copy = gio::Menu::new();
        copy.append_item(&action_item(
            &label("⧉", "Config satırı olarak kopyala"),
            actions::COPY_CONFIG,
            &target,
        ));
        menu.append_section(None, &copy);
    }

    let mut classes = vec![menus::BOLD_FIRST];
    if matches!(item.key, HostKey::Saved(_)) {
        let danger = gio::Menu::new();
        danger.append_item(&action_item(
            &label("✕", "Sil…"),
            actions::DELETE_HOST,
            &target,
        ));
        menu.append_section(None, &danger);
        classes.push(menus::DANGER_LAST);
    }
    menus::tag(&menu, &classes);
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
