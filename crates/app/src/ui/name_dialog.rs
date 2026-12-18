//! Ad sorma penceresi. Düzen `resources/ui/name-dialog.ui`.
//!
//! `AdwAlertDialog` kullanılmaz: tasarımda başlık sola dayalı, açıklama giriş
//! alanının altında ve düğmeler eşit genişlikte yan yanadır.

use std::cell::RefCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

type Validator = Box<dyn Fn(&str) -> bool>;
type Handler = Box<dyn Fn(String)>;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/name-dialog.ui")]
    pub struct NameDialog {
        #[template_child]
        pub heading_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub body_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub ok_button: TemplateChild<gtk::Button>,
        pub valid: RefCell<Option<Validator>>,
        pub on_ok: RefCell<Option<Handler>>,
    }

    impl std::fmt::Debug for NameDialog {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("NameDialog").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for NameDialog {
        const NAME: &'static str = "SshAlperenNameDialog";
        type Type = super::NameDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for NameDialog {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.entry.connect_changed(glib::clone!(
                #[weak]
                obj,
                move |_| obj.sync_ok()
            ));
            self.cancel_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.close();
                }
            ));
            self.ok_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.accept()
            ));
        }
    }

    impl WidgetImpl for NameDialog {}
    impl AdwDialogImpl for NameDialog {}
}

glib::wrapper! {
    pub struct NameDialog(ObjectSubclass<imp::NameDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl Default for NameDialog {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl NameDialog {
    /// `valid` girilen metin için onay düğmesini açar/kapar; onaylanınca
    /// `on_ok` metinle çağrılır. `body` boşsa açıklama gösterilmez.
    pub fn new(
        heading: &str,
        body: &str,
        ok_label: &str,
        initial: &str,
        valid: impl Fn(&str) -> bool + 'static,
        on_ok: impl Fn(String) + 'static,
    ) -> Self {
        let dialog = Self::default();
        let imp = dialog.imp();
        dialog.set_title(heading);
        imp.heading_label.set_label(heading);
        imp.body_label.set_label(body);
        imp.body_label.set_visible(!body.is_empty());
        imp.ok_button.set_label(ok_label);
        imp.valid.replace(Some(Box::new(valid)));
        imp.on_ok.replace(Some(Box::new(on_ok)));
        imp.entry.set_text(initial);
        dialog.sync_ok();
        dialog
    }

    fn is_valid(&self) -> bool {
        let text = self.imp().entry.text();
        self.imp().valid.borrow().as_ref().is_some_and(|v| v(&text))
    }

    fn sync_ok(&self) {
        self.imp().ok_button.set_sensitive(self.is_valid());
    }

    fn accept(&self) {
        if !self.is_valid() {
            return;
        }
        let text = self.imp().entry.text().to_string();
        if let Some(on_ok) = self.imp().on_ok.borrow().as_ref() {
            on_ok(text);
        }
        self.close();
    }
}
