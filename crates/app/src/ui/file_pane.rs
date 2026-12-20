//! SFTP ekranındaki dosya paneli (ADR 0011). Düzen `resources/ui/file-pane.ui`.
//!
//! Panel ya yerel diski ya da bir hostu gösterir (`model::files::Location`).
//! Host seçilince bağlantıyı `SftpPage`in verdiği bağlayıcı kurar (kasa ve
//! askpass penceresi oradan). Dosya işlemleri (yeni klasör, yeniden
//! adlandırma, silme) burada; aktarımlar sayfanın işidir: panel yalnızca
//! "buraya bırakıldı" (`transfer-requested`, `files-dropped`) ve "karşıya
//! kopyala" (`copy-to-other`) sinyallerini verir.
//!
//! Host seçme listesi yalnızca görünürken kurulur: host listesi değişince
//! (her bağlanmada) iki panelin yüzlerce satırı arka planda yeniden
//! kurulmaz, "eskidi" diye işaretlenir. Satırlar partiler halinde eklenir.

use std::cell::{Cell, OnceCell, RefCell};
use std::future::Future;
use std::os::unix::ffi::OsStrExt;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::name_filter::NameFilter;
use domain::sftp;
use domain::{HostItem, Reachability, SessionSpec};
use gtk::glib::subclass::Signal;
use gtk::{gdk, gio, glib};

use super::batched::Batched;
use super::dialogs;
use super::host_card::{LOCAL_BADGE, avatar_box, fill_avatar, os_badge, os_icon_name};
use super::menus;

/// Yer düğmesinde yerel bilgisayarın avatarı (tuvalde ⌂).
const LOCAL_HOME_BADGE: (&str, &str) = ("⌂", LOCAL_BADGE.1);

/// Seçme listesine bir seferde eklenen satır sayısı.
const CHOOSER_BATCH: usize = 40;
use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use crate::model::files::{Entry, EntryKind, EntryObject, Location};
use crate::model::local_edit::{LocalEdit, Upload};
use crate::model::sftp::SftpClient;

type ConnectFn = dyn Fn(SessionSpec) -> Pin<Box<dyn Future<Output = Result<SftpClient, String>>>>;

/// Bir hostla SFTP bağlantısı kuran işlev (pencere verir).
#[derive(Clone)]
pub struct Connector(pub Rc<ConnectFn>);

impl std::fmt::Debug for Connector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Connector")
    }
}

/// Panelin seçilen yeri.
#[derive(Debug, Clone)]
pub enum Target {
    Local,
    Host(Box<HostItem>),
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/file-pane.ui")]
    pub struct FilePane {
        #[template_child]
        pub location_avatar: TemplateChild<gtk::Box>,
        #[template_child]
        pub location_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub hidden_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub filter_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub filter_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub path_entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub path_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub crumbs_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub chooser_search: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub chooser_scroller: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub chooser_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub loading_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub error_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub error_message: TemplateChild<gtk::Label>,
        #[template_child]
        pub files_scroll: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub column_view: TemplateChild<gtk::ColumnView>,
        #[template_child]
        pub status_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub drop_hint: TemplateChild<gtk::Box>,
        #[template_child]
        pub drop_label: TemplateChild<gtk::Label>,

        pub connector: RefCell<Option<Connector>>,
        pub hosts: RefCell<Vec<HostItem>>,
        /// Seçme listesi host listesinin gerisinde mi? (Görününce kurulur.)
        pub chooser_stale: Cell<bool>,
        /// Seçme listesinin yeniden kurulması sırada mı?
        pub chooser_queued: Cell<bool>,
        pub chooser_rows: OnceCell<Batched>,
        pub target: RefCell<Option<Target>>,
        pub location: RefCell<Option<Location>>,
        pub dir: RefCell<Vec<u8>>,
        pub entries: RefCell<Vec<Entry>>,
        pub model: OnceCell<gio::ListStore>,
        pub selection: OnceCell<gtk::MultiSelection>,
        pub menu: OnceCell<gtk::PopoverMenu>,
        /// Yer seç listesindeki erişilebilirlik noktaları (ADR 0014).
        pub reach: OnceCell<crate::model::ReachService>,
        /// Eski bir yüklemenin sonucu yenisinin üstüne yazmasın.
        pub generation: Cell<u64>,
        /// "Yerelde aç ve düzenle" ile açılmış uzak dosyalar (ADR 0019).
        pub edits: RefCell<Vec<LocalEdit>>,
        /// Sıralama: sütun (0 ad, 1 boyut, 2 tarih) ve artan mı.
        pub sort: Cell<(u8, bool)>,
        pub columns: OnceCell<[gtk::ColumnViewColumn; 3]>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FilePane {
        const NAME: &'static str = "SshAlperenFilePane";
        type Type = super::FilePane;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.install_action("pane.choose", None, |p, _, _| p.toggle_chooser());
            klass.install_action("pane.retry", None, |p, _, _| p.retry());
            klass.install_action("pane.up", None, |p, _, _| p.go_up());
            klass.install_action("pane.home", None, |p, _, _| p.go_home());
            klass.install_action("pane.refresh", None, |p, _, _| p.reload());
            klass.install_action("pane.new-folder", None, |p, _, _| p.ask_new_folder());
            klass.install_action("pane.open", None, |p, _, _| p.open_selected());
            klass.install_action("pane.rename", None, |p, _, _| p.ask_rename());
            klass.install_action("pane.delete", None, |p, _, _| p.ask_delete());
            klass.install_action("pane.permissions", None, |p, _, _| p.ask_permissions());
            klass.install_action("pane.copy-other", None, |p, _, _| {
                p.emit_by_name::<()>("copy-to-other", &[]);
            });
            klass.install_action("pane.edit-path", None, |p, _, _| p.edit_path());
            // Tuvalde YENİ: henüz yok, menüde soluk durur (ROADMAP).
            klass.install_action("pane.open-local", None, |p, _, _| p.open_locally());
            klass.install_action("pane.toggle-hidden", None, |p, _, _| {
                let toggle = &p.imp().hidden_toggle;
                toggle.set_active(!toggle.is_active());
            });
            let none = gdk::ModifierType::empty();
            klass.add_binding_action(gdk::Key::F5, none, "pane.refresh");
            klass.add_binding_action(gdk::Key::F2, none, "pane.rename");
            klass.add_binding_action(gdk::Key::Delete, none, "pane.delete");
            klass.add_binding_action(gdk::Key::Up, gdk::ModifierType::ALT_MASK, "pane.up");
            klass.add_binding_action(
                gdk::Key::l,
                gdk::ModifierType::CONTROL_MASK,
                "pane.edit-path",
            );
            klass.add_binding_action(
                gdk::Key::h,
                gdk::ModifierType::CONTROL_MASK,
                "pane.toggle-hidden",
            );
            klass.install_action("pane.filter", None, |p, _, _| p.show_filter());
            klass.add_binding_action(gdk::Key::f, gdk::ModifierType::CONTROL_MASK, "pane.filter");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for FilePane {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    // Başka panelin seçili öğeleri buraya bırakıldı.
                    Signal::builder("transfer-requested")
                        .param_types([super::FilePane::static_type()])
                        .build(),
                    // Dosya yöneticisinden dosyalar bırakıldı.
                    Signal::builder("files-dropped")
                        .param_types([gdk::FileList::static_type()])
                        .build(),
                    Signal::builder("copy-to-other").build(),
                    // İçerik ya da gösterilen dizin değişti.
                    Signal::builder("changed").build(),
                    Signal::builder("toast")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_list();
            obj.setup_chooser();
            obj.setup_path_entry();
            obj.setup_drop();
            obj.update_actions();
            self.hidden_toggle.connect_toggled(glib::clone!(
                #[weak]
                obj,
                move |_| obj.populate()
            ));
            obj.setup_filter();
            // Yer seçilirken yol çubuğu yok (tuvaldeki A).
            let path_stack = self.path_stack.get();
            let sync = move |stack: &gtk::Stack| {
                path_stack.set_visible(stack.visible_child_name().as_deref() != Some("chooser"));
            };
            sync(&self.stack);
            self.stack.connect_visible_child_name_notify(sync);
        }

        fn dispose(&self) {
            if let Some(menu) = self.menu.get() {
                menu.unparent();
            }
            self.dispose_template();
        }
    }

    impl WidgetImpl for FilePane {}
    impl BinImpl for FilePane {}
}

glib::wrapper! {
    pub struct FilePane(ObjectSubclass<imp::FilePane>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FilePane {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl FilePane {
    pub fn set_connector(&self, connector: Connector) {
        self.imp().connector.replace(Some(connector));
    }

    /// Seçilebilecek hostlar (config + kayıtlı).
    pub fn set_hosts(&self, hosts: Vec<HostItem>) {
        let imp = self.imp();
        if *imp.hosts.borrow() == hosts {
            return;
        }
        imp.hosts.replace(hosts);
        self.queue_chooser();
    }

    /// Yer seç listesi erişilebilirlik noktalarını bu servisten alır.
    pub fn follow_reach(&self, reach: &crate::model::ReachService) {
        let _ = self.imp().reach.set(reach.clone());
        reach.connect_changed(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_| pane.queue_chooser()
        ));
        self.queue_chooser();
    }

    fn queue_chooser(&self) {
        let imp = self.imp();
        imp.chooser_stale.set(true);
        // Art arda gelen değişiklikler tek kurulumda birleşir.
        if !imp.chooser_queued.replace(true) {
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to = pane)]
                self,
                move || {
                    pane.imp().chooser_queued.set(false);
                    pane.refresh_chooser_if_shown();
                }
            ));
        }
    }

    /// Seçme listesi eskidiyse ve görünüyorsa yeniden kurar.
    fn refresh_chooser_if_shown(&self) {
        let imp = self.imp();
        if imp.chooser_stale.get()
            && self.is_mapped()
            && imp.stack.visible_child_name().as_deref() == Some("chooser")
        {
            self.rebuild_chooser();
        }
    }

    pub(crate) fn chooser_scroller(&self) -> gtk::ScrolledWindow {
        self.imp().chooser_scroller.clone()
    }

    pub fn location(&self) -> Option<Location> {
        self.imp().location.borrow().clone()
    }

    pub fn dir(&self) -> Vec<u8> {
        self.imp().dir.borrow().clone()
    }

    /// Dosyalar gösteriliyor (yer açık ve dizin yüklendi).
    pub fn is_ready(&self) -> bool {
        self.location().is_some()
            && self.imp().stack.visible_child_name().as_deref() == Some("files")
    }

    /// Yerin kısa adı (aktarım listesinde).
    pub fn location_name(&self) -> String {
        self.imp().location_label.text().to_string()
    }

    /// Seçili öğeler.
    pub fn selected_entries(&self) -> Vec<Entry> {
        let (Some(selection), Some(model)) = (self.imp().selection.get(), self.imp().model.get())
        else {
            return Vec::new();
        };
        let set = selection.selection();
        (0..set.size())
            .filter_map(|i| model.item(set.nth(i as u32)).and_downcast::<EntryObject>())
            .map(|o| o.entry().clone())
            .collect()
    }

    /// Yerel bilgisayarı açar (sayfa açılışında sol panel).
    pub fn open_local(&self) {
        self.open_target(Target::Local);
    }

    /// Yer seçme listesini gösterir (sayfa açılışında sağ panel).
    pub fn open_host(&self, host: HostItem) {
        self.open_target(Target::Host(Box::new(host)));
    }

    pub fn show_chooser(&self) {
        let imp = self.imp();
        imp.stack.set_visible_child_name("chooser");
        self.refresh_chooser_if_shown();
        imp.path_entry.set_sensitive(false);
        self.update_actions();
        self.update_status();
    }

    pub fn connect_transfer_requested<F: Fn(&Self, &FilePane) + 'static>(&self, f: F) {
        self.connect_local("transfer-requested", false, move |args| {
            let pane = args[0].get::<Self>().ok()?;
            let source = args[1].get::<FilePane>().ok()?;
            f(&pane, &source);
            None
        });
    }

    pub fn connect_files_dropped<F: Fn(&Self, &gdk::FileList) + 'static>(&self, f: F) {
        self.connect_local("files-dropped", false, move |args| {
            let pane = args[0].get::<Self>().ok()?;
            let files = args[1].get::<gdk::FileList>().ok()?;
            f(&pane, &files);
            None
        });
    }

    pub fn connect_copy_to_other<F: Fn(&Self) + 'static>(&self, f: F) {
        self.connect_local("copy-to-other", false, move |args| {
            f(&args[0].get::<Self>().ok()?);
            None
        });
    }

    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) {
        self.connect_local("changed", false, move |args| {
            f(&args[0].get::<Self>().ok()?);
            None
        });
    }

    pub fn connect_toast<F: Fn(&Self, &str) + 'static>(&self, f: F) {
        self.connect_local("toast", false, move |args| {
            let pane = args[0].get::<Self>().ok()?;
            let msg = args[1].get::<String>().ok()?;
            f(&pane, &msg);
            None
        });
    }

    fn toast(&self, msg: &str) {
        self.emit_by_name::<()>("toast", &[&msg.to_string()]);
    }

    // --- Yer seçimi ---

    fn setup_chooser(&self) {
        let imp = self.imp();
        let _ = imp.chooser_rows.set(Batched::new(&imp.chooser_scroller));
        self.connect_map(|pane| pane.refresh_chooser_if_shown());
        imp.chooser_search.connect_search_changed(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_| pane.rebuild_chooser()
        ));
        imp.chooser_search.connect_activate(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_| {
                if let Some(row) = pane.imp().chooser_list.row_at_index(0) {
                    row.activate();
                }
            }
        ));
        self.rebuild_chooser();
    }

    fn rebuild_chooser(&self) {
        let imp = self.imp();
        imp.chooser_stale.set(false);
        let list = &imp.chooser_list;
        list.remove_all();
        let query = imp.chooser_search.text().to_string();
        // Tuvaldeki A: harf avatarı, kalın ad, yanında mono adres.
        let row = |title: &str,
                   subtitle: &str,
                   badge: (&str, &str),
                   icon: Option<String>,
                   suffix: Option<&str>| {
            let content = gtk::Box::builder().spacing(10).build();
            content.append(&avatar_box(
                badge.0,
                icon.as_deref(),
                15,
                &["location-avatar", "large", badge.1],
            ));
            content.append(
                &gtk::Label::builder()
                    .label(title)
                    .xalign(0.0)
                    .hexpand(subtitle.is_empty())
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .css_classes(["chooser-name"])
                    .build(),
            );
            if !subtitle.is_empty() {
                content.append(
                    &gtk::Label::builder()
                        .label(subtitle)
                        .xalign(0.0)
                        .hexpand(true)
                        .ellipsize(gtk::pango::EllipsizeMode::End)
                        .css_classes(["chooser-address"])
                        .build(),
                );
            }

            // ActionRow: tıklama ve klavye `activated` sinyalinde birleşir.
            let row = adw::ActionRow::builder()
                .activatable(true)
                .tooltip_text(subtitle)
                .build();
            row.add_prefix(&content);
            if let Some(suffix) = suffix {
                row.add_suffix(
                    &gtk::Label::builder()
                        .label(suffix)
                        .css_classes(["chooser-address"])
                        .build(),
                );
            }
            row
        };
        if query.trim().is_empty() || "yerel bilgisayar".contains(&query.trim().to_lowercase()) {
            let local = row("Yerel bilgisayar", "", LOCAL_HOME_BADGE, None, Some("~/"));
            local.add_css_class("local-row");
            local.connect_activated(glib::clone!(
                #[weak(rename_to = pane)]
                self,
                move |_| pane.open_target(Target::Local)
            ));
            list.append(&local);
        }
        let mut hosts: Vec<HostItem> = imp
            .hosts
            .borrow()
            .iter()
            .filter(|h| h.matches(&query))
            .cloned()
            .collect();
        hosts.sort_by_key(|h| h.label.to_lowercase());
        let Some(rows) = imp.chooser_rows.get() else {
            return;
        };
        let pane = self.downgrade();
        rows.fill(hosts.len(), CHOOSER_BATCH, move |i| {
            let Some(pane) = pane.upgrade() else {
                return false;
            };
            let host = hosts[i].clone();
            let os = host.meta.os();
            let r = row(
                &host.label,
                &host.subtitle,
                os_badge(os),
                os.map(os_icon_name),
                None,
            );
            // Tuvaldeki A: satır sonunda yalın erişilebilirlik noktası.
            let reach = pane
                .imp()
                .reach
                .get()
                .map(|r| r.state(&host.key))
                .unwrap_or_default();
            let class = match reach {
                Reachability::Up => Some(("up", "Erişilebilir")),
                Reachability::Down => Some(("down", "Erişilemiyor")),
                Reachability::Unknown => None,
            };
            if let Some((class, tip)) = class {
                r.add_suffix(
                    &gtk::Box::builder()
                        .valign(gtk::Align::Center)
                        .tooltip_text(tip)
                        .css_classes(["chooser-dot", class])
                        .build(),
                );
            }
            r.connect_activated(glib::clone!(
                #[weak]
                pane,
                move |_| pane.open_target(Target::Host(Box::new(host.clone())))
            ));
            pane.imp().chooser_list.append(&r);
            true
        });
    }

    /// Yer düğmesi: seçme listesini açar; açıksa (ve bir yer açıksa) kapatır.
    fn toggle_chooser(&self) {
        let imp = self.imp();
        let on_chooser = imp.stack.visible_child_name().as_deref() == Some("chooser");
        if on_chooser && imp.location.borrow().is_some() {
            imp.stack.set_visible_child_name("files");
            imp.path_entry.set_sensitive(true);
            self.update_actions();
            self.update_status();
            return;
        }
        self.show_chooser();
        imp.chooser_search.set_text("");
        imp.chooser_search.grab_focus();
    }

    fn open_target(&self, target: Target) {
        let imp = self.imp();
        // Eski bağlantı bırakılır (başka panel kullanmıyorsa kapanır).
        imp.location.replace(None);
        imp.entries.borrow_mut().clear();
        if let Some(model) = imp.model.get() {
            model.remove_all();
        }
        imp.target.replace(Some(target.clone()));
        let (label, (letter, class), icon) = match &target {
            Target::Local => ("Yerel bilgisayar".to_string(), LOCAL_HOME_BADGE, None),
            Target::Host(h) => (
                h.label.clone(),
                os_badge(h.meta.os()),
                h.meta.os().map(os_icon_name),
            ),
        };
        imp.location_label.set_label(&label);
        fill_avatar(&imp.location_avatar, letter, icon.as_deref(), 12);
        imp.location_avatar
            .set_css_classes(&["location-avatar", class]);
        match target {
            Target::Local => self.set_location(Location::Local),
            Target::Host(host) => {
                let Some(connector) = imp.connector.borrow().clone() else {
                    return;
                };
                let generation = self.next_generation();
                self.show_loading(&format!("“{}” sunucusuna bağlanılıyor…", host.label));
                glib::spawn_future_local(glib::clone!(
                    #[weak(rename_to = pane)]
                    self,
                    async move {
                        let result = (connector.0)(host.session()).await;
                        if pane.imp().generation.get() != generation {
                            return;
                        }
                        match result {
                            Ok(client) => {
                                client.connect_closed(glib::clone!(
                                    #[weak]
                                    pane,
                                    move |e| pane.on_disconnected(&e.to_string())
                                ));
                                pane.set_location(Location::Remote(client));
                            }
                            Err(e) => pane.show_error("Bağlanılamadı", &e),
                        }
                    }
                ));
            }
        }
    }

    fn on_disconnected(&self, message: &str) {
        let imp = self.imp();
        if imp.location.borrow().is_none() {
            return;
        }
        imp.location.replace(None);
        self.show_error("Bağlantı koptu", message);
    }

    fn set_location(&self, location: Location) {
        self.imp().location.replace(Some(location.clone()));
        let generation = self.next_generation();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            async move {
                match location.home().await {
                    Ok(home) if pane.imp().generation.get() == generation => {
                        pane.navigate(home);
                    }
                    Ok(_) => {}
                    Err(e) => pane.show_error("Açılamadı", &e),
                }
            }
        ));
    }

    // --- Gezinme ---

    fn next_generation(&self) -> u64 {
        let g = self.imp().generation.get() + 1;
        self.imp().generation.set(g);
        g
    }

    fn show_loading(&self, text: &str) {
        let imp = self.imp();
        imp.loading_label.set_label(text);
        imp.stack.set_visible_child_name("loading");
        imp.path_entry.set_sensitive(false);
        self.update_actions();
        imp.status_label.set_label("");
    }

    fn show_error(&self, title: &str, message: &str) {
        let imp = self.imp();
        imp.error_title.set_label(title);
        imp.error_message.set_label(message);
        imp.stack.set_visible_child_name("error");
        imp.path_entry
            .set_sensitive(imp.location.borrow().is_some());
        self.update_actions();
        imp.status_label.set_label("");
    }

    /// Dizini yükler. Yükleme başka bir yüklemeyle geçersizleşirse sonucu
    /// atılır.
    pub fn navigate(&self, dir: Vec<u8>) {
        let Some(location) = self.location() else {
            return;
        };
        let generation = self.next_generation();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            async move {
                let result = location.list(&dir).await;
                let imp = pane.imp();
                if imp.generation.get() != generation {
                    return;
                }
                match result {
                    Ok(entries) => {
                        let changed_dir = *imp.dir.borrow() != dir;
                        if changed_dir {
                            pane.reset_filter();
                        }
                        imp.path_entry.set_text(&sftp::display_name(&dir));
                        imp.dir.replace(dir);
                        pane.rebuild_crumbs();
                        imp.entries.replace(entries);
                        imp.stack.set_visible_child_name("files");
                        imp.path_entry.set_sensitive(true);
                        pane.populate();
                        if changed_dir && imp.model.get().is_some_and(|m| m.n_items() > 0) {
                            imp.column_view.scroll_to(
                                0,
                                None::<&gtk::ColumnViewColumn>,
                                gtk::ListScrollFlags::NONE,
                                None,
                            );
                        }
                    }
                    Err(e) => {
                        // Yer açık kalır; yol çubuğundan düzeltilebilir.
                        pane.show_error("Dizin okunamadı", &e);
                        imp.path_entry.set_text(&sftp::display_name(&dir));
                        imp.dir.replace(dir);
                        pane.rebuild_crumbs();
                    }
                }
            }
        ));
    }

    /// Yol kırıntıları: `~ / İndirilenler /` ya da `/ srv / app /`. Her
    /// kırıntı o dizine gider; boş yere tıklayınca yol yazılabilir.
    fn rebuild_crumbs(&self) {
        let imp = self.imp();
        let crumbs = &imp.crumbs_box;
        while let Some(child) = crumbs.first_child() {
            crumbs.remove(&child);
        }
        let full = sftp::display_name(&imp.dir.borrow());
        let local = self.location().is_some_and(|l| l.is_local());
        let home = glib::home_dir().display().to_string();
        let (first, rest, mut path) = match full.strip_prefix(&home) {
            Some(rest) if local && (rest.is_empty() || rest.starts_with('/')) => {
                ("~".to_string(), rest.to_string(), home.clone())
            }
            _ => (String::new(), full.clone(), String::new()),
        };
        let mut parts = vec![(
            first,
            if path.is_empty() {
                "/".into()
            } else {
                path.clone()
            },
        )];
        for part in rest.split('/').filter(|p| !p.is_empty()) {
            path = format!("{path}/{part}");
            parts.push((part.to_string(), path.clone()));
        }
        for (name, target) in parts {
            if !name.is_empty() {
                let button = gtk::Button::builder()
                    .label(&name)
                    .tooltip_text(&target)
                    .css_classes(["crumb"])
                    .build();
                button.connect_clicked(glib::clone!(
                    #[weak(rename_to = pane)]
                    self,
                    move |_| pane.navigate(target.as_bytes().to_vec())
                ));
                crumbs.append(&button);
            }
            crumbs.append(
                &gtk::Label::builder()
                    .label("/")
                    .css_classes(["crumb-separator"])
                    .build(),
            );
        }
    }

    /// Yol kutusunu açar (Ctrl+L ya da kırıntıların boş yerine tıklama).
    fn edit_path(&self) {
        let imp = self.imp();
        if !imp.path_entry.is_sensitive() {
            return;
        }
        imp.path_stack.set_visible_child_name("entry");
        imp.path_entry.grab_focus();
        imp.path_entry.select_region(0, -1);
    }

    fn show_crumbs(&self) {
        self.imp().path_stack.set_visible_child_name("crumbs");
    }

    /// Yazılan yola gider (sunucu ya da gio mutlak yola çevirir).
    fn setup_path_entry(&self) {
        let imp = self.imp();
        let click = gtk::GestureClick::new();
        click.connect_released(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |gesture, _, x, y| {
                // Kırıntı düğmesine değil, boş yere tıklandıysa.
                let hit = gesture
                    .widget()
                    .and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
                if hit.is_none_or(|w| w.ancestor(gtk::Button::static_type()).is_none()) {
                    pane.edit_path();
                }
            }
        ));
        imp.path_stack.add_controller(click);
        // Esc ya da odak gidince kırıntılara dönülür.
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    pane.imp()
                        .path_entry
                        .set_text(&sftp::display_name(&pane.dir()));
                    pane.show_crumbs();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        imp.path_entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_| pane.show_crumbs()
        ));
        imp.path_entry.add_controller(focus);
        self.imp().path_entry.connect_activate(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |entry| {
                let Some(location) = pane.location() else {
                    return;
                };
                let text = entry.text().trim().to_string();
                if text.is_empty() {
                    return;
                }
                let typed = if location.is_local()
                    && let Some(rest) = text.strip_prefix("~")
                {
                    format!("{}{rest}", glib::home_dir().display())
                } else {
                    text
                };
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    pane,
                    async move {
                        match location.resolve(typed.as_bytes()).await {
                            Ok(dir) => {
                                pane.show_crumbs();
                                pane.navigate(dir);
                            }
                            Err(e) => {
                                pane.imp().path_entry.error_bell();
                                pane.toast(&format!("Gidilemedi: {e}"));
                            }
                        }
                    }
                ));
            }
        ));
    }

    fn go_up(&self) {
        let dir = self.dir();
        if self.location().is_some() && dir != b"/" {
            self.navigate(sftp::parent(&dir));
        }
    }

    fn go_home(&self) {
        let Some(location) = self.location() else {
            return;
        };
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            async move {
                match location.home().await {
                    Ok(home) => pane.navigate(home),
                    Err(e) => pane.toast(&e),
                }
            }
        ));
    }

    /// Yenile: bağlantı koptuysa yeniden bağlanır.
    pub fn reload(&self) {
        if self.location().is_some() {
            self.navigate(self.dir());
        }
    }

    fn retry(&self) {
        if self.location().is_some() {
            return self.reload();
        }
        if let Some(target) = self.imp().target.borrow().clone() {
            self.open_target(target);
        }
    }

    fn open_selected(&self) {
        if let [entry] = self.selected_entries().as_slice()
            && entry.kind == EntryKind::Dir
        {
            self.navigate(sftp::join(&self.dir(), &entry.name));
        }
    }

    // --- Liste ---

    fn setup_list(&self) {
        let imp = self.imp();
        let model = gio::ListStore::new::<EntryObject>();
        let selection = gtk::MultiSelection::new(Some(model.clone()));
        imp.column_view.set_model(Some(&selection));
        selection.connect_selection_changed(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_, _, _| {
                pane.update_actions();
                pane.update_status();
            }
        ));
        let _ = imp.model.set(model);
        let _ = imp.selection.set(selection);

        // Başlığa tıklayınca o sütuna göre sıralanır (yeniden tıklayınca ters);
        // dizinler her zaman önce. Ok işareti tuvaldeki gibi başlık metninde.
        let name = self.column("Ad", None, |entry| {
            // Tuvaldeki renkli kare: dizin sarı, dosya gri; bağlantı kesik çerçeveli.
            let icon = match (entry.kind, entry.link) {
                (EntryKind::Dir, false) => "dir",
                (EntryKind::Dir, true) => "dir link",
                (_, true) => "file link",
                _ => "file",
            };
            (entry.display_name(), Some(icon))
        });
        name.set_expand(true);
        name.set_resizable(true);
        let size = self.column("Boyut", Some("file-size"), |entry| {
            let text = match entry.kind {
                EntryKind::File => glib::format_size(entry.size).to_string(),
                _ => String::new(),
            };
            (text, None)
        });
        size.set_fixed_width(92);
        let date = self.column("Değiştirilme", Some("file-date"), |entry| {
            let text = entry
                .mtime
                .and_then(|t| glib::DateTime::from_unix_local(t).ok())
                .and_then(|d| d.format("%d.%m.%Y %H:%M").ok())
                .map(|s| s.to_string())
                .unwrap_or_default();
            (text, None)
        });
        date.set_fixed_width(140);
        for column in [&name, &size, &date] {
            // Sıralamayı `populate` yapar; sıralayıcı yalnızca başlığı tıklanır kılar.
            column.set_sorter(Some(&gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal)));
            imp.column_view.append_column(column);
        }
        imp.sort.set((0, true));
        imp.column_view
            .sort_by_column(Some(&name), gtk::SortType::Ascending);
        let _ = imp.columns.set([name.clone(), size.clone(), date.clone()]);
        self.sync_sort_titles();
        if let Some(sorter) = imp
            .column_view
            .sorter()
            .and_downcast::<gtk::ColumnViewSorter>()
        {
            sorter.connect_changed(glib::clone!(
                #[weak(rename_to = pane)]
                self,
                move |sorter, _| {
                    let Some(columns) = pane.imp().columns.get() else {
                        return;
                    };
                    let index = sorter
                        .primary_sort_column()
                        .and_then(|c| columns.iter().position(|x| *x == c))
                        .unwrap_or(0);
                    let ascending = sorter.primary_sort_order() == gtk::SortType::Ascending;
                    let next = (u8::try_from(index).unwrap_or(0), ascending);
                    if pane.imp().sort.replace(next) != next {
                        pane.sync_sort_titles();
                        pane.populate();
                    }
                }
            ));
        }
        // Boyut ve tarih başlıkları da hücreler gibi sağa yaslı (tuval).
        // Başlık düğmeleri sütun eklenince oluşur: header > button > box.
        if let Some(header) = imp.column_view.first_child() {
            let mut button = header.first_child().and_then(|b| b.next_sibling());
            while let Some(b) = button {
                if let Some(content) = b.first_child() {
                    content.set_halign(gtk::Align::End);
                }
                button = b.next_sibling();
            }
        }
        imp.column_view.connect_activate(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_, position| {
                let entry = pane
                    .imp()
                    .model
                    .get()
                    .and_then(|m| m.item(position))
                    .and_downcast::<EntryObject>()
                    .map(|o| o.entry().clone());
                if let Some(entry) = entry
                    && entry.kind == EntryKind::Dir
                {
                    pane.navigate(sftp::join(&pane.dir(), &entry.name));
                }
            }
        ));

        // Sağ tık menüsü: satırda o öğe, boş alanda dizin işlemleri.
        let model = context_menu();
        let menu = gtk::PopoverMenu::from_model(Some(&model));
        menus::style_popover(&menu, Some(model.upcast_ref()));
        menu.add_child(&open_local_row(), "open-local");
        menu.set_parent(self);
        menu.set_halign(gtk::Align::Start);
        let _ = imp.menu.set(menu);
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |gesture, _, x, y| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(selection) = pane.imp().selection.get() {
                    selection.unselect_all();
                }
                pane.popup_menu(pane.imp().files_scroll.upcast_ref(), x, y);
            }
        ));
        imp.files_scroll.add_controller(click);
    }

    /// Etkin sütunun başlığında ▴ (artan) ya da ▾ (azalan).
    fn sync_sort_titles(&self) {
        let Some(columns) = self.imp().columns.get() else {
            return;
        };
        let (active, ascending) = self.imp().sort.get();
        for (i, (column, title)) in columns
            .iter()
            .zip(["Ad", "Boyut", "Değiştirilme"])
            .enumerate()
        {
            let title = if usize::from(active) == i {
                format!("{title} {}", if ascending { "▴" } else { "▾" })
            } else {
                title.to_string()
            };
            column.set_title(Some(&title));
        }
    }

    /// Bir sütun: metin (ve isteğe bağlı simge sınıfları). `end` verilirse
    /// metin sağa yaslı ve o sınıfla soluk. Her hücrede sağ tık ve sürükleme
    /// o satırı seçer.
    fn column(
        &self,
        title: &str,
        end: Option<&'static str>,
        text: impl Fn(&Entry) -> (String, Option<&'static str>) + 'static,
    ) -> gtk::ColumnViewColumn {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_, item| {
                let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let cell = gtk::Box::new(gtk::Orientation::Horizontal, 9);
                let icon = gtk::Box::builder()
                    .valign(gtk::Align::Center)
                    .visible(false)
                    .build();
                let label = gtk::Label::builder()
                    .xalign(if end.is_some() { 1.0 } else { 0.0 })
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .hexpand(true)
                    .build();
                if let Some(class) = end {
                    label.add_css_class("file-meta");
                    label.add_css_class(class);
                }
                cell.append(&icon);
                cell.append(&label);
                pane.row_controllers(&cell, item);
                item.set_child(Some(&cell));
            }
        ));
        let text = Rc::new(text);
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let (Some(obj), Some(cell)) = (
                item.item().and_downcast::<EntryObject>(),
                item.child().and_downcast::<gtk::Box>(),
            ) else {
                return;
            };
            let (value, icon_name) = text(obj.entry());
            // İlk çocuk simge kutusu, son çocuk etiket (bkz. setup).
            if let Some(icon) = cell.first_child() {
                icon.set_visible(icon_name.is_some());
                let mut classes = vec!["file-icon"];
                classes.extend(icon_name.unwrap_or_default().split_whitespace());
                icon.set_css_classes(&classes);
            }
            if let Some(label) = cell.last_child().and_downcast::<gtk::Label>() {
                label.set_label(&value);
                label.set_tooltip_text(icon_name.is_some().then_some(value.as_str()));
            }
        });
        gtk::ColumnViewColumn::new(Some(title), Some(factory))
    }

    fn row_controllers(&self, cell: &gtk::Box, item: &gtk::ListItem) {
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            #[weak]
            item,
            #[weak]
            cell,
            move |gesture, _, x, y| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                pane.select_position(item.position());
                pane.popup_menu(cell.upcast_ref(), x, y);
            }
        ));
        cell.add_controller(click);

        let drag = gtk::DragSource::builder()
            .actions(gdk::DragAction::COPY)
            .build();
        drag.connect_prepare(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            #[weak]
            item,
            #[upgrade_or]
            None,
            move |_, _, _| {
                pane.select_position(item.position());
                pane.location()?;
                Some(gdk::ContentProvider::for_value(&pane.to_value()))
            }
        ));
        drag.connect_drag_begin(glib::clone!(
            #[weak]
            cell,
            move |source, _| {
                let icon = gtk::WidgetPaintable::new(Some(&cell));
                source.set_icon(Some(&icon), 0, 0);
            }
        ));
        cell.add_controller(drag);
    }

    /// Öğe seçili değilse yalnızca onu seçer (seçiliyse çoklu seçim kalır).
    fn select_position(&self, position: u32) {
        if let Some(selection) = self.imp().selection.get()
            && position != gtk::INVALID_LIST_POSITION
            && !selection.is_selected(position)
        {
            selection.select_item(position, true);
        }
    }

    fn popup_menu(&self, widget: &gtk::Widget, x: f64, y: f64) {
        let Some(menu) = self.imp().menu.get() else {
            return;
        };
        if self.location().is_none() {
            return;
        }
        let point = widget
            .compute_point(self, &gtk::graphene::Point::new(x as f32, y as f32))
            .unwrap_or_else(|| gtk::graphene::Point::new(x as f32, y as f32));
        menu.set_pointing_to(Some(&gdk::Rectangle::new(
            point.x() as i32,
            point.y() as i32,
            1,
            1,
        )));
        menu.popup();
    }

    // --- Süzgeç ---

    fn setup_filter(&self) {
        let imp = self.imp();
        imp.filter_toggle.connect_toggled(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |toggle| {
                let imp = pane.imp();
                if toggle.is_active() {
                    imp.filter_entry.grab_focus();
                } else {
                    let had_text = !imp.filter_entry.text().is_empty();
                    imp.filter_entry.set_text("");
                    if had_text {
                        pane.populate();
                    }
                    if imp.filter_entry.has_focus() {
                        imp.column_view.grab_focus();
                    }
                }
            }
        ));
        imp.filter_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_| pane.populate()
        ));
        // Esc: süzgeci kapatır, listeye döner.
        imp.filter_entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_| {
                let imp = pane.imp();
                imp.filter_toggle.set_active(false);
                imp.column_view.grab_focus();
            }
        ));
        // Enter ya da ↓: ilk eşleşmeye geç.
        imp.filter_entry.connect_activate(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_| pane.focus_first_match()
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gdk::Key::Down {
                    pane.focus_first_match();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        imp.filter_entry.add_controller(keys);
    }

    fn show_filter(&self) {
        let imp = self.imp();
        imp.filter_toggle.set_active(true);
        imp.filter_entry.grab_focus();
    }

    fn focus_first_match(&self) {
        let imp = self.imp();
        if imp.model.get().is_some_and(|m| m.n_items() > 0) {
            self.select_position(0);
            imp.column_view.grab_focus();
        }
    }

    /// Klasör değişince süzgeç kapanır (eski klasörün süzgeci kafa karıştırır).
    fn reset_filter(&self) {
        self.imp().filter_toggle.set_active(false);
    }

    /// Listeyi süzer (gizli dosyalar, süzgeç) ve sıralar: önce dizinler,
    /// sonra seçili sütun.
    fn populate(&self) {
        let imp = self.imp();
        let Some(model) = imp.model.get() else {
            return;
        };
        let show_hidden = imp.hidden_toggle.is_active();
        let filter = NameFilter::new(&imp.filter_entry.text());
        let mut entries: Vec<Entry> = imp
            .entries
            .borrow()
            .iter()
            .filter(|e| show_hidden || !e.name.starts_with(b"."))
            .filter(|e| filter.as_ref().is_none_or(|f| f.matches(&e.display_name())))
            .cloned()
            .collect();
        let (column, ascending) = imp.sort.get();
        entries.sort_by_cached_key(|e| (e.kind != EntryKind::Dir, e.display_name().to_lowercase()));
        // Kararlı sıralama: eşitlerde ad sırası kalır; dizinler her zaman önce.
        match column {
            1 => entries.sort_by_key(|e| (e.kind != EntryKind::Dir, e.size)),
            2 => entries.sort_by_key(|e| (e.kind != EntryKind::Dir, e.mtime)),
            _ => {}
        }
        if !ascending {
            let dirs = entries.iter().filter(|e| e.kind == EntryKind::Dir).count();
            entries[..dirs].reverse();
            entries[dirs..].reverse();
        }
        let objects: Vec<EntryObject> = entries.into_iter().map(EntryObject::new).collect();
        model.splice(0, model.n_items(), &objects);
        self.update_actions();
        self.update_status();
    }

    fn update_status(&self) {
        let imp = self.imp();
        if imp.stack.visible_child_name().as_deref() != Some("files") {
            imp.status_label.set_label("");
            return;
        }
        let Some(model) = imp.model.get() else {
            return;
        };
        let shown: Vec<Entry> = (0..model.n_items())
            .filter_map(|i| model.item(i).and_downcast::<EntryObject>())
            .map(|o| o.entry().clone())
            .collect();
        let dirs = shown.iter().filter(|e| e.kind == EntryKind::Dir).count();
        let files = shown.len() - dirs;
        let (total, dotfiles) = {
            let entries = imp.entries.borrow();
            let dot = entries.iter().filter(|e| e.name.starts_with(b".")).count();
            (entries.len(), dot)
        };
        let hidden = if imp.hidden_toggle.is_active() {
            0
        } else {
            dotfiles
        };
        let filtered = total.saturating_sub(hidden + shown.len());
        let selected = self.selected_entries().len();
        let mut text = format!("{dirs} klasör, {files} dosya");
        if selected > 0 {
            text.push_str(&format!(" · {selected} seçili"));
        }
        let mut notes = Vec::new();
        if hidden > 0 {
            notes.push(format!("{hidden} gizli"));
        }
        if filtered > 0 {
            notes.push(format!("{filtered} süzgeç dışında"));
        }
        if !notes.is_empty() {
            text.push_str(&format!(" ({})", notes.join(", ")));
        }
        imp.status_label.set_label(&text);
    }

    fn update_actions(&self) {
        let ready = self.is_ready();
        let selected = if ready {
            self.selected_entries()
        } else {
            Vec::new()
        };
        let one_dir = matches!(selected.as_slice(), [e] if e.kind == EntryKind::Dir);
        let one_file = matches!(selected.as_slice(), [e] if e.kind == EntryKind::File);
        // Bağlantının izni hedefinkidir; karışıklık olmasın diye sunulmaz.
        let permissions =
            !selected.is_empty() && selected.iter().all(|e| !e.link && e.mode.is_some());
        let selected = selected.len();
        for (name, enabled) in [
            ("pane.up", ready),
            ("pane.home", ready),
            ("pane.refresh", ready || self.location().is_some()),
            ("pane.new-folder", ready),
            ("pane.open", one_dir),
            ("pane.rename", selected == 1),
            ("pane.delete", selected > 0),
            ("pane.permissions", permissions),
            ("pane.copy-other", selected > 0),
            ("pane.open-local", one_file),
        ] {
            self.action_set_enabled(name, enabled);
        }
    }

    // --- Dosya işlemleri ---

    /// "Yerelde aç ve düzenle" (ADR 0019): yereldeki dosya doğrudan, uzaktaki
    /// geçici kopyasıyla açılır; uygulamayı kullanıcı seçer. Kopya her
    /// kaydedildiğinde sunucuya geri yazılır.
    fn open_locally(&self) {
        let Some(location) = self.location().filter(|_| self.is_ready()) else {
            return;
        };
        let Ok([entry]) = <[Entry; 1]>::try_from(self.selected_entries()) else {
            return;
        };
        if entry.kind != EntryKind::File {
            return;
        }
        let dir = self.dir();
        if location.is_local() {
            let path = sftp::join(&dir, &entry.name);
            self.launch(std::path::Path::new(std::ffi::OsStr::from_bytes(&path)));
            return;
        }
        let remote = sftp::join(&dir, &entry.name);
        let open = self
            .imp()
            .edits
            .borrow()
            .iter()
            .find(|e| e.is_for(&location, &remote))
            .cloned();
        if let Some(edit) = open {
            self.launch(edit.local_path());
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            async move {
                match LocalEdit::start(location, &dir, &entry).await {
                    Ok(edit) => {
                        edit.connect_modified(glib::clone!(
                            #[weak]
                            pane,
                            move |edit| pane.save_edit(edit, false)
                        ));
                        pane.launch(edit.local_path());
                        pane.imp().edits.borrow_mut().push(edit);
                    }
                    Err(e) => pane.toast(&format!("Yerelde açılamadı: {e}")),
                }
            }
        ));
    }

    /// Dosyayı açar; uygulama her seferinde sorulur (sunucudan gelen dosya
    /// türüne göre kendiliğinden bir şey çalışmasın).
    fn launch(&self, path: &std::path::Path) {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
        launcher.set_always_ask(true);
        let root = self.root().and_downcast::<gtk::Window>();
        launcher.launch(
            root.as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = pane)]
                self,
                move |result| {
                    if let Err(e) = result
                        && !e.matches(gtk::DialogError::Dismissed)
                        && !e.matches(gtk::DialogError::Cancelled)
                    {
                        pane.toast(&format!("Açılamadı: {e}"));
                    }
                }
            ),
        );
    }

    /// Yerel kopya kaydedildi: sunucuya yaz. Sunucudaki dosya bu arada
    /// değiştiyse sorulur.
    fn save_edit(&self, edit: &LocalEdit, force: bool) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            #[strong]
            edit,
            async move {
                let name = edit.display_name();
                match edit.upload(force).await {
                    Ok(Upload::Done) => {
                        pane.toast(&format!("“{name}” sunucuya kaydedildi"));
                        if pane.is_ready() {
                            pane.reload();
                        }
                    }
                    Ok(Upload::Unchanged) => {}
                    Ok(Upload::RemoteChanged) => {
                        let dialog = ConfirmDialog::new(
                            "!",
                            Tone::Warn,
                            "Sunucudaki dosya değişti",
                            &format!(
                                "“{name}” sen düzenlerken sunucuda da değişti. \
                                 Senin kopyan yüklenirse oradaki değişiklik kaybolur."
                            ),
                        );
                        dialog.add_response("cancel", "Yükleme", Look::Plain);
                        dialog.add_response("overwrite", "Yine de yükle", Look::Danger);
                        if dialog.choose(&pane).await == "overwrite" {
                            pane.save_edit(&edit, true);
                        }
                    }
                    Err(e) => pane.toast(&format!("“{name}” sunucuya kaydedilemedi: {e}")),
                }
            }
        ));
    }

    fn ask_new_folder(&self) {
        let Some(location) = self.location().filter(|_| self.is_ready()) else {
            return;
        };
        let dir = self.dir();
        dialogs::ask_name(
            self,
            "Yeni klasör",
            "",
            "Oluştur",
            "",
            |name| sftp::safe_local_name(name.trim().as_bytes()).is_some(),
            glib::clone!(
                #[weak(rename_to = pane)]
                self,
                move |name| {
                    let path = sftp::join(&dir, name.trim().as_bytes());
                    let location = location.clone();
                    glib::spawn_future_local(glib::clone!(
                        #[weak]
                        pane,
                        async move {
                            match location.mkdir(&path).await {
                                Ok(()) => pane.after_change(),
                                Err(e) => pane.toast(&format!("Klasör oluşturulamadı: {e}")),
                            }
                        }
                    ));
                }
            ),
        );
    }

    fn ask_rename(&self) {
        let Some(location) = self.location() else {
            return;
        };
        let entries = self.selected_entries();
        let [entry] = entries.as_slice() else {
            return;
        };
        let entry = entry.clone();
        let dir = self.dir();
        let old = entry.display_name();
        let initial = old.clone();
        dialogs::ask_name(
            self,
            "Yeniden adlandır",
            "",
            "Adlandır",
            &initial,
            move |name| {
                let name = name.trim();
                name != old && sftp::safe_local_name(name.as_bytes()).is_some()
            },
            glib::clone!(
                #[weak(rename_to = pane)]
                self,
                move |name| {
                    let from = sftp::join(&dir, &entry.name);
                    let to = sftp::join(&dir, name.trim().as_bytes());
                    let location = location.clone();
                    glib::spawn_future_local(glib::clone!(
                        #[weak]
                        pane,
                        async move {
                            match location.rename(&from, &to).await {
                                Ok(()) => pane.after_change(),
                                Err(e) => pane.toast(&format!("Adlandırılamadı: {e}")),
                            }
                        }
                    ));
                }
            ),
        );
    }

    /// İzinler (chmod): okuma/yazma/çalıştırma kutuları ve sekizlik değer
    /// birbirini izler. Birden çok öğede hepsine aynı izin uygulanır;
    /// klasörlerin içi değişmez.
    fn ask_permissions(&self) {
        use domain::permissions::{self, WHAT, WHO};
        let Some(location) = self.location() else {
            return;
        };
        let entries: Vec<Entry> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.link && e.mode.is_some())
            .collect();
        let Some(first) = entries.first() else {
            return;
        };
        let initial = first.mode.unwrap_or(0) & permissions::MASK;
        let body = match entries.as_slice() {
            [one] => format!(
                "“{}” · şu an {} ({})",
                one.display_name(),
                permissions::octal(initial),
                permissions::symbolic(initial)
            ),
            many => format!("{} öğeye aynı izinler uygulanır.", many.len()),
        };
        let dialog = ConfirmDialog::new("⚿", Tone::Neutral, "İzinler", &body);
        let grid = gtk::Grid::builder()
            .row_spacing(6)
            .column_spacing(14)
            .css_classes(["dialog-box", "perm-grid"])
            .build();
        for (what, title) in WHAT.iter().enumerate() {
            grid.attach(
                &gtk::Label::builder()
                    .label(*title)
                    .css_classes(["caption-label"])
                    .build(),
                what as i32 + 1,
                0,
                1,
                1,
            );
        }
        let mut checks = Vec::with_capacity(9);
        for (who, title) in WHO.iter().enumerate() {
            grid.attach(
                &gtk::Label::builder()
                    .label(*title)
                    .xalign(0.0)
                    .hexpand(true)
                    .build(),
                0,
                who as i32 + 1,
                1,
                1,
            );
            for (what, action) in WHAT.iter().enumerate() {
                let check = gtk::CheckButton::builder()
                    .halign(gtk::Align::Center)
                    .active(initial & permissions::bit(who, what) != 0)
                    .tooltip_text(format!("{title} · {action}"))
                    .build();
                grid.attach(&check, what as i32 + 1, who as i32 + 1, 1, 1);
                checks.push((permissions::bit(who, what), check));
            }
        }
        dialog.add_extra(&grid);
        let entry = gtk::Entry::builder()
            .text(permissions::octal(initial))
            .max_length(3)
            .width_chars(5)
            .activates_default(true)
            .css_classes(["dialog-mono"])
            .build();
        let symbolic = gtk::Label::builder()
            .label(permissions::symbolic(initial))
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["dialog-mono", "dim-label"])
            .build();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.append(&gtk::Label::new(Some("Sekizlik")));
        row.append(&entry);
        row.append(&symbolic);
        dialog.add_extra(&row);
        if entries.iter().any(Entry::is_real_dir) {
            dialog.set_note("Klasörlerin içindekiler değişmez.");
        }
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response("apply", "Uygula", Look::Primary);
        dialog.set_close_response("cancel");
        let checks = Rc::new(checks);
        let syncing = Rc::new(Cell::new(false));
        // Kutular → sekizlik.
        for (_, check) in checks.iter() {
            let (checks, syncing, entry) = (checks.clone(), syncing.clone(), entry.clone());
            check.connect_toggled(move |_| {
                if syncing.replace(true) {
                    return;
                }
                let mode = checks
                    .iter()
                    .filter(|(_, c)| c.is_active())
                    .fold(0, |m, (bit, _)| m | bit);
                entry.set_text(&permissions::octal(mode));
                syncing.set(false);
            });
        }
        // Sekizlik → kutular, simge ve düğme.
        entry.connect_changed(glib::clone!(
            #[weak]
            dialog,
            #[weak]
            symbolic,
            #[strong]
            checks,
            #[strong]
            syncing,
            move |entry| match permissions::parse_octal(&entry.text()) {
                Ok(mode) => {
                    symbolic.set_label(&permissions::symbolic(mode));
                    dialog.set_error(None);
                    dialog.set_response_enabled("apply", true);
                    if !syncing.replace(true) {
                        for (bit, check) in checks.iter() {
                            check.set_active(mode & bit != 0);
                        }
                        syncing.set(false);
                    }
                }
                Err(_) => {
                    dialog.set_error(Some("Üç rakam (0–7) yaz, ör. 644 ya da 755"));
                    dialog.set_response_enabled("apply", false);
                }
            }
        ));
        let dir = self.dir();
        dialog.connect_response(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            #[weak]
            entry,
            move |_, response| {
                if response != "apply" {
                    return;
                }
                let Ok(mode) = permissions::parse_octal(&entry.text()) else {
                    return;
                };
                let (location, dir, entries) = (location.clone(), dir.clone(), entries.clone());
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    pane,
                    async move {
                        for e in &entries {
                            let path = sftp::join(&dir, &e.name);
                            if let Err(err) = location
                                .set_permissions(&path, e.mode.unwrap_or(0), mode)
                                .await
                            {
                                pane.toast(&format!(
                                    "“{}” izinleri değiştirilemedi: {err}",
                                    e.display_name()
                                ));
                                break;
                            }
                        }
                        pane.after_change();
                    }
                ));
            }
        ));
        dialog.present(Some(self));
    }

    fn ask_delete(&self) {
        let Some(location) = self.location() else {
            return;
        };
        let entries = self.selected_entries();
        if entries.is_empty() {
            return;
        }
        let body = match entries.as_slice() {
            [one] if one.is_real_dir() => format!(
                "“{}” klasörü içindekilerle birlikte silinecek. Bu geri alınamaz.",
                one.display_name()
            ),
            [one] => format!("“{}” silinecek. Bu geri alınamaz.", one.display_name()),
            many => format!("{} öğe silinecek. Bu geri alınamaz.", many.len()),
        };
        let dir = self.dir();
        dialogs::confirm(
            self,
            "Silinsin mi?",
            &body,
            "Sil",
            glib::clone!(
                #[weak(rename_to = pane)]
                self,
                move || {
                    let (location, dir, entries) = (location.clone(), dir.clone(), entries.clone());
                    glib::spawn_future_local(glib::clone!(
                        #[weak]
                        pane,
                        async move {
                            for entry in &entries {
                                if let Err(e) =
                                    location.delete(&sftp::join(&dir, &entry.name)).await
                                {
                                    pane.toast(&format!(
                                        "“{}” silinemedi: {e}",
                                        entry.display_name()
                                    ));
                                    break;
                                }
                            }
                            pane.after_change();
                        }
                    ));
                }
            ),
        );
    }

    /// İçerik değişti: yenilenir, aynı yeri gösteren panel de yenilensin.
    fn after_change(&self) {
        self.reload();
        self.emit_by_name::<()>("changed", &[]);
    }

    // --- Bırakma ---

    /// Ekran görüntüsü için (`devtools`): verilen satırları seçer; `menu`
    /// ise sağ tık menüsünü ilk seçili satırın yanında açar.
    pub(crate) fn show_sample(&self, rows: &[u32], menu: bool) {
        let Some(selection) = self.imp().selection.get() else {
            return;
        };
        selection.unselect_all();
        for row in rows {
            selection.select_item(*row, false);
        }
        if menu && let Some(first) = rows.first() {
            let y = 28.0 + 32.0 * (*first as f64 + 1.0);
            self.popup_menu(self.imp().files_scroll.upcast_ref(), 200.0, y);
        }
    }

    /// Ekran görüntüsü için: süzgeç açık ve dolu.
    pub(crate) fn show_sample_filter(&self, text: &str) {
        self.show_filter();
        self.imp().filter_entry.set_text(text);
        self.populate();
    }

    /// Ekran görüntüsü için: bağlanıyor ya da açılamadı ekranı.
    pub(crate) fn show_sample_state(&self, kind: &str) {
        if kind == "connecting" {
            self.show_loading("“web-01 · prod” sunucusuna bağlanılıyor…");
        } else {
            self.show_error(
                "Bağlanılamadı",
                "Permission denied (publickey). Anahtar ya da parola kasada değil.",
            );
        }
    }

    /// Ekran görüntüsü için: `source` buraya sürükleniyormuş gibi.
    pub(crate) fn show_sample_drop(&self, source: &FilePane) {
        self.update_drop_hint(Some(&source.to_value()));
    }

    /// Bırakma hedefi şeridi: "N öğeyi <dizin> içine kopyala".
    fn update_drop_hint(&self, value: Option<&glib::Value>) {
        let imp = self.imp();
        let count = value.and_then(|v| {
            if let Ok(source) = v.get::<FilePane>() {
                (source != *self).then(|| source.selected_entries().len())
            } else {
                v.get::<gdk::FileList>().ok().map(|f| f.files().len())
            }
        });
        let Some(count) = count.filter(|n| *n > 0) else {
            imp.drop_hint.set_visible(false);
            return;
        };
        let mut dir = sftp::display_name(&imp.dir.borrow());
        if self.location().is_some_and(|l| l.is_local()) {
            let home = glib::home_dir().display().to_string();
            if let Some(rest) = dir.strip_prefix(&home)
                && (rest.is_empty() || rest.starts_with('/'))
            {
                dir = format!("~{rest}");
            }
        }
        imp.drop_label
            .set_label(&format!("{count} öğeyi {dir} içine kopyala"));
        imp.drop_hint.set_visible(true);
    }

    fn setup_drop(&self) {
        let target = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
        target.set_types(&[FilePane::static_type(), gdk::FileList::static_type()]);
        // Bırakmadan önce kaç öğe geleceğini göstermek için değer önden alınır.
        target.set_preload(true);
        target.connect_value_notify(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |target| pane.update_drop_hint(target.value().as_ref())
        ));
        target.connect_leave(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            move |_| pane.imp().drop_hint.set_visible(false)
        ));
        target.connect_accept(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            #[upgrade_or]
            false,
            move |_, drop| {
                // Kendi seçimini kendine bırakma kabul edilmez.
                let own = drop.drag().is_some_and(|d| {
                    d.content()
                        .value(FilePane::static_type())
                        .ok()
                        .and_then(|v| v.get::<FilePane>().ok())
                        .is_some_and(|p| p == pane)
                });
                pane.is_ready() && !own
            }
        ));
        target.connect_drop(glib::clone!(
            #[weak(rename_to = pane)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                pane.imp().drop_hint.set_visible(false);
                if let Ok(source) = value.get::<FilePane>() {
                    if source == pane {
                        return false;
                    }
                    pane.emit_by_name::<()>("transfer-requested", &[&source]);
                    return true;
                }
                if let Ok(files) = value.get::<gdk::FileList>() {
                    pane.emit_by_name::<()>("files-dropped", &[&files]);
                    return true;
                }
                false
            }
        ));
        self.imp().files_scroll.add_controller(target);
    }
}

/// Sağ tık menüsü (tuvaldeki "Dosya işlemleri"); devre dışı eylemler soluk
/// görünür. Açma çift tık/Enter, yenileme F5 ile.
fn context_menu() -> gio::Menu {
    // Tuvaldeki menüde kısayol yazmaz: boş `accel` niteliği gizler.
    let item = |glyph: &str, text: &str, action: &str| {
        let item = gio::MenuItem::new(Some(&menus::label(glyph, text)), Some(action));
        item.set_attribute_value("accel", Some(&"".to_variant()));
        item
    };
    let menu = gio::Menu::new();
    let main = gio::Menu::new();
    main.append_item(&item("→", "Karşı panele kopyala", "pane.copy-other"));
    main.append_item(&item("✎", "Yeniden adlandır…", "pane.rename"));
    main.append_item(&item("+", "Yeni klasör…", "pane.new-folder"));
    main.append_item(&item("⚿", "İzinler…", "pane.permissions"));
    let custom = gio::MenuItem::new(None, None);
    custom.set_attribute_value("custom", Some(&"open-local".to_variant()));
    main.append_item(&custom);
    menu.append_section(None, &main);
    let danger = gio::Menu::new();
    danger.append_item(&item("✕", "Sil…", "pane.delete"));
    menu.append_section(None, &danger);
    menus::tag(&menu, &[menus::PRIMARY_FIRST, menus::DANGER_LAST]);
    menu
}

/// "↗ Yerelde aç ve düzenle" ve sağında YENİ rozeti: menü modeli rozet
/// taşıyamadığı için özel satır.
fn open_local_row() -> gtk::Button {
    let content = gtk::Box::builder().spacing(0).build();
    content.append(
        &gtk::Label::builder()
            .label(menus::label("↗", "Yerelde aç ve düzenle"))
            .xalign(0.0)
            .hexpand(true)
            .build(),
    );
    content.append(
        &gtk::Label::builder()
            .label("YENİ")
            .css_classes(["new-badge"])
            .build(),
    );
    gtk::Button::builder()
        .child(&content)
        .action_name("pane.open-local")
        .css_classes(["menu-custom-row"])
        .build()
}
