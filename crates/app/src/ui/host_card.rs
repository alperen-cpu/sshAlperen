//! Host ızgarasındaki kart. Düzen `resources/ui/host-card.ui` içindedir.
//! Kartlar ızgara kaydırıldıkça yeniden kullanılır; içerik `bind` ile değişir.

use adw::subclass::prelude::*;
use domain::HostEntry;
use gtk::glib;
use gtk::prelude::*;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/host-card.ui")]
    pub struct HostCard {
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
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

    impl ObjectImpl for HostCard {}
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
    pub fn bind(&self, entry: &HostEntry) {
        let imp = self.imp();
        let subtitle = entry.subtitle();
        // Etiketler düz metin gösterir (markup kapalı); config'teki değerler yorumlanmaz.
        imp.title_label.set_label(entry.alias.as_str());
        imp.subtitle_label.set_label(&subtitle);
        self.set_tooltip_text(Some(&format!("{}\n{subtitle}", entry.alias)));
    }
}
