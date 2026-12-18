//! Başlık çubuğunun altındaki güncelleme şeridi (ADR 0012). Düzen
//! `resources/ui/update-banner.ui`.
//!
//! `AdwBanner` kullanılmaz: tasarımdaki bağlantı + düğme + kapat düzenini,
//! ilerleme çubuğunu ve kırmızı hata durumunu veremez; kapalıyken de yer
//! kaplar. Şerit yalnızca gösterir; ne yapılacağına pencere karar verir
//! (`action` ve `page` sinyalleri).

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/update-banner.ui")]
    pub struct UpdateBanner {
        #[template_child]
        pub strip: TemplateChild<gtk::Box>,
        #[template_child]
        pub icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub title: TemplateChild<gtk::Label>,
        #[template_child]
        pub progress: TemplateChild<gtk::ProgressBar>,
        #[template_child]
        pub page_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub action_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub close_button: TemplateChild<gtk::Button>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for UpdateBanner {
        const NAME: &'static str = "SshAlperenUpdateBanner";
        type Type = super::UpdateBanner;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for UpdateBanner {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
                std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    glib::subclass::Signal::builder("action").build(),
                    glib::subclass::Signal::builder("page").build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.action_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.emit_by_name::<()>("action", &[])
            ));
            self.page_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.emit_by_name::<()>("page", &[])
            ));
            self.close_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.set_visible(false)
            ));
        }
    }
    impl WidgetImpl for UpdateBanner {}
    impl BinImpl for UpdateBanner {}
}

glib::wrapper! {
    pub struct UpdateBanner(ObjectSubclass<imp::UpdateBanner>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl UpdateBanner {
    /// Yeni sürüm var. `can_install`: bu kurulum kendiliğinden
    /// güncellenebilir; değilse yalnızca sürüm sayfası sunulur.
    pub fn show_available(&self, version: &str, current: &str, can_install: bool) {
        let title = format!(
            "<b>sshAlperen {} çıktı</b> (bu sürüm {}). İmzası doğrulanmadan hiçbir şey kurulmaz.",
            glib::markup_escape_text(version),
            glib::markup_escape_text(current),
        );
        self.set_state(&title, true, None, can_install.then_some("Güncelle"));
        self.imp().page_button.set_visible(true);
    }

    /// İndirme ya da kurulum sürüyor; `fraction` biliniyorsa çubuk gösterilir.
    pub fn show_progress(&self, text: &str, fraction: Option<f64>) {
        self.set_state(&glib::markup_escape_text(text), false, fraction, None);
    }

    /// Kuruldu; yeniden başlatma düğmesiyle.
    pub fn show_done(&self, text: &str) {
        self.set_state(
            &glib::markup_escape_text(text),
            false,
            None,
            Some("Yeniden başlat"),
        );
    }

    /// Güncelleme başarısız (kırmızı şerit; kapatılabilir).
    pub fn show_error(&self, text: &str) {
        self.set_state(&glib::markup_escape_text(text), false, None, None);
        let imp = self.imp();
        imp.strip.add_css_class("error");
        imp.close_button.set_visible(true);
    }

    fn set_state(&self, markup: &str, icon: bool, fraction: Option<f64>, action: Option<&str>) {
        let imp = self.imp();
        imp.strip.remove_css_class("error");
        imp.icon.set_visible(icon);
        imp.title.set_markup(markup);
        imp.progress.set_visible(fraction.is_some());
        imp.progress.set_fraction(fraction.unwrap_or(0.0));
        imp.page_button.set_visible(false);
        imp.action_button.set_visible(action.is_some());
        imp.action_button.set_label(action.unwrap_or_default());
        imp.close_button.set_visible(icon);
        self.set_visible(true);
    }

    pub fn connect_action<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("action", false, glib::closure_local!(move |s: &Self| f(s)))
    }

    pub fn connect_page<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("page", false, glib::closure_local!(move |s: &Self| f(s)))
    }
}
