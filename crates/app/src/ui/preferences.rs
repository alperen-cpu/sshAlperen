//! Tercihler penceresi. Düzen `resources/ui/preferences.ui` içindedir.
//!
//! Pencere ayarları kendisi tutmaz: açılışta `SettingsService`ten okur, her
//! değişikliği hemen `update()` ile servise iletir. Uygulama ve kayıt servisin işidir.

use std::cell::OnceCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::settings::{ColorScheme, TerminalSettings};
use gtk::{glib, pango};

use crate::model::SettingsService;

/// Renk şeması satırındaki seçeneklerin sırası (`preferences.ui` ile aynı).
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
        pub color_scheme_row: TemplateChild<adw::ComboRow>,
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
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreferencesDialog {
        const NAME: &'static str = "SshAlperenPreferencesDialog";
        type Type = super::PreferencesDialog;
        type ParentType = adw::PreferencesDialog;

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
    impl PreferencesDialogImpl for PreferencesDialog {}
}

glib::wrapper! {
    pub struct PreferencesDialog(ObjectSubclass<imp::PreferencesDialog>)
        @extends adw::PreferencesDialog, adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PreferencesDialog {
    pub fn new(service: &SettingsService) -> Self {
        let dialog: Self = glib::Object::new();
        let _ = dialog.imp().service.set(service.clone());
        dialog.setup_font_filter();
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
        imp.color_scheme_row
            .set_selected(u32::try_from(scheme_index).unwrap_or(0));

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

        imp.color_scheme_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let index = usize::try_from(row.selected()).unwrap_or(0);
                if let Some(&scheme) = COLOR_SCHEMES.get(index) {
                    dialog
                        .service()
                        .update(|s| s.appearance.color_scheme = scheme);
                }
            }
        ));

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
