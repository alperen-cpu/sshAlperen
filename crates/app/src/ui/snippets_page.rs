//! Komut parçacıkları sayfası (ADR 0015). Düzen `resources/ui/snippets-page.ui`.
//!
//! Hostlar sekmesinde kenar çubuğundan açılır: solda liste, düzenleme sağdan
//! açılan panelde (ad, komut, "hemen çalıştır"). Girdi `domain::SnippetDraft`ten
//! geçmeden kaydedilmez (kaçış dizisi, NUL vb. reddedilir). Parçacık terminale
//! buradan gönderilmez; bu iş başlıktaki parçacık menüsünündür.

use std::cell::{Cell, OnceCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::SnippetDraft;
use gtk::glib;

use super::dialogs;
use crate::model::SnippetService;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/snippets-page.ui")]
    pub struct SnippetsPage {
        #[template_child]
        pub editor_split: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub add_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub list_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub edit_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub close_button: TemplateChild<gtk::Button>,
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
        #[template_child]
        pub danger_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub delete_row: TemplateChild<adw::ButtonRow>,
        pub service: OnceCell<SnippetService>,
        /// Düzenlenen parçacık (`0`: yeni).
        pub editing: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SnippetsPage {
        const NAME: &'static str = "SshAlperenSnippetsPage";
        type Type = super::SnippetsPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SnippetsPage {}
    impl WidgetImpl for SnippetsPage {}
    impl BinImpl for SnippetsPage {}
}

glib::wrapper! {
    pub struct SnippetsPage(ObjectSubclass<imp::SnippetsPage>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for SnippetsPage {
    /// Servissiz örnek: yalnızca duman testinde şablonu yüklemek için.
    fn default() -> Self {
        glib::Object::new()
    }
}

impl SnippetsPage {
    pub fn new(service: &SnippetService) -> Self {
        let page = Self::default();
        let imp = page.imp();
        let _ = imp.service.set(service.clone());
        imp.add_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| page.edit(0)
        ));
        imp.save_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| page.save()
        ));
        imp.close_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| page.close_editor()
        ));
        imp.delete_row.connect_activated(glib::clone!(
            #[weak]
            page,
            move |_| page.ask_delete()
        ));
        imp.name_row.connect_entry_activated(glib::clone!(
            #[weak]
            page,
            move |_| {
                page.imp().command_text.grab_focus();
            }
        ));
        // Esc paneli kapatır.
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            page,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape && page.imp().editor_split.shows_sidebar() {
                    page.close_editor();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        page.add_controller(keys);
        service.connect_changed(glib::clone!(
            #[weak]
            page,
            move |_| page.rebuild()
        ));
        page.rebuild();
        page
    }

    fn service(&self) -> &SnippetService {
        self.imp().service.get().expect("new() servisi ayarlar")
    }

    /// Kenar çubuğundaki sayı için.
    pub fn count(&self) -> usize {
        self.imp()
            .service
            .get()
            .map_or(0, |s| s.get().snippets().len())
    }

    fn rebuild(&self) {
        let imp = self.imp();
        imp.list.remove_all();
        let snippets = self.service().get().snippets().to_vec();
        imp.count_label.set_label(&format!(
            "{} parçacık · terminalde Ctrl+Shift+S ile",
            snippets.len()
        ));
        imp.list_stack
            .set_visible_child_name(if snippets.is_empty() { "empty" } else { "list" });
        for snippet in snippets {
            let first_line = snippet.command().lines().next().unwrap_or_default();
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(snippet.name()))
                .subtitle(glib::markup_escape_text(first_line))
                .subtitle_lines(1)
                .activatable(true)
                .tooltip_text(snippet.command())
                .css_classes(["snippet-row"])
                .build();
            let icon = gtk::Label::builder()
                .label(">_")
                .valign(gtk::Align::Center)
                .css_classes(["snippet-icon"])
                .build();
            row.add_prefix(&icon);
            if snippet.runs() {
                row.add_suffix(
                    &gtk::Label::builder()
                        .label("hemen çalıştır")
                        .valign(gtk::Align::Center)
                        .tooltip_text("Hemen çalıştırır (sonuna Enter)")
                        .css_classes(["tag-chip", "group-chip"])
                        .build(),
                );
            }
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let id = snippet.id();
            row.connect_activated(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_| page.edit(id)
            ));
            imp.list.append(&row);
        }
    }

    /// Düzenleme panelini açar (`0`: yeni parçacık).
    pub fn edit(&self, id: u32) {
        let imp = self.imp();
        imp.editing.set(id);
        let snippet = self.service().get().get(id).cloned();
        imp.edit_title.set_title(if snippet.is_some() {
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
        imp.danger_group.set_visible(snippet.is_some());
        imp.error_label.set_visible(false);
        imp.editor_split.set_show_sidebar(true);
        imp.name_row.grab_focus();
    }

    fn close_editor(&self) {
        self.imp().editor_split.set_show_sidebar(false);
    }

    fn show_error(&self, text: &str) {
        let label = &self.imp().error_label;
        label.set_label(text);
        label.set_visible(true);
    }

    fn save(&self) {
        let imp = self.imp();
        let buffer = imp.command_text.buffer();
        let command = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        let draft = match SnippetDraft::new(&imp.name_row.text(), &command, imp.run_row.is_active())
        {
            Ok(draft) => draft,
            Err(e) => {
                self.show_error(&format!("Kaydedilemedi: {e}"));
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
            self.show_error(&format!(
                "En çok {} parçacık saklanabilir.",
                domain::snippet::MAX_SNIPPETS
            ));
            return;
        }
        self.close_editor();
    }

    fn ask_delete(&self) {
        let id = self.imp().editing.get();
        let Some(snippet) = self.service().get().get(id).cloned() else {
            return;
        };
        dialogs::confirm(
            self,
            "Parçacık silinsin mi?",
            &format!("“{}” silinecek.", snippet.name()),
            "Sil",
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || {
                    page.service().update(|lib| lib.remove(id));
                    page.close_editor();
                }
            ),
        );
    }
}
