//! Eşitleme tanıtımı (ADR 0027). Düzen `resources/ui/sync-intro.ui`.
//!
//! Dört adım: ne eşitlenir, Google hesabı, öbür bilgisayarda, klasörü seç.
//! Üstte adımın çizimi, altta noktalar (tıklanınca o adıma geçer) ve
//! İleri/Geri. Pencere kararı kendisi uygulamaz; `connect_choice` ile
//! bildirir: klasör seç, kasaya al, bir daha sorma ya da daha sonra.

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

const STEPS: u32 = 4;
const RESOURCE: &str = "/io/github/alperen_cpu/SshAlperen/illustrations";

/// Kullanıcının seçimi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// "Klasör seç…": eşitlemeyi açma akışı.
    Folder,
    /// Diskteki anahtarları kasaya al.
    AdoptKeys,
    /// "Bir daha sorma".
    Never,
    /// "Daha sonra" ya da pencere kapatıldı.
    Later,
}

type Handler = Box<dyn Fn(Choice)>;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/sync-intro.ui")]
    pub struct SyncIntro {
        #[template_child]
        pub art: TemplateChild<gtk::Picture>,
        #[template_child]
        pub step_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub accounts_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub keys_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub keys_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub adopt_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub never_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub dots_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub secondary_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub primary_button: TemplateChild<gtk::Button>,
        pub step: Cell<u32>,
        pub dots: RefCell<Vec<gtk::Button>>,
        /// Seçim bir kez bildirilir (kapanış "daha sonra" sayılmasın diye).
        pub chosen: Cell<bool>,
        pub on_choice: RefCell<Option<Handler>>,
    }

    impl std::fmt::Debug for SyncIntro {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("SyncIntro")
                .field("step", &self.step.get())
                .finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SyncIntro {
        const NAME: &'static str = "SshAlperenSyncIntro";
        type Type = super::SyncIntro;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SyncIntro {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }

    impl WidgetImpl for SyncIntro {}

    impl AdwDialogImpl for SyncIntro {
        fn closed(&self) {
            // Esc ya da kapatma düğmesi: "daha sonra".
            self.obj().choose(Choice::Later);
            self.parent_closed();
        }
    }
}

glib::wrapper! {
    pub struct SyncIntro(ObjectSubclass<imp::SyncIntro>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl SyncIntro {
    /// `disk_hosts`: diskteki anahtar dosyasını kullanan host sayısı (son
    /// adımda uyarı). `on_choice` bir kez çağrılır; pencere kendini kapatır.
    pub fn new(disk_hosts: usize, on_choice: impl Fn(Choice) + 'static) -> Self {
        let dialog: Self = glib::Object::new();
        let imp = dialog.imp();
        imp.on_choice.replace(Some(Box::new(on_choice)));
        imp.keys_box.set_visible(disk_hosts > 0);
        imp.keys_label.set_markup(&format!(
            "<b>{disk_hosts} host</b> diskteki anahtar dosyasını kullanıyor; dosyalar \
             eşitlenmez. Önce kasaya al."
        ));
        dialog
    }

    fn setup(&self) {
        let imp = self.imp();
        for i in 0..STEPS {
            let dot = gtk::Button::builder()
                .css_classes(["sync-dot"])
                .tooltip_text(format!("Adım {}", i + 1))
                .build();
            dot.update_property(&[gtk::accessible::Property::Label(&format!("Adım {}", i + 1))]);
            dot.connect_clicked(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.show_step(i)
            ));
            imp.dots_box.append(&dot);
            imp.dots.borrow_mut().push(dot);
        }
        imp.primary_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let step = dialog.imp().step.get();
                if step + 1 < STEPS {
                    dialog.show_step(step + 1);
                } else {
                    dialog.finish(Choice::Folder);
                }
            }
        ));
        imp.secondary_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| match dialog.imp().step.get() {
                0 => dialog.finish(Choice::Later),
                step => dialog.show_step(step - 1),
            }
        ));
        imp.never_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.finish(Choice::Never)
        ));
        imp.adopt_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.finish(Choice::AdoptKeys)
        ));
        match online_accounts() {
            Some(app) => {
                imp.accounts_button.connect_clicked(move |_| {
                    if let Err(e) = app.launch(&[], gtk::gio::AppLaunchContext::NONE) {
                        tracing::warn!("Çevrim İçi Hesaplar açılamadı: {e}");
                    }
                });
            }
            None => imp.accounts_button.set_visible(false),
        }
        adw::StyleManager::default().connect_dark_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.show_art()
        ));
        self.show_step(0);
    }

    fn show_step(&self, step: u32) {
        let imp = self.imp();
        let step = step.min(STEPS - 1);
        imp.step.set(step);
        imp.stack.set_visible_child_name(&step.to_string());
        self.show_art();
        imp.step_label
            .set_label(&format!("ADIM {} / {STEPS}", step + 1));
        for (i, dot) in imp.dots.borrow().iter().enumerate() {
            if u32::try_from(i).ok() == Some(step) {
                dot.add_css_class("current");
            } else {
                dot.remove_css_class("current");
            }
        }
        imp.secondary_button
            .set_label(if step == 0 { "Daha sonra" } else { "Geri" });
        imp.primary_button.set_label(if step + 1 == STEPS {
            "Klasör seç…"
        } else {
            "İleri"
        });
    }

    /// Adımın çizimi; koyu temada koyu sürümü.
    fn show_art(&self) {
        let imp = self.imp();
        let dark = if adw::StyleManager::default().is_dark() {
            "-dark"
        } else {
            ""
        };
        imp.art.set_resource(Some(&format!(
            "{RESOURCE}/sync-intro-{}{dark}.svg",
            imp.step.get() + 1
        )));
    }

    fn choose(&self, choice: Choice) {
        let imp = self.imp();
        if imp.chosen.replace(true) {
            return;
        }
        if let Some(f) = imp.on_choice.take() {
            f(choice);
        }
    }

    fn finish(&self, choice: Choice) {
        self.choose(choice);
        self.close();
    }

    /// Ekran görüntüsü için belirli adımı gösterir.
    pub(crate) fn show_sample_step(&self, step: u32) {
        self.show_step(step);
    }
}

/// GNOME Ayarlar'ın Çevrim İçi Hesaplar bölümü (kuruluysa).
fn online_accounts() -> Option<gtk::gio::AppInfo> {
    gtk::gio::AppInfo::all()
        .into_iter()
        .find(|a| a.id().as_deref() == Some("gnome-online-accounts-panel.desktop"))
}
