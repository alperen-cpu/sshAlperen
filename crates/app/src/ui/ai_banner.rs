//! Yapay zekâ şeridi (ADR 0029). Düzen `resources/ui/ai-banner.ui`.
//! Yalnızca gösterir; "Durdur"un ne yapacağına pencere karar verir (`stop`).

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

use crate::model::ai_service::Status;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/ai-banner.ui")]
    pub struct AiBanner {
        #[template_child]
        pub title: TemplateChild<gtk::Label>,
        #[template_child]
        pub stop_button: TemplateChild<gtk::Button>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AiBanner {
        const NAME: &'static str = "SshAlperenAiBanner";
        type Type = super::AiBanner;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for AiBanner {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
                std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| vec![glib::subclass::Signal::builder("stop").build()])
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.stop_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.emit_by_name::<()>("stop", &[])
            ));
        }
    }
    impl WidgetImpl for AiBanner {}
    impl BinImpl for AiBanner {}
}

glib::wrapper! {
    pub struct AiBanner(ObjectSubclass<imp::AiBanner>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl AiBanner {
    /// Çalışan komut ya da süreli izin yoksa şerit gizlenir.
    pub fn show_status(&self, status: &Status) {
        let mut parts = Vec::new();
        if !status.running.is_empty() {
            parts.push(format!(
                "Yapay zekâ komut çalıştırıyor: {}",
                status.running.join(", ")
            ));
        }
        if !status.grants.is_empty() {
            let hosts: Vec<String> = status
                .grants
                .iter()
                .map(|(host, minutes)| format!("{host} ({})", domain::ai::remaining(*minutes)))
                .collect();
            parts.push(format!("Yapay zekânın süreli izni: {}", hosts.join(", ")));
        }
        self.imp().title.set_label(&parts.join("  ·  "));
        self.set_visible(!parts.is_empty());
    }

    pub fn connect_stop<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("stop", false, glib::closure_local!(move |s: &Self| f(s)))
    }
}
