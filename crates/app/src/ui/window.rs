//! Ana pencere. Düzen `resources/ui/window.ui` içindedir; burada davranış var.
//!
//! Pencerenin işi: sekmeleri (ilki sabit "Hostlar" sayfası, diğerleri
//! oturumlar) yönetmek, eylemleri bağlamak ve bildirimleri göstermek.
//! Oturum sekmesi bir `SessionGroup`tur: bölünmüş ekranda birden çok oturum
//! taşıyabilir; son bölme kapanınca sekme de kapanır.
//! Host listesi ve arama `HomePage`in, ayarlar `SettingsService`in işidir.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::askpass::AskpassPlan;
use domain::{Credential, HostKey, IdentityFile, SessionSpec, SessionState, VaultData};
use gtk::{gio, glib};

use super::home::HomePage;
use super::host_card::os_icon_name;
use super::preferences::PreferencesDialog;
use super::session_group::SessionGroup;
use super::terminal_page::TerminalPage;
use super::vault_ui;
use crate::actions::win;
use crate::context::AppContext;
use crate::model::ssh_keys::KeyTools;
use crate::model::{askpass, os_probe};

/// Yeni oturumun yeri.
#[derive(Debug, Clone)]
enum Placement {
    Tab,
    /// Bu sekmedeki odaktaki oturumun sağına (`Horizontal`) ya da altına.
    Split(SessionGroup, gtk::Orientation),
}

/// Kasadan bir oturuma verilenler.
#[derive(Debug, Default)]
struct SessionSecrets {
    /// Sürecin ortamına eklenecekler (askpass).
    env: Vec<String>,
    token: Option<String>,
    /// Geçici anahtar dosyası; sekme kapanınca silinir.
    key_file: Option<std::path::PathBuf>,
}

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
        /// Açık bağlantılar için onay verildi; pencere artık sormadan kapanır.
        pub allow_close: Cell<bool>,
        /// `~/.ssh` izleyicisi; pencere yaşadıkça tutulmalı.
        pub config_monitor: OnceCell<gio::FileMonitor>,
        /// En son seçilen oturum sekmesi ("Yan bölmede aç" buraya açar).
        pub last_group: std::cell::RefCell<glib::WeakRef<SessionGroup>>,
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
        win.confirm_close_with_live_sessions();
        win.reload_hosts();
        win.watch_ssh_config();
        win.setup_host_key_prompt();
        for warning in &win.ctx().startup_warnings {
            win.toast(warning);
        }
        // Kasa yalnızca açılışta sorulur; vazgeçilirse oturumlar kasasız açılır.
        glib::idle_add_local_once(glib::clone!(
            #[weak]
            win,
            move || win.unlock_vault_at_startup()
        ));
        win
    }

    fn unlock_vault_at_startup(&self) {
        let vault = &self.ctx().vault;
        if vault.exists() && !vault.is_unlocked() {
            vault_ui::unlock(self, vault, None, None, |_| {});
        }
    }

    /// `ssh`nin bilinmeyen host anahtarı sorusu terminal yerine bu pencerede
    /// sorulur (ADR 0008). Parmak izi kopyalanabilir; cevap yalnızca
    /// kullanıcının seçimidir.
    fn setup_host_key_prompt(&self) {
        let Some(server) = &self.ctx().askpass else {
            return;
        };
        let win = self.downgrade();
        server.set_host_key_handler(Rc::new(move |question| {
            let win = win.clone();
            Box::pin(async move {
                match win.upgrade() {
                    Some(win) => host_key_dialog(&win, &question).await,
                    None => false,
                }
            })
        }));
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
        // Sabit sekme (Hostlar) kapatılamaz; Ctrl+Shift+W dahil. Bağlantısı
        // açık bir sekme kapatılmadan önce onay istenir.
        tab_view.connect_close_page(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |tv, page| {
                if page.is_pinned() {
                    tv.close_page_finish(page, false);
                    return glib::Propagation::Stop;
                }
                let live = page
                    .child()
                    .downcast::<SessionGroup>()
                    .is_ok_and(|g| g.pages().iter().any(TerminalPage::is_live));
                if !live {
                    return glib::Propagation::Proceed;
                }
                win.ask_close_tab(page);
                glib::Propagation::Stop
            }
        ));
        tab_view.connect_selected_page_notify(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |tv| {
                if let Some(page) = tv.selected_page() {
                    if let Ok(group) = page.child().downcast::<SessionGroup>() {
                        win.imp().last_group.replace(group.downgrade());
                    }
                    page.child().grab_focus();
                }
                win.update_split_actions();
            }
        ));
    }

    fn setup_home(&self) {
        let ctx = self.ctx();
        let tools = KeyTools {
            programs: ctx.programs.clone(),
            askpass: ctx.askpass.clone(),
        };
        let home = HomePage::new(&ctx.hosts, &ctx.library, &ctx.vault, tools);
        home.connect_session_requested(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, spec, split| {
                let group = split
                    .then(|| win.imp().last_group.borrow().upgrade())
                    .flatten()
                    .filter(|g| g.parent().is_some());
                let placement = match group {
                    Some(group) => Placement::Split(group, gtk::Orientation::Horizontal),
                    None => Placement::Tab,
                };
                win.open_session_in(spec, placement);
            }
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

    fn ask_close_tab(&self, page: &adw::TabPage) {
        let dialog = adw::AlertDialog::builder()
            .heading("Bağlantı kapatılsın mı?")
            .body(format!("“{}” sekmesinde açık bağlantı var.", page.title()))
            .default_response("close")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Vazgeç"), ("close", "Kapat")]);
        dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = win)]
                self,
                #[weak]
                page,
                move |_, response| {
                    win.imp()
                        .tab_view
                        .close_page_finish(&page, response == "close");
                }
            ),
        );
        dialog.present(Some(self));
    }

    /// Açık bağlantı varken pencere kapatılmadan önce onay ister.
    fn confirm_close_with_live_sessions(&self) {
        self.connect_close_request(|win| {
            let live = win.live_session_count();
            if live == 0 || win.imp().allow_close.get() {
                return glib::Propagation::Proceed;
            }
            let dialog = adw::AlertDialog::builder()
                .heading("Çıkılsın mı?")
                .body(format!("{live} bağlantı açık; hepsi kapanacak."))
                .default_response("quit")
                .close_response("cancel")
                .build();
            dialog.add_responses(&[("cancel", "Vazgeç"), ("quit", "Çık")]);
            dialog.set_response_appearance("quit", adw::ResponseAppearance::Destructive);
            dialog.connect_response(
                Some("quit"),
                glib::clone!(
                    #[weak]
                    win,
                    move |_, _| {
                        win.imp().allow_close.set(true);
                        win.close();
                    }
                ),
            );
            dialog.present(Some(win));
            glib::Propagation::Stop
        });
    }

    fn groups(&self) -> Vec<SessionGroup> {
        let tab_view = &self.imp().tab_view;
        (0..tab_view.n_pages())
            .filter_map(|i| tab_view.nth_page(i).child().downcast::<SessionGroup>().ok())
            .collect()
    }

    /// Bütün sekmelerdeki bütün oturumlar (bölmeler dahil).
    fn sessions(&self) -> Vec<TerminalPage> {
        self.groups().iter().flat_map(SessionGroup::pages).collect()
    }

    fn group_of(page: &TerminalPage) -> Option<SessionGroup> {
        page.ancestor(SessionGroup::static_type()).and_downcast()
    }

    /// Seçili sekme bir oturum sekmesiyse onun grubu.
    fn current_group(&self) -> Option<SessionGroup> {
        self.imp().tab_view.selected_page()?.child().downcast().ok()
    }

    fn live_session_count(&self) -> usize {
        self.sessions().iter().filter(|p| p.is_live()).count()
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

    /// `~/.ssh/config` (ve `config.d` gibi `config` ile başlayan dosyalar)
    /// değişince host listesi kendiliğinden yenilenir. Editörler dosyayı
    /// birkaç adımda yazdığı için kısa bir bekleme ile tek kez okunur.
    fn watch_ssh_config(&self) {
        const DEBOUNCE: Duration = Duration::from_millis(400);
        let Ok(dir) = store::paths::ssh_dir() else {
            return;
        };
        let monitor = match gio::File::for_path(&dir)
            .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        {
            Ok(m) => m,
            Err(e) => {
                tracing::debug!("~/.ssh izlenemiyor: {e}");
                return;
            }
        };
        let pending = Rc::new(Cell::new(None::<glib::SourceId>));
        let win = self.downgrade();
        monitor.connect_changed(move |_, file, other, _| {
            let is_config = |f: Option<&gio::File>| {
                f.and_then(|f| f.basename())
                    .is_some_and(|n| n.to_string_lossy().starts_with("config"))
            };
            if !is_config(Some(file)) && !is_config(other) {
                return;
            }
            if let Some(old) = pending.take() {
                old.remove();
            }
            let (win, pending_inner) = (win.clone(), pending.clone());
            pending.set(Some(glib::timeout_add_local_once(DEBOUNCE, move || {
                pending_inner.take();
                if let Some(win) = win.upgrade() {
                    win.reload_hosts();
                }
            })));
        });
        let _ = self.imp().config_monitor.set(monitor);
    }

    // --- Oturumlar ---

    /// Oturum açar. Kasa kilitliyse (açılışta açılmadıysa) yeniden sorulmaz;
    /// kasadaki bilgiler kullanılmaz, ssh gerekirse terminalde sorar.
    fn open_session(&self, spec: SessionSpec) {
        self.open_session_in(spec, Placement::Tab);
    }

    fn open_session_in(&self, spec: SessionSpec, placement: Placement) {
        if matches!(spec, SessionSpec::LocalShell) {
            return self.start_session(spec, SessionSecrets::default(), placement);
        }
        let ctx = self.ctx();
        let found = spec.host().and_then(|key| {
            let data = ctx.vault.data()?;
            let credential = data.credential(key)?.clone();
            Some((data, credential))
        });
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = win)]
            self,
            async move {
                // Kasadan anahtar verilmeyecekse hostun anahtar dosyası
                // denetlenir: izinleri açıksa ssh onu sessizce yok sayar.
                let vault_key = found.as_ref().is_some_and(|(_, c)| c.key.is_some());
                if !vault_key && let Some(identity) = spec.identity() {
                    let file = gio::File::for_path(expand_home(identity.as_str()));
                    if let Some(problem) = crate::model::ssh_keys::file_problem(&file).await {
                        win.toast(&format!(
                            "{}; ssh onu kullanamayacak. Hostu düzenleyip \"Anahtarlığa aktar\" de.",
                            problem.title()
                        ));
                    }
                }
                let (spec, secrets) = win.session_secrets(spec, found).await;
                win.start_session(spec, secrets, placement);
            }
        ));
    }

    /// Oturumu askpass köprüsüne kaydeder (host anahtarı sorusu için her ssh
    /// oturumu) ve kasadaki kimlik bilgilerini hazırlar (ADR 0008).
    async fn session_secrets(
        &self,
        mut spec: SessionSpec,
        found: Option<(VaultData, Credential)>,
    ) -> (SessionSpec, SessionSecrets) {
        let ctx = self.ctx();
        let mut secrets = SessionSecrets::default();
        let mut plan = AskpassPlan::default();
        let Some((data, credential)) = found else {
            if let Some(server) = &ctx.askpass {
                let (env, token) = server.register(plan);
                secrets.env = env;
                secrets.token = Some(token);
            }
            return (spec, secrets);
        };
        let (data, credential) = (&data, &credential);

        // Anahtar: çalışma dizinine (bellekte, 0700) geçici dosya olarak
        // yazılır; sekme kapanınca silinir.
        if let Some(key) = credential.key.as_ref().and_then(|id| data.key(id))
            && let Some(dir) = store::runtime::process_dir()
        {
            let path = dir.join(format!("key-{}", glib::uuid_string_random()));
            let text = domain::keygen::normalize_private_key(key.private_key.expose());
            let written = store::secure_fs::create_private_new(&path, text.as_bytes())
                .map_err(|e| tracing::warn!("geçici anahtar yazılamadı: {e}"))
                .is_ok();
            match path.to_str().map(IdentityFile::new) {
                Some(Ok(file)) if written => {
                    if let Some(pass) = &key.passphrase {
                        plan = plan.with_passphrase(file.as_str(), pass.clone());
                    }
                    spec = spec.with_identity(file);
                    secrets.key_file = Some(path);
                }
                _ => {
                    let _ = store::secure_fs::remove_private(&path);
                }
            }
        }

        // Hostun kendi anahtar dosyasının parolası (yol ssh'nin gösterdiği
        // biçimde: ~ açılmış).
        if let Some(pass) = &credential.key_passphrase
            && secrets.key_file.is_none()
            && let Some(identity) = spec.identity()
        {
            plan = plan.with_passphrase(&expand_home(identity.as_str()), pass.clone());
        }

        if let Some(password) = &credential.password {
            let target = match spec.resolve_command(&ctx.programs) {
                Some(cmd) => askpass::resolve_target(&cmd).await,
                None => None,
            };
            match target {
                Some(t) => plan = plan.with_password(&t.user, &t.host, password.clone()),
                None => tracing::debug!("parola hedefi çözülemedi; terminalde sorulacak"),
            }
        }

        if let Some(server) = &ctx.askpass {
            let (env, token) = server.register(plan);
            secrets.env = env;
            secrets.token = Some(token);
        }
        (spec, secrets)
    }

    /// Oturumu başlatır; `secrets` kasadan gelen ortam ve temizlikler.
    fn start_session(&self, spec: SessionSpec, secrets: SessionSecrets, placement: Placement) {
        let ctx = self.ctx();
        // Bağlantı paylaşımı yalnızca algılama gerekecekse açılır.
        let control = self
            .os_probe_target(&spec)
            .and_then(|_| os_probe::new_control_socket());
        let command = spec.command(&ctx.programs, control.as_ref());
        let page = TerminalPage::new(spec, command, &ctx.settings.get().terminal);
        page.set_env(secrets.env);
        if let Some(token) = secrets.token {
            let ctx = Rc::clone(self.imp().context.get().expect("new() bağlamı kurar"));
            let rearm_ctx = Rc::clone(&ctx);
            let rearm_token = token.clone();
            page.add_restart_hook(move || {
                if let Some(server) = &rearm_ctx.askpass {
                    server.rearm(&rearm_token);
                }
            });
            page.add_cleanup(move || {
                if let Some(server) = &ctx.askpass {
                    server.unregister(&token);
                }
            });
        }
        if let Some(path) = secrets.key_file {
            page.add_cleanup(move || {
                let _ = store::secure_fs::remove_private(&path);
            });
        }
        page.connect_state_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |page| win.on_session_state_changed(page)
        ));
        let tab_view = &self.imp().tab_view;
        let group = match placement {
            // Sekme bu arada kapandıysa yeni sekmede açılır.
            Placement::Split(group, orientation) if group.parent().is_some() => {
                group.split(&page, orientation);
                group
            }
            _ => {
                let group = SessionGroup::new(&page);
                group.connect_changed(glib::clone!(
                    #[weak(rename_to = win)]
                    self,
                    move |group| win.update_tab(group)
                ));
                tab_view.append(&group);
                group
            }
        };
        self.update_tab(&group);
        tab_view.set_selected_page(&tab_view.page(&group));
        page.start();
        page.grab_focus();
        self.schedule_os_probe(&page, control);
    }

    /// Sekmenin başlığı, simgesi ve durum işareti odaktaki oturumdan gelir;
    /// bölünmüşse başlığa diğer bölmelerin sayısı eklenir.
    fn update_tab(&self, group: &SessionGroup) {
        let tab_view = &self.imp().tab_view;
        if group.parent().is_none() {
            return;
        }
        let tab = tab_view.page(group);
        let pages = group.pages();
        let Some(page) = group.focused() else {
            return;
        };
        tab.set_title(&match pages.len() {
            0 | 1 => page.title(),
            n => format!("{} +{}", page.title(), n - 1),
        });
        tab.set_tooltip(
            &pages
                .iter()
                .map(TerminalPage::title)
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let os = page
            .spec()
            .and_then(SessionSpec::host)
            .and_then(|key| self.ctx().library.get().meta(key).os());
        let icon = match (os, page.spec()) {
            (Some(os), _) => os_icon_name(os),
            (None, Some(SessionSpec::LocalShell)) => "utilities-terminal-symbolic".into(),
            (None, _) => "network-server-symbolic".into(),
        };
        tab.set_icon(Some(&gio::ThemedIcon::new(&icon)));
        if pages.iter().any(|p| p.state().is_finished()) {
            tab.set_indicator_icon(Some(&gio::ThemedIcon::new("network-offline-symbolic")));
            tab.set_indicator_tooltip("Bağlantı kapalı. Yeniden bağlanmak için Enter");
        } else {
            tab.set_indicator_icon(None::<&gio::Icon>);
        }
    }

    /// İşletim sistemi algılanacak host: host biliniyor (hızlı bağlanma
    /// değil) ve işletim sistemi henüz kayıtlı değil.
    fn os_probe_target(&self, spec: &SessionSpec) -> Option<HostKey> {
        let ctx = self.ctx();
        let key = spec.host()?.clone();
        ctx.library.get().meta(&key).os().is_none().then_some(key)
    }

    /// Oturum açılınca sunucunun işletim sistemini algılar (ADR 0006).
    /// Paylaşım soketi varsa kullanıcı giriş yapana (soket oluşana) kadar
    /// bekler; yoksa birkaç saniye sonra ayrı, etkileşimsiz bağlantıyla dener.
    fn schedule_os_probe(&self, page: &TerminalPage, control: Option<domain::RuntimePath>) {
        const TICK: Duration = Duration::from_secs(1);
        const SETTLE_TICKS: u32 = 4;
        /// Parolanın yazılması için tanınan süre.
        const MAX_TICKS: u32 = 180;
        let ctx = self.ctx();
        let Some(spec) = page.spec() else {
            return;
        };
        let Some(key) = self.os_probe_target(spec) else {
            return;
        };
        let Some(command) = spec.probe_command(&ctx.programs, control.as_ref()) else {
            return;
        };
        let library = ctx.library.clone();
        let page = page.downgrade();
        let ticks = Cell::new(0u32);
        glib::timeout_add_local(TICK, move || {
            let Some(page) = page.upgrade() else {
                return glib::ControlFlow::Break;
            };
            match page.state() {
                SessionState::Starting => return glib::ControlFlow::Continue,
                SessionState::Running => {}
                _ => return glib::ControlFlow::Break,
            }
            ticks.set(ticks.get() + 1);
            let ready = match &control {
                Some(socket) => os_probe::socket_ready(socket),
                None => ticks.get() >= SETTLE_TICKS,
            };
            if !ready && ticks.get() < MAX_TICKS {
                return glib::ControlFlow::Continue;
            }
            let (command, key, library) = (command.clone(), key.clone(), library.clone());
            glib::spawn_future_local(async move {
                let Some(os) = os_probe::detect(&command).await else {
                    tracing::debug!(host = key.token(), "işletim sistemi algılanamadı");
                    return;
                };
                tracing::debug!(
                    host = key.token(),
                    os = os.id(),
                    "işletim sistemi algılandı"
                );
                library.update(|lib| {
                    if lib.meta(&key).os().is_none() {
                        lib.set_os(&key, Some(os));
                    }
                });
            });
            glib::ControlFlow::Break
        });
    }

    fn on_session_state_changed(&self, page: &TerminalPage) {
        let Some(group) = Self::group_of(page) else {
            return;
        };
        if page.state().closes_tab() {
            self.remove_pane(&group, page);
        } else {
            self.update_tab(&group);
        }
    }

    /// Bölmeyi kapatır; son bölmeyse sekmeyi.
    fn remove_pane(&self, group: &SessionGroup, page: &TerminalPage) {
        if group.pages().len() <= 1 {
            let tab_view = &self.imp().tab_view;
            tab_view.close_page(&tab_view.page(group));
        } else {
            group.remove(page);
        }
    }

    /// Ctrl+Shift+W: bölünmüş sekmede odaktaki bölme, değilse sekme kapanır.
    /// Açık bağlantı varsa önce sorulur.
    fn close_current(&self) {
        let tab_view = &self.imp().tab_view;
        let Some(tab) = tab_view.selected_page() else {
            return;
        };
        let Some(group) = self.current_group().filter(|g| g.pages().len() > 1) else {
            tab_view.close_page(&tab);
            return;
        };
        let Some(page) = group.focused() else {
            return;
        };
        if !page.is_live() {
            group.remove(&page);
            return;
        }
        let dialog = adw::AlertDialog::builder()
            .heading("Bölme kapatılsın mı?")
            .body(format!("“{}” bölmesindeki bağlantı açık.", page.title()))
            .default_response("close")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Vazgeç"), ("close", "Kapat")]);
        dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        dialog.connect_response(Some("close"), move |_, _| {
            group.remove(&page);
        });
        dialog.present(Some(self));
    }

    /// Odaktaki oturumu yeni bir bölmede yeniden açar.
    fn split_current(&self, orientation: gtk::Orientation) {
        let Some(group) = self.current_group() else {
            return;
        };
        let Some(spec) = group.focused().and_then(|p| p.spec().cloned()) else {
            return;
        };
        self.open_session_in(spec, Placement::Split(group, orientation));
    }

    /// Bölme eylemleri yalnızca bir oturum sekmesindeyken açık.
    fn update_split_actions(&self) {
        let on_session = self.current_group().is_some();
        for name in [win::SPLIT_RIGHT, win::SPLIT_DOWN] {
            if let Some(action) = self.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                action.set_enabled(on_session);
            }
        }
    }

    /// Seçili sekmedeki odaktaki oturum (Hostlar sekmesinde `None`).
    fn current_session(&self) -> Option<TerminalPage> {
        self.current_group()?.focused()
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
                for page in win.sessions() {
                    page.apply_settings(&terminal);
                }
            }
        ));
        settings.connect_save_failed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, msg| win.toast(&format!("Ayarlar kaydedilemedi: {msg}"))
        ));
        // İşletim sistemi bilgisi değişince sekme simgeleri güncellensin.
        self.ctx().library.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| {
                for group in win.groups() {
                    win.update_tab(&group);
                }
            }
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
                .activate(|w: &Self, _, _| w.close_current())
                .build(),
            gio::ActionEntry::builder(win::SPLIT_RIGHT)
                .activate(|w: &Self, _, _| w.split_current(gtk::Orientation::Horizontal))
                .build(),
            gio::ActionEntry::builder(win::SPLIT_DOWN)
                .activate(|w: &Self, _, _| w.split_current(gtk::Orientation::Vertical))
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
            gio::ActionEntry::builder(win::KEYCHAIN)
                .activate(|w: &Self, _, _| {
                    w.show_home();
                    w.home().show_keychain();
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
        self.update_split_actions();
    }
}

/// `~/` ile başlayan yolu ev diziniyle açar (ssh soruda açılmış yolu yazar).
fn expand_home(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", glib::home_dir().display()),
        None => path.to_string(),
    }
}

/// Bilinmeyen host anahtarı için onay penceresi; `true`: güven ve bağlan.
async fn host_key_dialog(win: &Window, question: &domain::askpass::HostKeyQuestion) -> bool {
    const ACCEPT: &str = "accept";
    const REJECT: &str = "reject";
    let host = question.host.as_deref().unwrap_or("Sunucu");
    let body = format!(
        "“{host}” sunucusuna ilk kez bağlanıyorsun. Aşağıdaki parmak izini sunucu \
         yöneticisinden doğrula; kabul edersen ~/.ssh/known_hosts dosyasına eklenir ve \
         bir daha sorulmaz. Parmak izi sonradan değişirse ssh bağlanmayı reddeder."
    );
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let row = adw::ActionRow::builder()
        .title(
            question
                .fingerprint
                .as_deref()
                .unwrap_or("Parmak izi okunamadı"),
        )
        .subtitle(format!(
            "{} parmak izi",
            question.key_type.as_deref().unwrap_or("Anahtar")
        ))
        .title_selectable(true)
        .css_classes(["property", "monospace"])
        .build();
    // "property": başlık küçük, alt başlık (değer) büyük; burada değer başlıkta.
    row.remove_css_class("property");
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text("Parmak izini kopyala")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let text = question
        .fingerprint
        .clone()
        .unwrap_or_else(|| question.text.clone());
    copy.connect_clicked(glib::clone!(
        #[weak]
        win,
        move |_| {
            win.clipboard().set_text(&text);
            win.toast("Parmak izi panoya kopyalandı");
        }
    ));
    row.add_suffix(&copy);
    list.append(&row);
    content.append(&list);
    let details = gtk::Expander::builder().label("ssh'nin sorusu").build();
    details.set_child(Some(
        &gtk::Label::builder()
            .label(&question.text)
            .wrap(true)
            .selectable(true)
            .xalign(0.0)
            .css_classes(["monospace", "dim-label"])
            .build(),
    ));
    content.append(&details);

    let dialog = adw::AlertDialog::builder()
        .heading("Sunucunun kimliğini doğrula")
        .body(body)
        .extra_child(&content)
        .default_response(REJECT)
        .close_response(REJECT)
        .build();
    dialog.add_responses(&[(REJECT, "Vazgeç"), (ACCEPT, "Güven ve bağlan")]);
    dialog.set_response_appearance(ACCEPT, adw::ResponseAppearance::Suggested);
    dialog.choose_future(Some(win)).await == ACCEPT
}
