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
use gtk::{gio, glib};

use super::dialogs;
use super::host_card::action_item;
use super::menus::{self, label};
use super::snippet_presets_dialog::SnippetPresetsDialog;
use crate::model::SnippetService;

const EDIT: &str = "snippets.edit";
const DELETE: &str = "snippets.delete";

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
        pub add_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub list_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub edit_title: TemplateChild<gtk::Label>,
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
        pub delete_button: TemplateChild<gtk::Button>,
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
            // Satırdaki ⋯ menüsü: hedef parçacığın kimliği.
            klass.install_action(super::EDIT, Some(glib::VariantTy::UINT32), |page, _, v| {
                if let Some(id) = v.and_then(|v| v.get::<u32>()) {
                    page.edit(id);
                }
            });
            // "+ Yeni parçacık ▾" menüsü ve boş durum düğmesi.
            klass.install_action("snippets.new", None, |page, _, _| page.edit(0));
            klass.install_action("snippets.presets", None, |page, _, _| {
                page.open_presets();
            });
            klass.install_action(
                super::DELETE,
                Some(glib::VariantTy::UINT32),
                |page, _, v| {
                    if let Some(id) = v.and_then(|v| v.get::<u32>()) {
                        page.ask_delete(id);
                    }
                },
            );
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
        menus::style_button(&imp.add_menu_button);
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
        imp.delete_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| page.ask_delete(page.imp().editing.get())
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

    /// Hazır parçacıklar penceresi; seçilenler kütüphaneye eklenir.
    fn open_presets(&self) {
        let Some(service) = self.imp().service.get() else {
            return;
        };
        SnippetPresetsDialog::new(service).present(Some(self));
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
            imp.list.append(&self.row(&snippet));
        }
        self.mark_editing();
    }

    /// Tuvaldeki satır: ⟩_ kutucuğu, kalın ad, tek satır komut, "hemen
    /// çalıştır" çipi ve ⋯ menüsü (Düzenle…, Sil…).
    fn row(&self, snippet: &domain::Snippet) -> gtk::ListBoxRow {
        let id = snippet.id();
        let first_line = snippet.command().lines().next().unwrap_or_default();
        let content = gtk::Box::builder().spacing(12).build();
        content.append(
            &gtk::Label::builder()
                .label("⟩_")
                .valign(gtk::Align::Center)
                .css_classes(["snippet-icon"])
                .build(),
        );
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        text.append(
            &gtk::Label::builder()
                .label(snippet.name())
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["snippet-name"])
                .build(),
        );
        text.append(
            &gtk::Label::builder()
                .label(first_line)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["snippet-command"])
                .build(),
        );
        content.append(&text);
        if snippet.runs() {
            content.append(
                &gtk::Label::builder()
                    .label("hemen çalıştır")
                    .valign(gtk::Align::Center)
                    .tooltip_text("Hemen çalıştırır (sonuna Enter)")
                    .css_classes(["run-chip"])
                    .build(),
            );
        }
        let target = id.to_variant();
        let menu = gio::Menu::new();
        let main = gio::Menu::new();
        main.append_item(&action_item(&label("✎", "Düzenle…"), EDIT, &target));
        menu.append_section(None, &main);
        let danger = gio::Menu::new();
        danger.append_item(&action_item(&label("✕", "Sil…"), DELETE, &target));
        menu.append_section(None, &danger);
        menus::tag(&menu, &[menus::DANGER_LAST]);
        let more = gtk::MenuButton::builder()
            // Etiket alt bileşen olarak: `label` GTK'nın açılır okunu da ekler.
            .child(&gtk::Label::new(Some("⋯")))
            .valign(gtk::Align::Center)
            .tooltip_text("Diğer")
            .menu_model(&menu)
            .css_classes(["card-icon", "row-more"])
            .build();
        menus::style_button(&more);
        content.append(&more);
        let row = gtk::ListBoxRow::builder()
            .child(&content)
            .activatable(true)
            .tooltip_text(snippet.command())
            .css_classes(["snippet-row"])
            .build();
        // Satırın kimliği: düzenlenen satır vurgulanır.
        row.set_widget_name(&format!("snippet-{id}"));
        row.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.edit(id)
        ));
        row
    }

    /// Paneldeki parçacığın satırı açık yeşil (tuvalde seçili satır).
    fn mark_editing(&self) {
        let imp = self.imp();
        let name = (imp.editor_split.shows_sidebar() && imp.editing.get() != 0)
            .then(|| format!("snippet-{}", imp.editing.get()));
        let mut child = imp.list.first_child();
        while let Some(row) = child {
            if name.as_deref() == Some(row.widget_name().as_str()) {
                row.add_css_class("editing");
            } else {
                row.remove_css_class("editing");
            }
            child = row.next_sibling();
        }
    }

    /// Düzenleme panelini açar (`0`: yeni parçacık).
    pub fn edit(&self, id: u32) {
        let imp = self.imp();
        imp.editing.set(id);
        let snippet = self.service().get().get(id).cloned();
        imp.edit_title.set_label(if snippet.is_some() {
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
        imp.delete_button.set_visible(snippet.is_some());
        imp.error_label.set_visible(false);
        imp.editor_split.set_show_sidebar(true);
        self.mark_editing();
        // Düzenlemede odak verilmez: ad seçili açılıp yanlışlıkla silinmesin.
        if snippet.is_none() {
            imp.name_row.grab_focus();
        }
    }

    fn close_editor(&self) {
        self.imp().editor_split.set_show_sidebar(false);
        self.mark_editing();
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
                "Kaydedilemedi: en çok {} parçacık saklanabilir.",
                domain::snippet::MAX_SNIPPETS
            ));
            return;
        }
        self.close_editor();
    }

    fn ask_delete(&self, id: u32) {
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
                    if page.imp().editing.get() == id {
                        page.close_editor();
                    }
                }
            ),
        );
    }
}
