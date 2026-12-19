//! Başlık çubuğundaki oturum sekmeleri. Düzen `resources/ui/tab-strip.ui`.
//!
//! Sekmelerin kendisi `adw::TabView`dadır; bu şerit yalnızca onları gösterir
//! (tasarımdaki gibi: harf avatarı, ad, durum noktası, kapat). `AdwTabBar`
//! kullanılmaz: göstergeyi başa koyar, sırası değiştirilemez.
//!
//! Sürükleme içeriği `adw::TabPage`dir: pencere, sekmeyi bir bölmenin
//! kenarına bırakınca ekranı böler (ADR 0009). Şeride bırakılan sekme
//! bırakılan yere taşınır.

use std::cell::{OnceCell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};

/// Sekmede gösterilen bilgi (pencere verir).
#[derive(Debug, Clone, Default)]
pub struct TabInfo {
    /// Avatar harfi ve renk sınıfı (`os-badge-*`).
    pub letter: String,
    /// İşletim sisteminin simgesi; varsa harf yerine gösterilir.
    pub icon: Option<String>,
    pub color_class: &'static str,
    /// Durum noktası sınıfı: `live`, `local`, `closed`.
    pub dot_class: &'static str,
    pub dot_tooltip: String,
}

type InfoFn = dyn Fn(&adw::TabPage) -> TabInfo;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/tab-strip.ui")]
    pub struct TabStrip {
        #[template_child]
        pub tabs: TemplateChild<gtk::Box>,
        pub view: OnceCell<adw::TabView>,
        pub info: OnceCell<Box<InfoFn>>,
        /// Şeritteki sekme kutuları, görünümdeki sırayla.
        pub items: RefCell<Vec<(adw::TabPage, gtk::Box)>>,
    }

    impl std::fmt::Debug for TabStrip {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("TabStrip").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TabStrip {
        const NAME: &'static str = "SshAlperenTabStrip";
        type Type = super::TabStrip;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TabStrip {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
                std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| vec![glib::subclass::Signal::builder("activated").build()])
        }
    }
    impl WidgetImpl for TabStrip {}
    impl BinImpl for TabStrip {}
}

glib::wrapper! {
    pub struct TabStrip(ObjectSubclass<imp::TabStrip>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for TabStrip {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl TabStrip {
    /// Şeridi görünüme bağlar. `info` her sekmenin avatarını ve durumunu verir.
    pub fn bind(&self, view: &adw::TabView, info: impl Fn(&adw::TabPage) -> TabInfo + 'static) {
        let imp = self.imp();
        let _ = imp.view.set(view.clone());
        let _ = imp.info.set(Box::new(info));
        // `pages()` modeli yalnızca biri tuttukça yaşar (libadwaita); onun
        // `items-changed`i yerine görünümün kendi sinyalleri dinlenir.
        // Ayrılma sinyali sayfa listeden çıkmadan gelir: yeniden kurma bekletilir.
        let later = glib::clone!(
            #[weak(rename_to = strip)]
            self,
            move || {
                glib::idle_add_local_once(glib::clone!(
                    #[weak]
                    strip,
                    move || strip.rebuild()
                ));
            }
        );
        let on_detach = later.clone();
        view.connect_page_detached(move |_, _, _| on_detach());
        let on_attach = later.clone();
        view.connect_page_attached(move |_, _, _| on_attach());
        view.connect_page_reordered(move |_, _, _| later());
        view.connect_selected_page_notify(glib::clone!(
            #[weak(rename_to = strip)]
            self,
            move |_| strip.update_selection()
        ));
        self.setup_reorder_drop();
        self.rebuild();
    }

    /// Hostlar ya da SFTP gösterilirken seçili sekme de seçili görünmez.
    pub fn set_inactive(&self, inactive: bool) {
        if inactive {
            self.add_css_class("inactive");
        } else {
            self.remove_css_class("inactive");
        }
    }

    /// Sekmelerin adını, avatarını ve durumunu yeniden okur.
    pub fn refresh(&self) {
        self.rebuild();
    }

    fn rebuild(&self) {
        let imp = self.imp();
        let Some(view) = imp.view.get() else {
            return;
        };
        while let Some(child) = imp.tabs.first_child() {
            imp.tabs.remove(&child);
        }
        let mut items = Vec::new();
        for i in 0..view.n_pages() {
            let page = view.nth_page(i);
            let item = self.build_tab(&page);
            imp.tabs.append(&item);
            items.push((page, item));
        }
        imp.items.replace(items);
        self.update_selection();
    }

    fn update_selection(&self) {
        let imp = self.imp();
        let selected = imp.view.get().and_then(adw::TabView::selected_page);
        for (page, item) in imp.items.borrow().iter() {
            if Some(page) == selected.as_ref() {
                item.add_css_class("selected");
            } else {
                item.remove_css_class("selected");
            }
        }
    }

    fn build_tab(&self, page: &adw::TabPage) -> gtk::Box {
        let info = self.imp().info.get().map(|f| f(page)).unwrap_or_default();
        // Tasarımda sabit 184×36; uzun ad üç noktayla kısalır.
        let item = gtk::Box::builder()
            .width_request(184)
            .height_request(36)
            .hexpand(false)
            .spacing(8)
            .css_classes(["session-tab"])
            .tooltip_text(page.tooltip().unwrap_or_default().as_str())
            .build();
        let avatar = super::host_card::avatar_box(
            &info.letter,
            info.icon.as_deref(),
            12,
            &["tab-avatar", info.color_class],
        );
        let title = gtk::Label::builder()
            .label(page.title().as_str())
            .hexpand(true)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(1)
            .css_classes(["tab-title"])
            .build();
        let dot = gtk::Box::builder()
            .valign(gtk::Align::Center)
            .css_classes(["tab-dot", info.dot_class])
            .tooltip_text(&info.dot_tooltip)
            .build();
        let close = gtk::Button::builder()
            .icon_name("sshalperen-close-symbolic")
            .valign(gtk::Align::Center)
            .tooltip_text("Sekmeyi kapat")
            .css_classes(["tab-close"])
            .build();
        close.connect_clicked(glib::clone!(
            #[weak(rename_to = strip)]
            self,
            #[weak]
            page,
            move |_| {
                if let Some(view) = strip.imp().view.get() {
                    view.close_page(&page);
                }
            }
        ));
        item.append(&avatar);
        item.append(&title);
        item.append(&dot);
        item.append(&close);

        // Çift tık sekmeye ad verir; sağ tık menü açar (ad ver, ayır, kapat).
        let rename = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        rename.connect_pressed(glib::clone!(
            #[weak(rename_to = strip)]
            self,
            #[weak]
            page,
            move |_, n_press, _, _| {
                if n_press == 2
                    && let Some(view) = strip.imp().view.get()
                {
                    view.set_selected_page(&page);
                    let _ = strip.activate_action("win.rename-tab", None);
                }
            }
        ));
        item.add_controller(rename);
        let menu_click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        menu_click.connect_pressed(glib::clone!(
            #[weak(rename_to = strip)]
            self,
            #[weak]
            page,
            #[weak]
            item,
            move |gesture, _, x, y| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(view) = strip.imp().view.get() {
                    view.set_selected_page(&page);
                }
                strip.popup_tab_menu(&item, x, y);
            }
        ));
        item.add_controller(menu_click);

        // Sol tık seçer, orta tık kapatır.
        let click = gtk::GestureClick::builder().button(0).build();
        click.connect_released(glib::clone!(
            #[weak(rename_to = strip)]
            self,
            #[weak]
            page,
            move |gesture, _, _, _| {
                let Some(view) = strip.imp().view.get() else {
                    return;
                };
                match gesture.current_button() {
                    gdk::BUTTON_MIDDLE => {
                        view.close_page(&page);
                    }
                    gdk::BUTTON_PRIMARY => {
                        view.set_selected_page(&page);
                        strip.emit_activated();
                    }
                    _ => {}
                }
            }
        ));
        item.add_controller(click);

        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::MOVE);
        drag.connect_prepare(glib::clone!(
            #[weak]
            page,
            #[upgrade_or]
            None,
            move |_, _, _| Some(gdk::ContentProvider::for_value(&page.to_value()))
        ));
        drag.connect_drag_begin(glib::clone!(
            #[weak]
            item,
            move |source, _| {
                let icon = gtk::WidgetPaintable::new(Some(&item));
                source.set_icon(Some(&icon), 20, 18);
            }
        ));
        item.add_controller(drag);
        item
    }

    /// Sekmenin sağ tık menüsü (seçili sekmeye uygulanır).
    fn popup_tab_menu(&self, item: &gtk::Box, x: f64, y: f64) {
        use super::menus::{self, label};
        let menu = gio::Menu::new();
        let main = gio::Menu::new();
        main.append(
            Some(&label("✎", "Yeniden adlandır…")),
            Some("win.rename-tab"),
        );
        main.append(Some(&label("⌕", "Terminalde bul…")), Some("win.find"));
        main.append(Some(&label("◫", "Sağa böl")), Some("win.split-right"));
        menu.append_section(None, &main);
        let danger = gio::Menu::new();
        danger.append(Some(&label("✕", "Kapat")), Some("win.close-tab"));
        menu.append_section(None, &danger);
        menus::tag(&menu, &[menus::DANGER_LAST]);
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        menus::style_popover(&popover, Some(menu.upcast_ref()));
        // Şeride bağlanır: sekme seçilince şerit yeniden kurulabilir, menü
        // sekmeyle birlikte kaybolmasın.
        let point = item
            .compute_point(self, &gtk::graphene::Point::new(x as f32, y as f32))
            .unwrap_or_else(|| gtk::graphene::Point::new(x as f32, y as f32));
        popover.set_parent(self);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(
            point.x() as i32,
            point.y() as i32,
            1,
            1,
        )));
        // Menü kapanınca sekmeden ayrılır (sekme yeniden kurulabilir).
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    }

    /// Şeride bırakılan sekme, bırakıldığı yere taşınır.
    fn setup_reorder_drop(&self) {
        let target = gtk::DropTarget::new(adw::TabPage::static_type(), gdk::DragAction::MOVE);
        target.connect_drop(glib::clone!(
            #[weak(rename_to = strip)]
            self,
            #[upgrade_or]
            false,
            move |_, value, x, _| {
                let (Ok(page), Some(view)) = (value.get::<adw::TabPage>(), strip.imp().view.get())
                else {
                    return false;
                };
                if view.page_position(&page) < 0 {
                    return false;
                }
                let index = strip.index_at(x);
                view.reorder_page(&page, index);
                true
            }
        ));
        self.imp().tabs.add_controller(target);
    }

    /// `x` (şerit kutusuna göre) hangi sekmenin üstünde.
    fn index_at(&self, x: f64) -> i32 {
        let imp = self.imp();
        let items = imp.items.borrow();
        let mut index = 0;
        for (i, (_, item)) in items.iter().enumerate() {
            let middle = item
                .compute_point(
                    &*imp.tabs,
                    &gtk::graphene::Point::new(item.width() as f32 / 2.0, 0.0),
                )
                .map_or(0.0, |p| f64::from(p.x()));
            if x > middle {
                index = i + 1;
            }
        }
        i32::try_from(index.min(items.len().saturating_sub(1))).unwrap_or(0)
    }

    fn emit_activated(&self) {
        self.emit_by_name::<()>("activated", &[]);
    }

    /// Bir sekmeye tıklandı (zaten seçili olsa da).
    pub fn connect_activated<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "activated",
            false,
            glib::closure_local!(move |strip: &Self| f(strip)),
        )
    }
}
