//! Komut parçacıklarını yönetme penceresi (ADR 0015). Düzen
//! `resources/ui/snippets-dialog.ui`.
//!
//! Liste sayfası: parçacıklar, düzenle ve sil. Düzenleme sayfası: ad, komut,
//! "hemen çalıştır". Girdi `domain::SnippetDraft`ten geçmeden kaydedilmez
//! (kaçış dizisi, NUL vb. reddedilir). Parçacık terminale bu pencereden
//! gönderilmez; bu iş başlıktaki parçacık menüsünündür.

use std::cell::{Cell, OnceCell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::SnippetDraft;
use gtk::glib;

use super::dialogs;
use crate::model::SnippetService;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/snippets-dialog.ui")]
    pub struct SnippetsDialog {
        #[template_child]
        pub nav: TemplateChild<adw::NavigationView>,
        #[template_child]
        pub add_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub empty_add_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub list_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub list_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub edit_page: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub name_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub run_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub command_text: TemplateChild<gtk::TextView>,
        #[template_child]
        pub error_label: TemplateChild<gtk::Label>,
        pub service: OnceCell<SnippetService>,
        /// Liste gruptaki satırlar (yeniden kurarken kaldırmak için).
        pub rows: RefCell<Vec<adw::ActionRow>>,
        /// Düzenlenen parçacık (`0`: yeni).
        pub editing: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SnippetsDialog {
        const NAME: &'static str = "SshAlperenSnippetsDialog";
        type Type = super::SnippetsDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SnippetsDialog {}
    impl WidgetImpl for SnippetsDialog {}
    impl AdwDialogImpl for SnippetsDialog {}
}

glib::wrapper! {
    pub struct SnippetsDialog(ObjectSubclass<imp::SnippetsDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl SnippetsDialog {
    pub fn new(service: &SnippetService) -> Self {
        let dialog: Self = glib::Object::new();
        let imp = dialog.imp();
        let _ = imp.service.set(service.clone());
        for button in [&*imp.add_button, &*imp.empty_add_button] {
            button.connect_clicked(glib::clone!(
                #[weak]
                dialog,
                move |_| dialog.edit(0)
            ));
        }
        imp.save_button.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| dialog.save()
        ));
        imp.name_row.connect_entry_activated(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                dialog.imp().command_text.grab_focus();
            }
        ));
        service.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |_| dialog.rebuild()
        ));
        dialog.rebuild();
        dialog
    }

    fn service(&self) -> &SnippetService {
        self.imp().service.get().expect("new() servisi ayarlar")
    }

    fn rebuild(&self) {
        let imp = self.imp();
        for row in imp.rows.take() {
            imp.list_group.remove(&row);
        }
        let snippets = self.service().get().snippets();
        imp.list_stack
            .set_visible_child_name(if snippets.is_empty() { "empty" } else { "list" });
        let mut rows = Vec::new();
        for snippet in snippets {
            let first_line = snippet.command().lines().next().unwrap_or_default();
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(snippet.name()))
                .subtitle(glib::markup_escape_text(first_line))
                .subtitle_lines(1)
                .activatable(true)
                .tooltip_text(snippet.command())
                .build();
            row.add_css_class("snippet-row");
            if snippet.runs() {
                let run = gtk::Image::from_icon_name("media-playback-start-symbolic");
                run.set_tooltip_text(Some("Hemen çalıştırır (sonuna Enter)"));
                run.add_css_class("dim-label");
                row.add_suffix(&run);
            }
            let delete = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text("Sil")
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            let id = snippet.id();
            let name = snippet.name().to_string();
            delete.connect_clicked(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.ask_delete(id, &name)
            ));
            row.add_suffix(&delete);
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            row.connect_activated(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.edit(id)
            ));
            imp.list_group.add(&row);
            rows.push(row);
        }
        imp.rows.replace(rows);
    }

    /// Düzenleme sayfasını açar (`0`: yeni parçacık).
    fn edit(&self, id: u32) {
        let imp = self.imp();
        imp.editing.set(id);
        let snippet = self.service().get().get(id).cloned();
        imp.edit_page.set_title(if snippet.is_some() {
            "Parçacığı düzenle"
        } else {
            "Yeni parçacık"
        });
        imp.name_row
            .set_text(snippet.as_ref().map_or("", |s| s.name()));
        imp.command_text
            .buffer()
            .set_text(snippet.as_ref().map_or("", |s| s.command()));
        imp.run_row
            .set_active(snippet.as_ref().is_some_and(|s| s.runs()));
        imp.error_label.set_visible(false);
        imp.nav.push_by_tag("edit");
        imp.name_row.grab_focus();
    }

    fn save(&self) {
        let imp = self.imp();
        let buffer = imp.command_text.buffer();
        let command = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        let draft = match SnippetDraft::new(&imp.name_row.text(), &command, imp.run_row.is_active())
        {
            Ok(draft) => draft,
            Err(e) => {
                imp.error_label.set_label(&format!("Kaydedilemedi: {e}"));
                imp.error_label.set_visible(true);
                return;
            }
        };
        let id = imp.editing.get();
        let mut full = false;
        self.service().update(|lib| {
            if id == 0 {
                full = lib.add(draft).is_none();
            } else {
                lib.update(id, draft);
            }
        });
        if full {
            imp.error_label.set_label(&format!(
                "En çok {} parçacık saklanabilir.",
                domain::snippet::MAX_SNIPPETS
            ));
            imp.error_label.set_visible(true);
            return;
        }
        imp.nav.pop();
    }

    fn ask_delete(&self, id: u32, name: &str) {
        dialogs::confirm(
            self,
            "Parçacık silinsin mi?",
            &format!("“{name}” silinecek."),
            "Sil",
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move || dialog.service().update(|lib| lib.remove(id))
            ),
        );
    }
}
