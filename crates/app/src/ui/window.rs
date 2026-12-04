//! Ana pencere. Düzen `resources/ui/window.ui` içindedir; burada davranış var.
//!
//! Pencerenin işi: sekmeleri (ilki sabit "Hostlar" sayfası, diğerleri
//! oturumlar) yönetmek, eylemleri bağlamak ve bildirimleri göstermek.
//! Host listesi ve arama `HomePage`in, ayarlar `SettingsService`in işidir.

use std::cell::OnceCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{HostKey, SessionSpec};
use gtk::{gio, glib};

use super::home::HomePage;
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
        pub tab_view: TemplateChild<adw::TabView>,

        pub context: OnceCell<Rc<AppContext>>,
        pub home: OnceCell<HomePage>,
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
        win.setup_tabs();
        win.setup_home();
        win.setup_actions();
        win.follow_settings();
        win.reload_hosts();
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

    fn home(&self) -> &HomePage {
        self.imp().home.get().expect("setup_home ana sayfayı kurar")
    }

    fn toast(&self, msg: &str) {
        self.imp()
            .toast_overlay
            .add_toast(adw::Toast::builder().title(msg).timeout(6).build());
    }

    // --- Sekmeler ---

    fn setup_tabs(&self) {
        let tab_view = &self.imp().tab_view;
        // Sabit sekme (Hostlar) kapatılamaz; Ctrl+Shift+W dahil.
        tab_view.connect_close_page(|tv, page| {
            if page.is_pinned() {
                tv.close_page_finish(page, false);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        tab_view.connect_selected_page_notify(|tv| {
            if let Some(page) = tv.selected_page() {
                page.child().grab_focus();
            }
        });
    }

    fn setup_home(&self) {
        let home = HomePage::new(&self.ctx().hosts, &self.ctx().library);
        home.connect_session_requested(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, spec| win.open_session(spec)
        ));
        home.connect_toast(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, msg| win.toast(msg)
        ));

        let tab_view = &self.imp().tab_view;
        let tab = tab_view.append_pinned(&home);
        tab.set_title("Hostlar");
        tab.set_icon(Some(&gio::ThemedIcon::new("network-server-symbolic")));
        tab_view.set_selected_page(&tab);
        let _ = self.imp().home.set(home);
    }

    fn show_home(&self) {
        let tab_view = &self.imp().tab_view;
        let tab = tab_view.page(self.home());
        tab_view.set_selected_page(&tab);
    }

    fn reload_hosts(&self) {
        match self.ctx().hosts.reload() {
            Ok(warnings) => {
                if let Some(first) = warnings.first() {
                    let more = warnings.len() - 1;
                    let suffix = if more > 0 {
                        format!(" (+{more} uyarı)")
                    } else {
                        String::new()
                    };
                    self.toast(&format!("ssh config: {first}{suffix}"));
                }
            }
            Err(e) => {
                tracing::warn!("~/.ssh/config okunamadı: {e}");
                self.toast(&format!("~/.ssh/config okunamadı: {e}"));
            }
        }
    }

    // --- Oturumlar ---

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

    /// Seçili sekme bir oturumsa onu döner (Hostlar sekmesinde `None`).
    fn current_session(&self) -> Option<TerminalPage> {
        self.imp().tab_view.selected_page()?.child().downcast().ok()
    }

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
        self.ctx().library.connect_save_failed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, msg| win.toast(&format!("Host bilgileri kaydedilemedi: {msg}"))
        ));
    }

    // --- Eylemler (adlar ve kısayollar: src/actions.rs) ---

    fn setup_actions(&self) {
        let entries = [
            gio::ActionEntry::builder(win::PREFERENCES)
                .activate(|w: &Self, _, _| {
                    PreferencesDialog::new(&w.ctx().settings).present(Some(w));
                })
                .build(),
            gio::ActionEntry::builder(win::SEARCH)
                .activate(|w: &Self, _, _| {
                    w.show_home();
                    w.home().focus_search();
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
                    if let Some(page) = w.current_session() {
                        page.restart();
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::COPY)
                .activate(|w: &Self, _, _| {
                    if let Some(page) = w.current_session() {
                        page.copy_selection();
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::PASTE)
                .activate(|w: &Self, _, _| {
                    if let Some(page) = w.current_session() {
                        page.paste();
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::NEW_HOST)
                .activate(|w: &Self, _, _| {
                    w.show_home();
                    w.home().edit_host(None);
                })
                .build(),
            gio::ActionEntry::builder(win::EDIT_HOST)
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|w: &Self, _, param| {
                    let key = param
                        .and_then(|p| p.get::<String>())
                        .and_then(|t| HostKey::from_token(&t));
                    if let Some(key) = key {
                        w.show_home();
                        w.home().edit_host(Some(key));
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
