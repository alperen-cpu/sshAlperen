//! Soru ve onay penceresi. Düzen `resources/ui/confirm-dialog.ui`.
//!
//! `AdwAlertDialog` yerine: tasarımda başlık solda renkli simge kutusuyla,
//! metin sola dayalı, alanlar ayrı kutular ve düğmeler eşit genişlikte yan
//! yanadır (tuvaldeki "Diyaloglar"). Kullanım `AdwAlertDialog`a benzer:
//! yanıtlar eklenir, `connect_response` ya da `choose` ile sonuç alınır.

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use gtk::glib::subclass::Signal;

/// Simge kutusunun rengi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Sarı (kasa kilidi).
    Warn,
    /// Yeşil (oluşturma, güncelleme).
    Accent,
    /// Gri (düzenleme, genel soru).
    Neutral,
    /// Mavi (sunucu kimliği).
    Info,
    /// Mor (anahtar).
    Key,
    /// Kırmızı (kapatma, silme).
    Danger,
}

impl Tone {
    fn class(self) -> &'static str {
        match self {
            Tone::Warn => "tone-warn",
            Tone::Accent => "tone-accent",
            Tone::Neutral => "tone-neutral",
            Tone::Info => "tone-info",
            Tone::Key => "tone-key",
            Tone::Danger => "tone-danger",
        }
    }
}

/// Düğmenin görünümü.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Plain,
    /// Yeşil, önerilen.
    Primary,
    /// Kırmızı, geri alınamaz.
    Danger,
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/confirm-dialog.ui")]
    pub struct ConfirmDialog {
        #[template_child]
        pub icon_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub heading_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub body_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub extra_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub error_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub after_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub note_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub buttons_box: TemplateChild<gtk::Box>,
        pub buttons: RefCell<Vec<(String, gtk::Button)>>,
        /// Esc ya da dışarı tıklamada verilen yanıt.
        pub close_response: RefCell<String>,
        /// Yanıt bir kez verilir (düğme + kapanış iki kez saymasın).
        pub answered: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConfirmDialog {
        const NAME: &'static str = "SshAlperenConfirmDialog";
        type Type = super::ConfirmDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ConfirmDialog {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("response")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.close_response.replace("cancel".into());
            let obj = self.obj();
            obj.connect_closed(|dialog| {
                let response = dialog.imp().close_response.borrow().clone();
                dialog.respond(&response);
            });
        }
    }

    impl WidgetImpl for ConfirmDialog {}
    impl AdwDialogImpl for ConfirmDialog {}
}

glib::wrapper! {
    pub struct ConfirmDialog(ObjectSubclass<imp::ConfirmDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl Default for ConfirmDialog {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ConfirmDialog {
    /// `icon`: simge kutusundaki karakter; boşsa kutu gösterilmez.
    pub fn new(icon: &str, tone: Tone, heading: &str, body: &str) -> Self {
        let dialog = Self::default();
        let imp = dialog.imp();
        dialog.set_title(heading);
        imp.icon_label.set_label(icon);
        imp.icon_label.set_visible(!icon.is_empty());
        imp.icon_label.add_css_class(tone.class());
        imp.heading_label.set_label(heading);
        dialog.set_body(body);
        dialog
    }

    pub fn set_body(&self, body: &str) {
        let label = &self.imp().body_label;
        label.set_label(body);
        label.set_visible(!body.is_empty());
    }

    /// Açıklamanın altına (hata satırından önce) eklenir.
    pub fn add_extra(&self, widget: &impl IsA<gtk::Widget>) {
        let imp = self.imp();
        imp.extra_box.append(widget);
        imp.extra_box.set_visible(true);
    }

    /// Hata satırının altına eklenir (ör. "hatırla" anahtarı).
    pub fn add_after(&self, widget: &impl IsA<gtk::Widget>) {
        let imp = self.imp();
        imp.after_box.append(widget);
        imp.after_box.set_visible(true);
    }

    /// Kırmızı hata satırı; `None` gizler.
    pub fn set_error(&self, error: Option<&str>) {
        let label = &self.imp().error_label;
        label.set_label(error.unwrap_or_default());
        label.set_visible(error.is_some_and(|e| !e.is_empty()));
    }

    /// Düğmelerin üstünde küçük gri not.
    pub fn set_note(&self, note: &str) {
        let label = &self.imp().note_label;
        label.set_label(note);
        label.set_visible(!note.is_empty());
    }

    /// Düğme ekler (soldan sağa). Önerilen (yeşil) düğme Enter'ın
    /// varsayılanıdır; kırmızı düğme yanlışlıkla Enter'la seçilmesin diye
    /// değildir (gerekirse `set_default_response`).
    pub fn add_response(&self, id: &str, label: &str, look: Look) {
        let imp = self.imp();
        let button = gtk::Button::builder()
            .label(label)
            .css_classes(["dialog-button"])
            .build();
        match look {
            Look::Plain => {}
            Look::Primary => button.add_css_class("primary"),
            Look::Danger => button.add_css_class("danger"),
        }
        let response = id.to_string();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                dialog.respond(&response);
                dialog.close();
            }
        ));
        imp.buttons_box.append(&button);
        if look == Look::Primary {
            self.set_default_widget(Some(&button));
        }
        imp.buttons.borrow_mut().push((id.to_string(), button));
    }

    pub fn set_default_response(&self, id: &str) {
        if let Some((_, button)) = self.imp().buttons.borrow().iter().find(|(i, _)| i == id) {
            self.set_default_widget(Some(button));
        }
    }

    /// Klavye odağını bu düğmeye verir.
    pub fn focus_response(&self, id: &str) {
        if let Some((_, button)) = self.imp().buttons.borrow().iter().find(|(i, _)| i == id) {
            self.set_focus(Some(button));
        }
    }

    pub fn set_response_enabled(&self, id: &str, enabled: bool) {
        if let Some((_, button)) = self.imp().buttons.borrow().iter().find(|(i, _)| i == id) {
            button.set_sensitive(enabled);
        }
    }

    pub fn set_response_label(&self, id: &str, label: &str) {
        if let Some((_, button)) = self.imp().buttons.borrow().iter().find(|(i, _)| i == id) {
            button.set_label(label);
        }
    }

    /// Esc ya da kapatmada verilecek yanıt (varsayılan "cancel").
    pub fn set_close_response(&self, id: &str) {
        self.imp().close_response.replace(id.to_string());
    }

    pub fn connect_response<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("response", false, move |args| {
            let dialog = args[0].get::<Self>().ok()?;
            let response = args[1].get::<String>().ok()?;
            f(&dialog, &response);
            None
        })
    }

    /// Gösterir ve yanıtı bekler.
    pub async fn choose(&self, parent: &impl IsA<gtk::Widget>) -> String {
        let (sender, receiver) = futures_channel::oneshot::channel();
        let sender = RefCell::new(Some(sender));
        let handler = self.connect_response(move |_, response| {
            if let Some(sender) = sender.take() {
                let _ = sender.send(response.to_string());
            }
        });
        self.present(Some(parent));
        let response = receiver.await.unwrap_or_else(|_| "cancel".into());
        self.disconnect(handler);
        response
    }

    fn respond(&self, response: &str) {
        if self.imp().answered.replace(true) {
            return;
        }
        self.emit_by_name::<()>("response", &[&response.to_string()]);
    }
}
