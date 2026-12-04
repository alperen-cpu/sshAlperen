//! Ana pencere. Düzen `resources/ui/window.ui` içindedir; burada davranış var.

use std::cell::OnceCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{Destination, HostEntry, SessionSpec};
use gtk::{gio, glib};

use super::host_object::HostObject;
use super::preferences::PreferencesDialog;
use super::terminal_page::TerminalPage;
use crate::actions::win;
use crate::context::AppContext;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/window.ui")]
    pub struct Window {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub split_view: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub host_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub tab_view: TemplateChild<adw::TabView>,

        pub context: OnceCell<Rc<AppContext>>,
        pub hosts: OnceCell<gio::ListStore>,
        pub filtered: OnceCell<gtk::FilterListModel>,
        pub filter: OnceCell<gtk::CustomFilter>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Window {
        const NAME: &'static str = "SshAlperenWindow";
        type Type = super::Window;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for Window {}
    impl WidgetImpl for Window {}
    impl WindowImpl for Window {}
    impl ApplicationWindowImpl for Window {}
    impl AdwApplicationWindowImpl for Window {}
}

glib::wrapper! {
    pub struct Window(ObjectSubclass<imp::Window>)
        @extends adw::ApplicationWindow, gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
            gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl Window {
    pub fn new(app: &adw::Application, ctx: Rc<AppContext>) -> Self {
        let win: Self = glib::Object::builder().property("application", app).build();
        let _ = win.imp().context.set(ctx);
        win.setup_host_list();
        win.setup_tabs();
        win.setup_actions();
        win.reload_hosts();
        win.follow_settings();
        for warning in &win.ctx().startup_warnings {
            win.toast(warning);
        }
        win
    }

    fn ctx(&self) -> &AppContext {
        self.imp()
            .context
            .get()
            .expect("Window::new bağlamı ayarlar")
    }

    fn toast(&self, msg: &str) {
        self.imp()
            .toast_overlay
            .add_toast(adw::Toast::builder().title(msg).timeout(6).build());
    }

    // --- Host listesi ---

    fn setup_host_list(&self) {
        let imp = self.imp();
        let hosts = gio::ListStore::new::<HostObject>();
        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or]
            true,
            move |obj| {
                let query = win.imp().search_entry.text();
                obj.downcast_ref::<HostObject>()
                    .is_some_and(|h| h.entry().matches(&query))
            }
        ));
        let filtered = gtk::FilterListModel::new(Some(hosts.clone()), Some(filter.clone()));

        imp.host_list.bind_model(Some(&filtered), |obj| {
            let host = obj
                .downcast_ref::<HostObject>()
                .expect("liste yalnızca HostObject içerir");
            host_row(host.entry()).upcast()
        });
        imp.host_list.set_placeholder(Some(
            &gtk::Label::builder()
                .label("~/.ssh/config içinde host yok")
                .css_classes(["dim-label"])
                .margin_top(24)
                .wrap(true)
                .build(),
        ));

        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak]
            filter,
            move |_| filter.changed(gtk::FilterChange::Different)
        ));
        imp.search_entry.connect_activate(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.quick_connect()
        ));
        imp.host_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, row| {
                if let Some(host) = win.filtered_host(row.index()) {
                    win.open_session(SessionSpec::Ssh(Destination::Alias(
                        host.entry().alias.clone(),
                    )));
                }
            }
        ));

        let _ = imp.hosts.set(hosts);
        let _ = imp.filtered.set(filtered);
        let _ = imp.filter.set(filter);
    }

    fn filtered_host(&self, index: i32) -> Option<HostObject> {
        let index = u32::try_from(index).ok()?;
        self.imp().filtered.get()?.item(index).and_downcast()
    }

    fn reload_hosts(&self) {
        let loaded = store::paths::ssh_dir()
            .map_err(|e| e.to_string())
            .and_then(|dir| ssh_config::load(&dir.join("config"), &dir).map_err(|e| e.to_string()));
        let result = match loaded {
            Ok(result) => result,
            Err(e) => {
                tracing::warn!("~/.ssh/config okunamadı: {e}");
                self.toast(&format!("~/.ssh/config okunamadı: {e}"));
                return;
            }
        };
        for w in &result.warnings {
            tracing::warn!("ssh config: {w}");
        }
        if let Some(first) = result.warnings.first() {
            let more = result.warnings.len() - 1;
            let suffix = if more > 0 {
                format!(" (+{more} uyarı)")
            } else {
                String::new()
            };
            self.toast(&format!("ssh config: {first}{suffix}"));
        }
        if let Some(store) = self.imp().hosts.get() {
            let objects: Vec<HostObject> = result.hosts.into_iter().map(HostObject::new).collect();
            store.remove_all();
            store.extend_from_slice(&objects);
        }
    }

    /// Arama kutusunda Enter: ilk eşleşen host'a, yoksa yazılan adrese bağlan.
    fn quick_connect(&self) {
        let entry = &self.imp().search_entry;
        let query = entry.text().trim().to_string();
        if query.is_empty() {
            return;
        }
        let spec = match self.filtered_host(0) {
            Some(host) => SessionSpec::Ssh(Destination::Alias(host.entry().alias.clone())),
            None => match Destination::parse_address(&query) {
                Ok(dest) => SessionSpec::Ssh(dest),
                Err(e) => {
                    entry.error_bell();
                    self.toast(&format!("Geçersiz adres: {e}"));
                    return;
                }
            },
        };
        entry.set_text("");
        self.open_session(spec);
    }

    // --- Sekmeler ---

    fn setup_tabs(&self) {
        let imp = self.imp();
        imp.tab_view.connect_n_pages_notify(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |tv| {
                let name = if tv.n_pages() == 0 { "empty" } else { "tabs" };
                win.imp().content_stack.set_visible_child_name(name);
            }
        ));
        imp.tab_view.connect_selected_page_notify(|tv| {
            if let Some(page) = tv.selected_page() {
                page.child().grab_focus();
            }
        });
    }

    fn open_session(&self, spec: SessionSpec) {
        let ctx = self.ctx();
        let command = spec.command(&ctx.programs);
        let page = TerminalPage::new(spec, command, &ctx.settings.get().terminal);
        let tab_view = &self.imp().tab_view;
        let tab = tab_view.append(&page);
        tab.set_title(&page.title());
        page.connect_state_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |page| win.on_session_state_changed(page)
        ));
        tab_view.set_selected_page(&tab);
        page.start();
        page.grab_focus();
    }

    fn on_session_state_changed(&self, page: &TerminalPage) {
        let tab_view = &self.imp().tab_view;
        let tab = tab_view.page(page);
        let state = page.state();
        if state.closes_tab() {
            tab_view.close_page(&tab);
        } else if state.is_finished() {
            tab.set_indicator_icon(Some(&gio::ThemedIcon::new("network-offline-symbolic")));
            tab.set_indicator_tooltip("Bağlantı kapalı. Yeniden bağlanmak için Enter");
        } else {
            tab.set_indicator_icon(None::<&gio::Icon>);
        }
    }

    fn current_page(&self) -> Option<TerminalPage> {
        self.imp().tab_view.selected_page()?.child().downcast().ok()
    }

    // --- Eylemler (adlar ve kısayollar: src/actions.rs) ---

    // --- Ayarlar ---

    /// Ayar değişince açık terminallere uygula; kayıt hatasını göster.
    fn follow_settings(&self) {
        let settings = &self.ctx().settings;
        settings.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |service| {
                let terminal = service.get().terminal;
                let tab_view = &win.imp().tab_view;
                for i in 0..tab_view.n_pages() {
                    if let Ok(page) = tab_view.nth_page(i).child().downcast::<TerminalPage>() {
                        page.apply_settings(&terminal);
                    }
                }
            }
        ));
        settings.connect_save_failed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, msg| win.toast(&format!("Ayarlar kaydedilemedi: {msg}"))
        ));
    }

    fn setup_actions(&self) {
        let entries = [
            gio::ActionEntry::builder(win::PREFERENCES)
                .activate(|w: &Self, _, _| {
                    PreferencesDialog::new(&w.ctx().settings).present(Some(w));
                })
                .build(),
            gio::ActionEntry::builder(win::SEARCH)
                .activate(|w: &Self, _, _| {
                    w.imp().split_view.set_show_sidebar(true);
                    w.imp().search_entry.grab_focus();
                })
                .build(),
            gio::ActionEntry::builder(win::LOCAL_TAB)
                .activate(|w: &Self, _, _| w.open_session(SessionSpec::LocalShell))
                .build(),
            gio::ActionEntry::builder(win::CLOSE_TAB)
                .activate(|w: &Self, _, _| {
                    let tab_view = &w.imp().tab_view;
                    if let Some(tab) = tab_view.selected_page() {
                        tab_view.close_page(&tab);
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::RECONNECT)
                .activate(|w: &Self, _, _| {
                    if let Some(page) = w.current_page() {
                        page.restart();
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::COPY)
                .activate(|w: &Self, _, _| {
                    if let Some(page) = w.current_page() {
                        page.copy_selection();
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::PASTE)
                .activate(|w: &Self, _, _| {
                    if let Some(page) = w.current_page() {
                        page.paste();
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::RELOAD_HOSTS)
                .activate(|w: &Self, _, _| w.reload_hosts())
                .build(),
        ];
        self.add_action_entries(entries);
    }
}

fn host_row(entry: &HostEntry) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(entry.alias.as_str())
        .subtitle(entry.subtitle())
        .activatable(true)
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("network-server-symbolic"));
    row
}
