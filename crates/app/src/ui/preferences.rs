//! Tercihler penceresi. Düzen `resources/ui/preferences.ui` içindedir.
//!
//! Solda bölüm listesi, sağda bütün bölümler tek sayfada: listeden seçince
//! sayfa o bölüme kayar, kaydırınca listede görünen bölüm seçili olur.
//!
//! Pencere ayarları kendisi tutmaz: açılışta `SettingsService`ten okur, her
//! değişikliği hemen `update()` ile servise iletir. Uygulama ve kayıt servisin işidir.

use std::cell::OnceCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::settings::{ColorScheme, TerminalSettings};
use gtk::{glib, pango};

use crate::model::SettingsService;

/// Renk şeması düğmelerinin sırası (`preferences.ui` ile aynı).
const COLOR_SCHEMES: [ColorScheme; 3] =
    [ColorScheme::System, ColorScheme::Light, ColorScheme::Dark];

/// Sistem yazı tipinden özel yazı tipine geçerken başlangıç değeri.
const DEFAULT_FONT: &str = "Monospace 11";

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/preferences.ui")]
    pub struct PreferencesDialog {
        #[template_child]
        pub not_persistent_banner: TemplateChild<adw::Banner>,
        #[template_child]
        pub section_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub version_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub scroller: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub sections: TemplateChild<gtk::Box>,
        #[template_child]
        pub appearance_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub terminal_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub hosts_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub updates_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub scheme_system: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub scheme_light: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub scheme_dark: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub system_font_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub font_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub font_button: TemplateChild<gtk::FontDialogButton>,
        #[template_child]
        pub font_dialog: TemplateChild<gtk::FontDialog>,
        #[template_child]
        pub scrollback_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub check_updates_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub reachability_row: TemplateChild<adw::SwitchRow>,

        pub service: OnceCell<SettingsService>,
        /// Listeden seçilince kaydırma sürerken kaydırma olayı seçimi değiştirmesin.
        pub scrolling_to: std::cell::Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreferencesDialog {
        const NAME: &'static str = "SshAlperenPreferencesDialog";
        type Type = super::PreferencesDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for PreferencesDialog {}
    impl WidgetImpl for PreferencesDialog {}
    impl AdwDialogImpl for PreferencesDialog {}
}

glib::wrapper! {
    pub struct PreferencesDialog(ObjectSubclass<imp::PreferencesDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PreferencesDialog {
    pub fn new(service: &SettingsService) -> Self {
        let dialog: Self = glib::Object::new();
        let _ = dialog.imp().service.set(service.clone());
        dialog.setup_font_filter();
        dialog.setup_sections();
        // Önce mevcut değerler, sonra olay bağlama: yükleme değişiklik sayılmasın.
        dialog.load_values();
        dialog.connect_handlers();
        dialog
    }

    fn service(&self) -> &SettingsService {
        self.imp()
            .service
            .get()
            .expect("PreferencesDialog::new servisi ayarlar")
    }

    fn scheme_buttons(&self) -> [gtk::ToggleButton; 3] {
        let imp = self.imp();
        [
            imp.scheme_system.get(),
            imp.scheme_light.get(),
            imp.scheme_dark.get(),
        ]
    }

    fn groups(&self) -> [adw::PreferencesGroup; 4] {
        let imp = self.imp();
        [
            imp.appearance_group.get(),
            imp.terminal_group.get(),
            imp.hosts_group.get(),
            imp.updates_group.get(),
        ]
    }

    /// Sol listedeki bölümler: tıklayınca o bölüme kayar; kaydırınca
    /// görünen bölüm seçilir.
    fn setup_sections(&self) {
        let imp = self.imp();
        imp.version_label
            .set_label(&format!("sshAlperen {}", env!("CARGO_PKG_VERSION")));
        let sections = [
            ("Görünüm", "preferences-desktop-appearance-symbolic"),
            ("Terminal", "utilities-terminal-symbolic"),
            ("Hostlar", "network-server-symbolic"),
            ("Güncellemeler", "software-update-available-symbolic"),
        ];
        for (title, icon) in sections {
            let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row_box.append(&gtk::Image::from_icon_name(icon));
            row_box.append(&gtk::Label::new(Some(title)));
            let row = gtk::ListBoxRow::builder()
                .child(&row_box)
                .css_classes(["nav-row"])
                .build();
            imp.section_list.append(&row);
        }
        imp.section_list
            .select_row(imp.section_list.row_at_index(0).as_ref());
        imp.section_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_, row| dialog.scroll_to_section(row.index())
        ));
        imp.scroller
            .vadjustment()
            .connect_value_changed(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.sync_section()
            ));
    }

    /// Bölümün sayfadaki dikey konumu.
    fn section_y(&self, group: &adw::PreferencesGroup) -> f64 {
        group
            .compute_point(&*self.imp().sections, &gtk::graphene::Point::zero())
            .map_or(0.0, |p| f64::from(p.y()))
    }

    fn scroll_to_section(&self, index: i32) {
        let Some(group) = usize::try_from(index)
            .ok()
            .and_then(|i| self.groups().get(i).cloned())
        else {
            return;
        };
        let imp = self.imp();
        imp.scrolling_to.set(true);
        let adj = imp.scroller.vadjustment();
        let target = (self.section_y(&group) - 8.0).clamp(0.0, adj.upper() - adj.page_size());
        adj.set_value(target);
        imp.scrolling_to.set(false);
    }

    fn sync_section(&self) {
        let imp = self.imp();
        if imp.scrolling_to.get() {
            return;
        }
        let adj = imp.scroller.vadjustment();
        let groups = self.groups();
        // Sonuna gelindiyse son bölüm; yoksa üstü görünür alanın üstünde kalan son bölüm.
        let index = if adj.value() + adj.page_size() >= adj.upper() - 1.0 {
            groups.len() - 1
        } else {
            groups
                .iter()
                .rposition(|g| self.section_y(g) <= adj.value() + 24.0)
                .unwrap_or(0)
        };
        let row = imp
            .section_list
            .row_at_index(i32::try_from(index).unwrap_or(0));
        if imp.section_list.selected_row() != row {
            imp.section_list.select_row(row.as_ref());
        }
    }

    /// Yazı tipi seçicide yalnızca eş aralıklı yazı tipleri listelensin.
    fn setup_font_filter(&self) {
        let filter = gtk::CustomFilter::new(|obj| {
            if let Some(family) = obj.downcast_ref::<pango::FontFamily>() {
                family.is_monospace()
            } else if let Some(face) = obj.downcast_ref::<pango::FontFace>() {
                face.family().is_monospace()
            } else {
                true
            }
        });
        self.imp().font_dialog.set_filter(Some(&filter));
    }

    fn load_values(&self) {
        let imp = self.imp();
        let settings = self.service().get();

        imp.not_persistent_banner
            .set_revealed(!self.service().is_persistent());

        let scheme_index = COLOR_SCHEMES
            .iter()
            .position(|s| *s == settings.appearance.color_scheme)
            .unwrap_or(0);
        if let Some(button) = self.scheme_buttons().get(scheme_index) {
            button.set_active(true);
        }

        let font = settings.terminal.font.as_deref();
        imp.system_font_row.set_active(font.is_none());
        imp.font_button
            .set_font_desc(&pango::FontDescription::from_string(
                font.unwrap_or(DEFAULT_FONT),
            ));
        imp.system_font_row
            .bind_property("active", &*imp.font_row, "sensitive")
            .invert_boolean()
            .sync_create()
            .build();

        imp.scrollback_row
            .set_range(0.0, f64::from(TerminalSettings::MAX_SCROLLBACK));
        imp.scrollback_row
            .set_value(f64::from(settings.terminal.scrollback_lines));

        imp.check_updates_row.set_active(settings.updates.check);
        imp.reachability_row.set_active(settings.hosts.reachability);
    }

    fn connect_handlers(&self) {
        let imp = self.imp();

        for (button, scheme) in self.scheme_buttons().into_iter().zip(COLOR_SCHEMES) {
            button.connect_toggled(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |button| {
                    if button.is_active() {
                        dialog
                            .service()
                            .update(|s| s.appearance.color_scheme = scheme);
                    }
                }
            ));
        }

        imp.system_font_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.store_font()
        ));
        imp.font_button.connect_font_desc_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.store_font()
        ));

        imp.check_updates_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let check = row.is_active();
                dialog.service().update(|s| s.updates.check = check);
            }
        ));

        imp.reachability_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let on = row.is_active();
                dialog.service().update(|s| s.hosts.reachability = on);
            }
        ));

        imp.scrollback_row.connect_value_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                // Aralık zaten 0..=MAX; servis ayrıca sanitize eder.
                let lines = row.value().round().clamp(0.0, f64::from(u32::MAX)) as u32;
                dialog
                    .service()
                    .update(|s| s.terminal.scrollback_lines = lines);
            }
        ));
    }

    /// Anahtar ve yazı tipi seçicinin birleşik durumunu ayara yazar.
    fn store_font(&self) {
        let imp = self.imp();
        let font = if imp.system_font_row.is_active() {
            None
        } else {
            imp.font_button
                .font_desc()
                .map(|desc| desc.to_str().to_string())
        };
        self.service().update(|s| s.terminal.font = font);
    }
}
