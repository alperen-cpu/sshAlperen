//! Oturum kayıtları sayfası (ADR 0024). Düzen `resources/ui/logs-page.ui`.
//!
//! Hostlar sekmesinde kenar çubuğundan açılır: solda kayıtlar (en yenisi
//! başta; sunucu, adres, başlangıç, boyut), seçilen kaydın metni sağdaki
//! panelde salt okunur. Dosyalara yalnızca `store::session_logs` ile
//! erişilir; büyük kayıtların yalnızca başı ve sonu gösterilir.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib::subclass::Signal;
use gtk::{gio, glib};
use store::session_logs::{self, LogFile};

use super::dialogs;
use super::host_card::action_item;
use super::menus::{self, label};
use crate::model::SettingsService;

const VIEW: &str = "logs.view";
const SHOW_FILE: &str = "logs.open-file";
const DELETE: &str = "logs.delete";

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/logs-page.ui")]
    pub struct LogsPage {
        #[template_child]
        pub viewer_split: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub folder_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub off_notice: TemplateChild<gtk::Label>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub list_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub empty_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub empty_description: TemplateChild<gtk::Label>,
        #[template_child]
        pub close_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub view_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub view_subtitle: TemplateChild<gtk::Label>,
        #[template_child]
        pub open_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub find_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub log_text: TemplateChild<gtk::TextView>,
        #[template_child]
        pub delete_button: TemplateChild<gtk::Button>,
        pub settings: OnceCell<SettingsService>,
        /// Son okunan liste (en yenisi başta).
        pub files: RefCell<Vec<LogFile>>,
        /// Paneldeki kaydın dosya adı.
        pub viewing: RefCell<Option<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LogsPage {
        const NAME: &'static str = "SshAlperenLogsPage";
        type Type = super::LogsPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            // Satırdaki ⋯ menüsü: hedef kaydın dosya adı.
            for (name, run) in [
                (
                    super::VIEW,
                    super::LogsPage::view as fn(&super::LogsPage, &str),
                ),
                (super::SHOW_FILE, super::LogsPage::open_file),
                (super::DELETE, super::LogsPage::ask_delete),
            ] {
                klass.install_action(name, Some(glib::VariantTy::STRING), move |page, _, v| {
                    if let Some(file) = v.and_then(|v| v.get::<String>()) {
                        run(page, &file);
                    }
                });
            }
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for LogsPage {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("toast")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for LogsPage {}
    impl BinImpl for LogsPage {}
}

glib::wrapper! {
    pub struct LogsPage(ObjectSubclass<imp::LogsPage>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for LogsPage {
    /// Servissiz örnek: yalnızca duman testinde şablonu yüklemek için.
    fn default() -> Self {
        glib::Object::new()
    }
}

impl LogsPage {
    pub fn new(settings: &SettingsService) -> Self {
        let page = Self::default();
        let imp = page.imp();
        let _ = imp.settings.set(settings.clone());
        imp.folder_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| page.open_folder()
        ));
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak]
            page,
            move |_| page.rebuild()
        ));
        imp.close_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| page.close_viewer()
        ));
        imp.open_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| {
                if let Some(name) = page.imp().viewing.borrow().clone() {
                    page.open_file(&name);
                }
            }
        ));
        imp.delete_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| {
                if let Some(name) = page.imp().viewing.borrow().clone() {
                    page.ask_delete(&name);
                }
            }
        ));
        // Kayıtta bul: yazdıkça ilk eşleşme, Enter ile sonraki.
        imp.find_entry.connect_search_changed(glib::clone!(
            #[weak]
            page,
            move |_| page.find(false)
        ));
        imp.find_entry.connect_activate(glib::clone!(
            #[weak]
            page,
            move |_| page.find(true)
        ));
        // Esc paneli kapatır.
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            page,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape && page.imp().viewer_split.shows_sidebar() {
                    page.close_viewer();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        page.add_controller(keys);
        page
    }

    pub fn connect_toast<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "toast",
            false,
            glib::closure_local!(move |page: &Self, msg: String| f(page, &msg)),
        )
    }

    fn toast(&self, msg: &str) {
        self.emit_by_name::<()>("toast", &[&msg.to_string()]);
    }

    /// Kayıt sayısı (kenar çubuğu); dizin okunamazsa `None`.
    pub fn count(&self) -> Option<usize> {
        Some(self.imp().files.borrow().len())
    }

    /// Yalnızca listeyi yeniler (yeni oturum açıldı); paneldeki kayda dokunmaz.
    pub fn refresh_list(&self) {
        let files = session_logs::list().unwrap_or_else(|e| {
            tracing::warn!("oturum kayıtları okunamadı: {e}");
            Vec::new()
        });
        self.imp().files.replace(files);
        self.rebuild();
    }

    /// Dizini ve paneldeki kaydı yeniden okur (sayfa her açıldığında:
    /// kayıtlar arka planda büyür).
    pub fn reload(&self) {
        self.refresh_list();
        // Açık kayıt silinmişse panel kapanır; duruyorsa güncel hali okunur.
        let viewing = self.imp().viewing.borrow().clone();
        if let Some(name) = viewing {
            if self.imp().files.borrow().iter().any(|f| f.name == name) {
                self.view(&name);
            } else {
                self.close_viewer();
            }
        }
    }

    fn rebuild(&self) {
        let imp = self.imp();
        let settings = imp.settings.get().map(SettingsService::get);
        let enabled = settings.as_ref().is_none_or(|s| s.session_log.enabled);
        let keep = settings.as_ref().map_or(30, |s| s.session_log.keep_days);
        imp.off_notice.set_visible(!enabled);
        imp.list.remove_all();
        let files = imp.files.borrow();
        let total: u64 = files.iter().map(|f| f.size).sum();
        imp.count_label.set_label(&format!(
            "{} kayıt · {} · {} günden eskiler silinir",
            files.len(),
            size_text(total),
            keep
        ));
        let query = imp.search_entry.text().to_lowercase();
        let shown: Vec<_> = files
            .iter()
            .filter(|f| {
                query.is_empty()
                    || [&f.info.title, &f.info.address, &f.info.started, &f.name]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&query))
            })
            .collect();
        if shown.is_empty() {
            let searching = !files.is_empty();
            imp.empty_title.set_label(if searching {
                "Eşleşen kayıt yok"
            } else {
                "Henüz kayıt yok"
            });
            imp.empty_description.set_visible(!searching);
            imp.list_stack.set_visible_child_name("empty");
        } else {
            imp.list_stack.set_visible_child_name("list");
        }
        for file in shown {
            imp.list.append(&self.row(file));
        }
        drop(files);
        self.mark_viewing();
    }

    /// Satır: ≡ kutucuğu, sunucu adı, "adres · başlangıç", boyut, ⋯ menüsü.
    fn row(&self, file: &LogFile) -> gtk::ListBoxRow {
        let content = gtk::Box::builder().spacing(12).build();
        content.append(
            &gtk::Label::builder()
                .label("≡")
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
                .label(&file.info.title)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["snippet-name"])
                .build(),
        );
        let detail = [file.info.started.as_str(), file.info.address.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        text.append(
            &gtk::Label::builder()
                .label(&detail)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["snippet-command"])
                .build(),
        );
        content.append(&text);
        content.append(
            &gtk::Label::builder()
                .label(size_text(file.size))
                .valign(gtk::Align::Center)
                .css_classes(["log-size"])
                .build(),
        );
        let target = file.name.to_variant();
        let menu = gio::Menu::new();
        let main = gio::Menu::new();
        main.append_item(&action_item(&label("≡", "Görüntüle"), VIEW, &target));
        main.append_item(&action_item(&label("↗", "Dosyayı aç"), SHOW_FILE, &target));
        menu.append_section(None, &main);
        let danger = gio::Menu::new();
        danger.append_item(&action_item(&label("✕", "Sil…"), DELETE, &target));
        menu.append_section(None, &danger);
        menus::tag(&menu, &[menus::DANGER_LAST]);
        let more = gtk::MenuButton::builder()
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
            .tooltip_text(&file.name)
            .css_classes(["snippet-row", "log-row"])
            .build();
        row.set_widget_name(&file.name);
        let name = file.name.clone();
        row.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.view(&name)
        ));
        row
    }

    /// Paneldeki kaydın satırı açık yeşil.
    fn mark_viewing(&self) {
        let imp = self.imp();
        let name = imp
            .viewing
            .borrow()
            .clone()
            .filter(|_| imp.viewer_split.shows_sidebar());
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

    /// Kaydı paneldeki metin alanına okur (sona kaydırılır: en son olan).
    fn view(&self, name: &str) {
        let imp = self.imp();
        let text = match session_logs::read(name) {
            Ok(text) => text,
            Err(e) => {
                self.toast(&format!("Kayıt açılamadı: {e}"));
                return;
            }
        };
        let info = imp
            .files
            .borrow()
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.info.clone())
            .unwrap_or_default();
        imp.view_title.set_label(if info.title.is_empty() {
            name
        } else {
            &info.title
        });
        imp.view_subtitle.set_label(
            &[info.address.as_str(), info.started.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
        );
        let buffer = imp.log_text.buffer();
        buffer.set_text(&text);
        imp.viewing.replace(Some(name.to_string()));
        imp.viewer_split.set_show_sidebar(true);
        imp.find_entry.set_text("");
        self.mark_viewing();
        let end = buffer.end_iter();
        buffer.place_cursor(&end);
        let mark = buffer.create_mark(None, &end, false);
        imp.log_text.scroll_to_mark(&mark, 0.0, false, 0.0, 1.0);
        buffer.delete_mark(&mark);
    }

    fn close_viewer(&self) {
        let imp = self.imp();
        imp.viewer_split.set_show_sidebar(false);
        imp.viewing.replace(None);
        imp.log_text.buffer().set_text("");
        self.mark_viewing();
    }

    /// Kayıtta arar; `next` ise seçimin ardından, değilse baştan.
    fn find(&self, next: bool) {
        let imp = self.imp();
        let needle = imp.find_entry.text();
        let buffer = imp.log_text.buffer();
        if needle.is_empty() {
            let start = buffer.start_iter();
            buffer.select_range(&start, &start);
            return;
        }
        let from = if next {
            buffer
                .selection_bounds()
                .map_or(buffer.start_iter(), |(_, end)| end)
        } else {
            buffer.start_iter()
        };
        let flags = gtk::TextSearchFlags::CASE_INSENSITIVE;
        let found = from
            .forward_search(&needle, flags, None)
            .or_else(|| buffer.start_iter().forward_search(&needle, flags, None));
        if let Some((start, end)) = found {
            buffer.select_range(&start, &end);
            let mark = buffer.create_mark(None, &start, false);
            imp.log_text.scroll_to_mark(&mark, 0.1, true, 0.0, 0.5);
            buffer.delete_mark(&mark);
        }
    }

    /// Kaydı sistemin metin düzenleyicisinde açar.
    fn open_file(&self, name: &str) {
        let path = match session_logs::path_of(name) {
            Ok(path) => path,
            Err(e) => {
                self.toast(&format!("Kayıt açılamadı: {e}"));
                return;
            }
        };
        let root = self.root().and_downcast::<gtk::Window>();
        gtk::FileLauncher::new(Some(&gio::File::for_path(&path))).launch(
            root.as_ref(),
            gio::Cancellable::NONE,
            |result| {
                if let Err(e) = result {
                    tracing::warn!("kayıt açılamadı: {e}");
                }
            },
        );
    }

    fn open_folder(&self) {
        let dir = match session_logs::dir() {
            Ok(dir) => dir,
            Err(e) => {
                self.toast(&format!("Kayıt klasörü bulunamadı: {e}"));
                return;
            }
        };
        if let Err(e) = store::secure_fs::ensure_private_dir(&dir) {
            self.toast(&format!("Kayıt klasörü oluşturulamadı: {e}"));
            return;
        }
        let root = self.root().and_downcast::<gtk::Window>();
        gtk::FileLauncher::new(Some(&gio::File::for_path(&dir))).launch(
            root.as_ref(),
            gio::Cancellable::NONE,
            |result| {
                if let Err(e) = result {
                    tracing::warn!("kayıt klasörü açılamadı: {e}");
                }
            },
        );
    }

    fn ask_delete(&self, name: &str) {
        let title = self
            .imp()
            .files
            .borrow()
            .iter()
            .find(|f| f.name == name)
            .map_or_else(|| name.to_string(), |f| f.info.title.clone());
        let name = name.to_string();
        dialogs::confirm(
            self,
            "Kayıt silinsin mi?",
            &format!("“{title}” oturumunun kaydı ({name}) kalıcı olarak silinecek."),
            "Sil",
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || {
                    if let Err(e) = session_logs::remove(&name) {
                        page.toast(&format!("Silinemedi: {e}"));
                    }
                    page.reload();
                }
            ),
        );
    }
}

/// Boyut: `418 B`, `12,4 KB`, `3,1 MB` (Türkçe ondalık virgülü).
fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}
