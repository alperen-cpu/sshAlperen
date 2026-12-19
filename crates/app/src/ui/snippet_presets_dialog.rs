//! Hazır parçacıklar penceresi (ADR 0015 eki). Düzen
//! `resources/ui/snippet-presets-dialog.ui`.
//!
//! Katalog `domain::snippet_presets`tedir; burada yalnızca seçim yapılır.
//! Kütüphanede zaten bulunan komutlar işaretli ve soluk gösterilir ("eklendi").
//! Seçilenler `SnippetLibrary::add_all` ile eklenir: aynı komut iki kez
//! eklenmez, üst sınır aşılmaz.

use std::cell::{OnceCell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::snippet_presets::{self, Preset};
use gtk::glib;

use crate::model::SnippetService;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/snippet-presets-dialog.ui")]
    pub struct SnippetPresetsDialog {
        #[template_child]
        pub groups_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub add_button: TemplateChild<gtk::Button>,
        pub service: OnceCell<SnippetService>,
        /// Eklenebilir (kütüphanede olmayan) hazır komutların seçim kutuları.
        pub choices: RefCell<Vec<(gtk::CheckButton, &'static Preset)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SnippetPresetsDialog {
        const NAME: &'static str = "SshAlperenSnippetPresetsDialog";
        type Type = super::SnippetPresetsDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SnippetPresetsDialog {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.cancel_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.close();
                }
            ));
            self.add_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.accept()
            ));
        }
    }

    impl WidgetImpl for SnippetPresetsDialog {}
    impl AdwDialogImpl for SnippetPresetsDialog {}
}

glib::wrapper! {
    pub struct SnippetPresetsDialog(ObjectSubclass<imp::SnippetPresetsDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl Default for SnippetPresetsDialog {
    /// Servissiz örnek: yalnızca duman testinde şablonu yüklemek için.
    fn default() -> Self {
        glib::Object::new()
    }
}

impl SnippetPresetsDialog {
    pub fn new(service: &SnippetService) -> Self {
        let dialog = Self::default();
        let _ = dialog.imp().service.set(service.clone());
        let library = service.get();
        for group in snippet_presets::GROUPS {
            dialog
                .imp()
                .groups_box
                .append(&dialog.group(group, &library));
        }
        dialog.sync_add();
        dialog
    }

    /// Bir kategori: başlık, açıklama, "Tümü" düğmesi ve komut satırları.
    fn group(
        &self,
        group: &'static snippet_presets::PresetGroup,
        library: &domain::SnippetLibrary,
    ) -> adw::PreferencesGroup {
        let box_ = adw::PreferencesGroup::builder()
            .title(group.title)
            .description(group.description)
            .build();
        let mut checks = Vec::new();
        for preset in group.presets {
            let added = library.has_command(preset.command);
            let check = gtk::CheckButton::builder()
                .active(added)
                .sensitive(!added)
                .valign(gtk::Align::Center)
                .build();
            // AdwActionRow metni markup olarak işler: komutlardaki `&`, `<` kaçırılır.
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(preset.name))
                .subtitle(glib::markup_escape_text(preset.command))
                .subtitle_lines(1)
                .tooltip_text(preset.command)
                .activatable_widget(&check)
                .sensitive(!added)
                .css_classes(["preset-row"])
                .build();
            row.add_prefix(&check);
            let chip = if added {
                Some(("eklendi", "added-chip"))
            } else if preset.run {
                Some(("hemen çalıştır", "run-chip"))
            } else {
                None
            };
            if let Some((text, class)) = chip {
                row.add_suffix(
                    &gtk::Label::builder()
                        .label(text)
                        .valign(gtk::Align::Center)
                        .css_classes([class])
                        .build(),
                );
            }
            if !added {
                check.connect_toggled(glib::clone!(
                    #[weak(rename_to = dialog)]
                    self,
                    move |_| dialog.sync_add()
                ));
                checks.push(check.clone());
                self.imp().choices.borrow_mut().push((check, preset));
            }
            box_.add(&row);
        }
        let all = gtk::Button::builder()
            .label("Tümü")
            .tooltip_text("Bu kategorinin tümünü seç ya da bırak")
            .valign(gtk::Align::Center)
            .sensitive(!checks.is_empty())
            .css_classes(["flat", "preset-all"])
            .build();
        all.connect_clicked(move |_| {
            // Hepsi seçiliyse bırakır, değilse hepsini seçer.
            let select = !checks.iter().all(|c| c.is_active());
            for check in &checks {
                check.set_active(select);
            }
        });
        box_.set_header_suffix(Some(&all));
        box_
    }

    fn selected(&self) -> Vec<&'static Preset> {
        self.imp()
            .choices
            .borrow()
            .iter()
            .filter(|(check, _)| check.is_active())
            .map(|(_, preset)| *preset)
            .collect()
    }

    fn sync_add(&self) {
        let count = self.selected().len();
        let button = &self.imp().add_button;
        button.set_sensitive(count > 0);
        button.set_label(&if count > 0 {
            format!("Ekle ({count})")
        } else {
            "Ekle".to_owned()
        });
    }

    fn accept(&self) {
        let Some(service) = self.imp().service.get() else {
            return;
        };
        // Katalog testleri her hazır komutun geçerli olduğunu doğrular.
        let drafts: Vec<_> = self
            .selected()
            .into_iter()
            .filter_map(|preset| preset.draft().ok())
            .collect();
        if drafts.is_empty() {
            return;
        }
        service.update(|lib| {
            lib.add_all(drafts);
        });
        self.close();
    }
}
