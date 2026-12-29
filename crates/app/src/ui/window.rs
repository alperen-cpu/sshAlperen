//! Ana pencere. Düzen `resources/ui/window.ui` içindedir; burada davranış var.
//!
//! Pencerenin işi: sekmeleri (ilki sabit "Hostlar" sayfası, diğerleri
//! oturumlar) yönetmek, eylemleri bağlamak ve bildirimleri göstermek.
//! Oturum sekmesi bir `SessionGroup`tur: bölünmüş ekranda birden çok oturum
//! taşıyabilir; son bölme kapanınca sekme de kapanır.
//! İkinci sabit sekme SFTP'dir (`SftpPage`, ADR 0011); bağlantısını
//! oturumlarla aynı kasa/askpass yolundan buradan kurar.
//! Host listesi ve arama `HomePage`in, ayarlar `SettingsService`in işidir.

mod ai;

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::askpass::AskpassPlan;
use domain::{
    Credential, Destination, HostEntry, HostItem, HostKey, IdentityFile, OpenSessions, PaneRef,
    Secret, SessionSpec, SessionState, VaultData,
};
use gtk::{gdk, gio, glib};

use super::ai_banner::AiBanner;
use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use super::file_pane::Connector;
use super::home::HomePage;
use super::host_card::{LOCAL_BADGE, os_badge, os_icon_name};
use super::preferences::PreferencesDialog;
use super::session_group::{Edge, SessionGroup};
use super::sftp_page::SftpPage;
use super::snippets_popover::SnippetsPopover;
use super::tab_strip::{TabInfo, TabStrip};
use super::terminal_page::TerminalPage;
use super::update_banner::UpdateBanner;
use super::vault_ui;
use crate::actions::{self, win};
use crate::context::AppContext;
use crate::model::sftp::SftpClient;
use crate::model::ssh_keys::KeyTools;
use crate::model::{HostObject, askpass, os_probe, updates};

/// Yeni oturumun yeri.
#[derive(Debug, Clone)]
enum Placement {
    Tab,
    /// Bu sekmedeki odaktaki oturumun sağına (`Horizontal`) ya da altına.
    Split(SessionGroup, gtk::Orientation),
}

/// Pencerede öğrenilen anahtar parolasının kasada yazılacağı yer.
enum LearnTarget {
    /// Anahtarlıktaki anahtar (parolası anahtarın kendisinde).
    Key(domain::KeyId),
    /// Hostun anahtar dosyası (`Credential::key_passphrase`).
    Host(HostKey),
}

/// Anahtarı çalışma dizinine (bellekte, `0700`) `0600` geçici dosya olarak
/// yazar; sekme kapanınca silinir (ADR 0008).
fn write_temp_key(text: &str) -> Option<(IdentityFile, std::path::PathBuf)> {
    let dir = store::runtime::process_dir()?;
    let path = dir.join(format!("key-{}", glib::uuid_string_random()));
    if let Err(e) = store::secure_fs::create_private_new(&path, text.as_bytes()) {
        tracing::warn!("geçici anahtar yazılamadı: {e}");
        return None;
    }
    match path.to_str().map(IdentityFile::new) {
        Some(Ok(file)) => Some((file, path)),
        _ => {
            let _ = store::secure_fs::remove_private(&path);
            None
        }
    }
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
        /// Ekrandaki "Yazı boyutu %N" bildirimi: art arda basınca kuyruğa
        /// yenisi eklenmez, bu güncellenir.
        pub zoom_toast: std::cell::RefCell<Option<adw::Toast>>,
        /// Parçacık değişkenlerinin bu oturumdaki son değerleri (diske yazılmaz).
        pub snippet_values: std::cell::RefCell<std::collections::HashMap<String, String>>,
        #[template_child]
        pub tab_view: TemplateChild<adw::TabView>,
        #[template_child]
        pub tabs_overlay: TemplateChild<gtk::Overlay>,
        /// Hostlar, SFTP ve oturum sekmeleri (`tabs`).
        #[template_child]
        pub main_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub tab_strip: TemplateChild<TabStrip>,
        #[template_child]
        pub start_controls: TemplateChild<gtk::WindowControls>,
        #[template_child]
        pub home_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub sftp_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub titlebar: TemplateChild<gtk::Box>,
        #[template_child]
        pub drop_preview: TemplateChild<gtk::Box>,
        #[template_child]
        pub drop_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub broadcast_strip: TemplateChild<gtk::Box>,
        #[template_child]
        pub broadcast_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub update_banner: TemplateChild<UpdateBanner>,
        #[template_child]
        pub ai_banner: TemplateChild<AiBanner>,
        #[template_child]
        pub broadcast_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub snippets_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub sync_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub main_menu_button: TemplateChild<gtk::MenuButton>,
        /// Bildirilen yeni sürüm (ADR 0012).
        pub update_release: std::cell::RefCell<Option<domain::update::Release>>,
        /// İndirme/kurulum sürüyor ya da bitti (yeniden başlatma bekleniyor).
        pub update_busy: Cell<bool>,
        pub update_done: Cell<bool>,
        /// Görünmeyen sekme görünümü: libadwaita'nın "yeni pencere" istediği
        /// sekmeler buraya alınır (bkz. `setup_tab_drop`).
        pub parking: OnceCell<adw::TabView>,

        pub context: OnceCell<Rc<AppContext>>,
        pub home: OnceCell<HomePage>,
        pub sftp: OnceCell<SftpPage>,
        /// Açık bağlantılar için onay verildi; pencere artık sormadan kapanır.
        pub allow_close: Cell<bool>,
        /// `~/.ssh` izleyicisi; pencere yaşadıkça tutulmalı.
        pub config_monitor: OnceCell<gio::FileMonitor>,
        /// En son seçilen oturum sekmesi ("Yan bölmede aç" buraya açar).
        pub last_group: std::cell::RefCell<glib::WeakRef<SessionGroup>>,
        /// Eşitleme bu açılışta önerildi (ADR 0027).
        pub sync_offered: Cell<bool>,
        /// Son gösterilen eşitleme hatası (aynısı tekrar bildirilmez).
        pub sync_problem: std::cell::RefCell<Option<String>>,
        /// Kapanışta bekleyen eşitleme turu bitti; pencere artık kapanır.
        pub sync_flushed: Cell<bool>,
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
        win.setup_tab_drop();
        win.setup_home();
        win.setup_sftp();
        win.setup_actions();
        super::menus::style_button(&win.imp().main_menu_button);
        // Pencerenin sağ kenarında: menü taşmasın, sağ kenarlar hizalı.
        if let Some(popover) = win.imp().main_menu_button.popover() {
            popover.set_halign(gtk::Align::End);
        }
        win.follow_settings();
        win.track_activity();
        win.confirm_close_with_live_sessions();
        win.reload_hosts();
        win.watch_ssh_config();
        win.setup_host_key_prompt();
        win.setup_askpass_prompt();
        win.setup_ai();
        win.setup_updates();
        win.setup_snippets();
        win.save_sessions_on_close();
        win.setup_sync();
        for warning in &win.ctx().startup_warnings {
            win.toast(warning);
        }
        win.offer_restore();
        // Kasa yalnızca açılışta sorulur; vazgeçilirse oturumlar kasasız açılır.
        glib::idle_add_local_once(glib::clone!(
            #[weak]
            win,
            move || win.unlock_vault_at_startup()
        ));
        win
    }

    /// Otomatik kilit için kullanıcının işlemlerini kasaya bildirir (ADR 0017):
    /// tuş, tıklama ve kaydırma yakalama evresinde görülür, olay engellenmez.
    /// Yalnızca zaman tutulur; hangi tuş olduğu ya da içerik okunmaz.
    fn track_activity(&self) {
        let key = gtk::EventControllerKey::new();
        key.set_propagation_phase(gtk::PropagationPhase::Capture);
        let vault = self.ctx().vault.clone();
        key.connect_key_pressed(move |_, _, _, _| {
            vault.note_activity();
            glib::Propagation::Proceed
        });
        self.add_controller(key);

        let click = gtk::GestureClick::new();
        click.set_button(0);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let vault = self.ctx().vault.clone();
        click.connect_pressed(move |_, _, _, _| vault.note_activity());
        self.add_controller(click);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
        let vault = self.ctx().vault.clone();
        scroll.connect_scroll(move |_, _, _| {
            vault.note_activity();
            glib::Propagation::Proceed
        });
        self.add_controller(scroll);

        self.ctx().vault.connect_auto_locked(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.toast("Kasa, işlem yapılmadığı için kilitlendi")
        ));
    }

    /// Açılışta kasa: GNOME Anahtarlığı'nda hatırlanıyorsa sorulmadan açılır
    /// (ADR 0010), değilse ana parola sorulur.
    fn unlock_vault_at_startup(&self) {
        let vault = self.ctx().vault.clone();
        if !vault.exists() || vault.is_unlocked() {
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = win)]
            self,
            async move {
                if vault.unlock_remembered().await || vault.is_unlocked() {
                    return;
                }
                vault_ui::unlock(&win, &vault, None, None, |_| {});
            }
        ));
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

    /// Terminali olmayan bağlantının (SFTP) parola/anahtar parolası sorusu
    /// bu pencerede sorulur; cevap yalnızca o soruya verilir, saklanmaz.
    fn setup_askpass_prompt(&self) {
        let Some(server) = &self.ctx().askpass else {
            return;
        };
        let weak = self.downgrade();
        server.set_passphrase_handler(Rc::new(move |question| {
            let win = weak.clone();
            Box::pin(async move {
                match win.upgrade() {
                    Some(win) => passphrase_dialog(&win, &question).await,
                    None => None,
                }
            })
        }));
        let win = self.downgrade();
        server.set_prompt_handler(Rc::new(move |prompt| {
            let win = win.clone();
            Box::pin(async move {
                match win.upgrade() {
                    Some(win) => prompt_dialog(&win, &prompt).await,
                    None => None,
                }
            })
        }));
    }

    // --- Güncellemeler (ADR 0012) ---

    /// Açılıştan kısa süre sonra ve günde bir son sürüm sorulur (ayar
    /// açıksa). Banner düğmesi güncellemeyi başlatır.
    fn setup_updates(&self) {
        const FIRST: Duration = Duration::from_secs(8);
        const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
        let banner = &self.imp().update_banner;
        banner.connect_action(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.on_update_button()
        ));
        banner.connect_page(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.open_release_page()
        ));
        let auto = glib::clone!(
            #[weak(rename_to = win)]
            self,
            move || {
                if win.ctx().settings.get().updates.check {
                    win.check_updates(false);
                }
            }
        );
        let first = auto.clone();
        glib::timeout_add_local_once(FIRST, first);
        glib::timeout_add_local(EVERY, move || {
            auto();
            glib::ControlFlow::Continue
        });
    }

    /// `manual`: menüden; sonuç ne olursa bildirilir.
    fn check_updates(&self, manual: bool) {
        if self.imp().update_busy.get() || self.imp().update_done.get() {
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = win)]
            self,
            async move {
                match updates::check().await {
                    Ok(Some(release)) => win.show_update(release),
                    Ok(None) if manual => {
                        win.toast(&format!("sshAlperen güncel ({})", updates::CURRENT));
                    }
                    Ok(None) => {}
                    Err(e) if manual => win.toast(&format!("Sürüm denetlenemedi: {e}")),
                    Err(e) => tracing::info!("sürüm denetlenemedi: {e}"),
                }
            }
        ));
    }

    fn show_update(&self, release: domain::update::Release) {
        let can_install = release
            .files_for(updates::install_kind(), updates::arch())
            .is_some();
        self.imp().update_banner.show_available(
            &release.version.to_string(),
            updates::CURRENT,
            can_install,
        );
        self.imp().update_release.replace(Some(release));
    }

    /// Ekran görüntüsü için açık kasa (`devtools`, `vault-demo`): yalnızca
    /// görüntü kipinde ve hiç kasa yokken (geçici ev dizini) boş bir kasa
    /// oluşturur. Var olan kasaya hiç dokunmaz.
    pub fn open_sample_vault(&self) {
        let vault = self.ctx().vault.clone();
        if !crate::devtools::screenshot_requested() || vault.exists() {
            return;
        }
        glib::spawn_future_local(async move {
            if let Err(e) = vault.unlock(domain::Secret::new("ornek-kasa")).await {
                tracing::warn!("örnek kasa açılamadı: {e}");
                return;
            }
            // Tuvaldeki örnek anahtarlar; anahtar içeriği sahte (yalnızca görüntü).
            let samples = [
                (
                    "0a01",
                    "deploy-ed25519",
                    "ssh-ed25519",
                    "SHA256:k3JxQe0bV1m8T2wq9pL9fQ",
                    true,
                ),
                (
                    "0a02",
                    "kisisel",
                    "ssh-ed25519",
                    "SHA256:Zq8mW1cR4tY7uI0oaa21",
                    false,
                ),
                (
                    "0a03",
                    "eski-rsa",
                    "ssh-rsa",
                    "SHA256:Pp0vXn5bM2kL8je7Kd",
                    false,
                ),
                (
                    "0a04",
                    "ci-runner",
                    "ssh-ed25519",
                    "SHA256:Hh2nG6fD3sA9Q0sT",
                    false,
                ),
            ];
            let result = vault.update(|data| {
                for (id, label, algorithm, fingerprint, passphrase) in samples {
                    let (Ok(id), Ok(label)) =
                        (domain::vault::KeyId::new(id), domain::HostLabel::new(label))
                    else {
                        continue;
                    };
                    data.add_key(domain::vault::VaultKey::new(
                        id,
                        label.clone(),
                        algorithm.to_string(),
                        fingerprint.to_string(),
                        format!("{algorithm} AAAAC3NzaC1lZDI1NTE5AAAAIH7qOrnek {label}@sshAlperen"),
                        domain::Secret::new("örnek"),
                        passphrase.then(|| domain::Secret::new("örnek")),
                    ));
                }
                if let Ok(id) = domain::vault::KeyId::new("0a01") {
                    data.set_credential(&HostKey::Saved(1), None, Some(id), None);
                }
                // Uçtan uca denemede root'a geçiş için; örnek hostlarda bu numara yok.
                let password = domain::Secret::new("ornek parola'");
                data.set_credential(&HostKey::Saved(9), Some(password), None, None);
            });
            if let Err(e) = result {
                tracing::warn!("örnek anahtarlar eklenemedi: {e}");
            }
        });
    }

    /// Ekran görüntüsü için örnek güncelleme şeridi (`devtools`):
    /// `available`, `progress`, `done`, `error`.
    pub fn show_sample_update(&self, state: &str) {
        let banner = &self.imp().update_banner;
        match state {
            "progress" => banner.show_progress("sshAlperen 0.3.0 indiriliyor… %42", Some(0.42)),
            "done" => banner.show_done("0.3.0 kuruldu; yeniden başlatınca açılır"),
            "error" => banner.show_error("Güncellenemedi: imza doğrulanamadı"),
            _ => banner.show_available("0.3.0", "0.2.1", true),
        }
    }

    /// Sürümün sayfası tarayıcıda açılır.
    fn open_release_page(&self) {
        let Some(url) = self
            .imp()
            .update_release
            .borrow()
            .as_ref()
            .map(domain::update::Release::page_url)
        else {
            return;
        };
        gtk::UriLauncher::new(&url).launch(Some(self), gio::Cancellable::NONE, |_| {});
    }

    fn on_update_button(&self) {
        let imp = self.imp();
        if imp.update_done.get() {
            return self.restart();
        }
        if imp.update_busy.get() {
            return;
        }
        let Some(release) = imp.update_release.borrow().clone() else {
            return;
        };
        let kind = updates::install_kind();
        if release.files_for(kind, updates::arch()).is_none() {
            let reason = match kind {
                domain::update::InstallKind::Unsupported => {
                    "Bu kurulum (kaynaktan çalışıyor) kendiliğinden güncellenemez"
                }
                _ => "Bu mimari için paket yok",
            };
            self.toast(reason);
            self.open_release_page();
            return;
        }
        let how = match kind {
            domain::update::InstallKind::Deb => {
                "Paket kurulurken sistem yönetici parolasını soracak."
            }
            _ => "Program ~/.local/bin altında yenisiyle değiştirilecek.",
        };
        let dialog = ConfirmDialog::new(
            "⇩",
            Tone::Accent,
            &format!("sshAlperen {} kurulsun mu?", release.version),
            &format!("{how} İndirilen dosyanın imzası doğrulanmadan hiçbir şey kurulmaz."),
        );
        // Tuvaldeki gri "Yenilikler" kutusu.
        if !release.notes.is_empty() {
            let notes = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(2)
                .css_classes(["dialog-box"])
                .build();
            notes.append(
                &gtk::Label::builder()
                    .label("Yenilikler")
                    .xalign(0.0)
                    .css_classes(["heading"])
                    .build(),
            );
            notes.append(
                &gtk::Label::builder()
                    .label(&release.notes)
                    .xalign(0.0)
                    .wrap(true)
                    .wrap_mode(gtk::pango::WrapMode::WordChar)
                    .build(),
            );
            let scroll = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(200)
                .child(&notes)
                .build();
            dialog.add_extra(&scroll);
        }
        // Esc "Vazgeç" sayılır; "Sürüm sayfası" yalnızca tarayıcıda açar.
        dialog.add_response("page", "Sürüm sayfası", Look::Plain);
        dialog.add_response("install", "Güncelle", Look::Primary);
        dialog.connect_response(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, response| match response {
                "install" => win.install_update(release.clone()),
                "page" => win.open_release_page(),
                _ => {}
            }
        ));
        dialog.present(Some(self));
    }

    fn install_update(&self, release: domain::update::Release) {
        let imp = self.imp();
        imp.update_busy.set(true);
        let banner = imp.update_banner.clone();
        banner.show_progress(
            &format!("sshAlperen {} indiriliyor…", release.version),
            Some(0.0),
        );
        let programs = self.ctx().programs.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = win)]
            self,
            async move {
                let version = release.version;
                let result = updates::install(&release, &programs, |f| {
                    if f >= 1.0 {
                        banner.show_progress(&format!("sshAlperen {version} kuruluyor…"), None);
                    } else {
                        banner.show_progress(
                            &format!(
                                "sshAlperen {version} indiriliyor… %{}",
                                (f * 100.0).round() as u32
                            ),
                            Some(f),
                        );
                    }
                })
                .await;
                let imp = win.imp();
                imp.update_busy.set(false);
                match result {
                    Ok(()) => {
                        imp.update_done.set(true);
                        banner.show_done(&format!("{version} kuruldu; yeniden başlatınca açılır"));
                    }
                    Err(e) => banner.show_error(&format!("Güncellenemedi: {e}")),
                }
            }
        ));
    }

    /// Pencere kapanır (açık bağlantı varsa sorulur); uygulama kapanınca
    /// yeni program başlatılır.
    fn restart(&self) {
        let program = match updates::install_kind() {
            domain::update::InstallKind::Deb => std::path::PathBuf::from("/usr/bin/sshalperen"),
            _ => glib::home_dir().join(".local/bin/sshalperen"),
        };
        let live = self.live_session_count();
        let transfers = self.imp().sftp.get().map_or(0, SftpPage::running_transfers);
        if live == 0 && transfers == 0 {
            crate::application::request_restart(program);
            self.imp().allow_close.set(true);
            self.close();
            return;
        }
        let dialog = ConfirmDialog::new(
            "↻",
            Tone::Danger,
            "Yeniden başlatılsın mı?",
            &format!("{live} bağlantı ve {transfers} aktarım kapanacak."),
        );
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response("restart", "Yeniden başlat", Look::Danger);
        dialog.set_default_response("restart");
        dialog.connect_response(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, response| {
                if response == "restart" {
                    crate::application::request_restart(program.clone());
                    win.imp().allow_close.set(true);
                    win.close();
                }
            }
        ));
        dialog.present(Some(self));
    }

    fn ctx(&self) -> &AppContext {
        self.imp()
            .context
            .get()
            .expect("Window::new bağlamı ayarlar")
    }

    // --- Performans testi kancaları (perf.rs; yalnızca geliştirme sürümünde çağrılır) ---

    pub(crate) fn context(&self) -> Rc<AppContext> {
        self.imp()
            .context
            .get()
            .cloned()
            .expect("Window::new bağlamı ayarlar")
    }

    pub(crate) fn home_page(&self) -> HomePage {
        self.home().clone()
    }

    pub(crate) fn select_home_tab(&self) {
        self.show_home();
    }

    /// SFTP sekmesine geçer; sağ panelin yer seçme listesinin kaydırıcısını verir.
    pub(crate) fn select_sftp_tab(&self) -> Option<gtk::ScrolledWindow> {
        let page = self.imp().sftp.get()?;
        self.show_fixed("sftp");
        Some(page.chooser_scroller())
    }

    /// Ekran görüntüsü için örnek pencere (`devtools`: `dialog-demo=`).
    pub fn show_sample_dialog(&self, kind: &str) {
        let vault = self.ctx().vault.clone();
        match kind {
            "unlock" => vault_ui::show_sample(self, &vault, false),
            "create" => vault_ui::show_sample(self, &vault, true),
            "change" => vault_ui::change_password(self, &vault, || {}),
            "ai" => self.show_sample_ai_request(false),
            "ai-root" => self.show_sample_ai_request(true),
            "ai-file" => self.show_sample_ai_file(),
            "ai-prefs" => {
                let ctx = self.ctx();
                let dialog = PreferencesDialog::new(&ctx.settings, &ctx.vault, &ctx.sync);
                dialog.present(Some(self));
                dialog.show_ai_section();
            }
            "import" => {
                let doc =
                    domain::host_transfer::HostExport::from_library(&self.ctx().library.get());
                self.confirm_import(doc);
            }
            "paste" => {
                if let Some(page) = self.current_session() {
                    page.ask_paste(
                        "sudo systemctl stop nginx\nrm -rf /var/www/eski-surum\n\
                         sudo systemctl start nginx\n"
                            .into(),
                    );
                }
            }
            "snippet-vars" => self.choose_snippet("nc -zv -w 3 {{hedef}} {{port}}", true),
            "install" => {
                if let Ok(id) = domain::vault::KeyId::new("0a01") {
                    self.ask_install_key(id);
                }
            }
            "delete" => super::dialogs::confirm(
                self,
                "Anahtar silinsin mi?",
                "“deploy-ed25519” kasadan silinecek. Yedeğin yoksa geri getirilemez.",
                "Sil",
                || {},
            ),
            "hostkey" => {
                let question = domain::askpass::HostKeyQuestion {
                    host: Some("web-03".into()),
                    key_type: Some("ED25519".into()),
                    fingerprint: Some("SHA256:4p0LqL7nZ1u3dT9xYwV2a8cKfE6sR5mHjB0gNtQyU1o".into()),
                    text: String::new(),
                };
                let win = self.clone();
                glib::spawn_future_local(async move {
                    host_key_dialog(&win, &question).await;
                });
            }
            "passphrase" => {
                let question = askpass::PassphraseQuestion {
                    title: "db-master".into(),
                    retry: true,
                    tty: false,
                };
                let win = self.clone();
                glib::spawn_future_local(async move {
                    passphrase_dialog(&win, &question).await;
                });
            }
            "prompt" => {
                let win = self.clone();
                glib::spawn_future_local(async move {
                    prompt_dialog(&win, "Verification code:").await;
                });
            }
            _ => {}
        }
    }

    /// Ekran görüntüsü için SFTP örnek durumu (`devtools`: `sftp-demo=`).
    /// `band=x0:y0:x1:y1`: hostlar ızgarasında sürükleyerek seçim (görüntü için).
    pub fn show_sample_band(&self, spec: &str) {
        let n: Vec<f64> = spec
            .split(':')
            .filter_map(|v| v.trim().parse().ok())
            .collect();
        if let [x0, y0, x1, y1] = n[..] {
            self.home().show_sample_band((x0, y0), (x1, y1));
        }
    }

    pub fn show_sample_sftp(&self, kind: &str) {
        if let Some(page) = self.imp().sftp.get() {
            page.show_sample(kind);
        }
    }

    /// Hostlar ya da SFTP sayfasını gösterir; oturum sekmeleri seçili görünmez.
    fn show_fixed(&self, name: &str) {
        let imp = self.imp();
        imp.main_stack.set_visible_child_name(name);
        let button = if name == "sftp" {
            &imp.sftp_button
        } else {
            &imp.home_button
        };
        button.set_active(true);
        imp.tab_strip.set_inactive(true);
        if let Some(child) = imp.main_stack.visible_child() {
            child.grab_focus();
        }
        self.update_split_actions();
    }

    /// Oturum sekmelerini gösterir (bir sekme seçilince ya da tıklanınca).
    fn show_tabs(&self) {
        let imp = self.imp();
        if imp.tab_view.n_pages() == 0 {
            return;
        }
        imp.main_stack.set_visible_child_name("tabs");
        imp.home_button.set_active(false);
        imp.sftp_button.set_active(false);
        imp.tab_strip.set_inactive(false);
        if let Some(page) = imp.tab_view.selected_page() {
            page.child().grab_focus();
            // Hostlar ekranındayken gelen çıktının işareti, sekme görülünce kalkar.
            if page.needs_attention() {
                page.set_needs_attention(false);
                imp.tab_strip.refresh();
            }
        }
        self.update_split_actions();
    }

    fn showing_tabs(&self) -> bool {
        self.imp().main_stack.visible_child_name().as_deref() == Some("tabs")
    }

    fn home(&self) -> &HomePage {
        self.imp().home.get().expect("setup_home ana sayfayı kurar")
    }

    pub(crate) fn toast(&self, msg: &str) {
        self.imp()
            .toast_overlay
            .add_toast(adw::Toast::builder().title(msg).timeout(6).build());
    }

    /// Config uyarısı: kahverengi bildirim, "Kapat" düğmesiyle (tuvaldeki gibi).
    fn warning_toast(&self, msg: &str) {
        let title = gtk::Label::builder()
            .label(msg)
            .wrap(true)
            .xalign(0.0)
            .hexpand(true)
            .build();
        mark_toast(&title, "warning");
        self.imp().toast_overlay.add_toast(
            adw::Toast::builder()
                .custom_title(&title)
                .button_label("Kapat")
                .timeout(10)
                .build(),
        );
    }

    /// Ekran görüntüsü için örnek bildirim (`devtools`): `restore`, `warning`.
    /// Ekran görüntüsü için: odaktaki bölmeye ad verir.
    pub fn show_sample_tab_title(&self, text: &str) {
        if let Some(page) = self.current_session() {
            page.set_custom_title(domain::validate::tab_label(text));
        }
    }

    /// Ekran görüntüsü için: odaktaki bölmede "Terminalde bul" ile `text`.
    pub fn show_sample_find(&self, text: &str) {
        if let Some(page) = self.current_session() {
            page.show_find_text(text);
        }
    }

    pub fn show_sample_toast(&self, kind: &str) {
        match kind {
            "warning" => self.warning_toast("ssh config: satır 14 okunamadı (+2 uyarı)"),
            "restore" => self.restore_toast("Son kapanışta 2 sekmede 3 oturum açıktı"),
            _ => self.toast("sshAlperen güncel (0.2.1)"),
        }
    }

    /// "Geri aç" önerisi: ↺ karosu, başlık, yeşil düğme.
    fn restore_toast(&self, text: &str) {
        let title = gtk::Box::builder().spacing(12).hexpand(true).build();
        title.append(
            &gtk::Label::builder()
                .label("↺")
                .css_classes(["toast-icon"])
                .build(),
        );
        title.append(
            &gtk::Label::builder()
                .label(text)
                .wrap(true)
                .xalign(0.0)
                .hexpand(true)
                .build(),
        );
        mark_toast(&title, "with-icon");
        self.imp().toast_overlay.add_toast(
            adw::Toast::builder()
                .custom_title(&title)
                .button_label("Geri aç")
                .action_name(actions::detailed(win::RESTORE_SESSIONS))
                .timeout(15)
                .build(),
        );
    }

    // --- Sekmeler ---

    fn setup_tabs(&self) {
        // Soldaki pencere düğmeleri yalnızca masaüstü onları sola koyduysa yer kaplar.
        let controls = &self.imp().start_controls;
        controls
            .bind_property("empty", &**controls, "visible")
            .invert_boolean()
            .sync_create()
            .build();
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
                    win.show_tabs();
                }
                win.update_split_actions();
            }
        ));
        // Son sekme kapanınca Hostlar'a dönülür.
        tab_view.connect_n_pages_notify(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |tv| {
                if tv.n_pages() == 0 && win.showing_tabs() {
                    win.show_home();
                }
            }
        ));
        // Zaten seçili sekmeye tıklamak da oturumlara döner (seçim değişmez).
        let strip = &self.imp().tab_strip;
        strip.connect_activated(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.show_tabs()
        ));
        strip.bind(
            tab_view,
            glib::clone!(
                #[weak(rename_to = win)]
                self,
                #[upgrade_or_default]
                move |tab| win.tab_info(tab)
            ),
        );
        let imp = self.imp();
        imp.home_button.connect_clicked(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.show_home()
        ));
        imp.sftp_button.connect_clicked(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| {
                win.select_sftp_tab();
            }
        ));
    }

    // --- Sekmeyi sürükleyip ekranı bölme (ADR 0009) ---

    /// Sekme başlığından tutulup içerik alanına sürüklenen oturum sekmesi,
    /// seçili sekmedeki bölmenin bırakılan kenarına taşınır.
    ///
    /// libadwaita sürükleme başlayınca sekmeyi görünümden ayırır ve sayfaların
    /// hedef olmasını kapatır; bu yüzden hedef, görünümü saran `tabs_overlay`
    /// üzerindedir ve görünümün kendi hedefinden önce (capture) çalışır.
    /// Sekme bar dışına bırakılınca libadwaita onu yeni pencereye koymak
    /// ister (`create-window`): sekme görünmeyen bir park görünümüne alınır;
    /// boşaldıysa (bölmeleri taşındıysa) kapatılır, değilse yerine döner.
    fn setup_tab_drop(&self) {
        let imp = self.imp();
        let target = gtk::DropTarget::new(adw::TabPage::static_type(), gdk::DragAction::MOVE);
        target.set_preload(true);
        target.set_propagation_phase(gtk::PropagationPhase::Capture);
        target.connect_motion(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |target, x, y| {
                if win
                    .dragged_group(target)
                    .is_some_and(|g| win.drop_spot(&g, x, y).is_some())
                    || target.value().is_none() && win.drop_spot_any(x, y).is_some()
                {
                    gdk::DragAction::MOVE
                } else {
                    win.imp().drop_preview.set_visible(false);
                    gdk::DragAction::empty()
                }
            }
        ));
        target.connect_leave(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.imp().drop_preview.set_visible(false)
        ));
        target.connect_drop(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or]
            false,
            move |target, _, x, y| {
                win.imp().drop_preview.set_visible(false);
                let Some(source) = win.dragged_group(target) else {
                    return false;
                };
                let spot = win.drop_spot(&source, x, y);
                win.imp().drop_preview.set_visible(false);
                let Some((group, pane, edge)) = spot else {
                    return false;
                };
                let Some(part) = source.take_all() else {
                    return false;
                };
                group.insert(&pane, &part, edge);
                // Bölmeleri taşınan sekme boş kaldı: şeritten de kalkar.
                if let Some(tab) = win.tab_of(&source) {
                    win.imp().tab_view.close_page(&tab);
                }
                if let Some(tab) = win.tab_of(&group) {
                    win.imp().tab_view.set_selected_page(&tab);
                }
                glib::idle_add_local_once(move || {
                    group.grab_focus();
                });
                true
            }
        ));
        imp.tabs_overlay.add_controller(target);
        self.setup_pane_drop();

        let parking = adw::TabView::new();
        parking.connect_page_attached(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |parking, tab, _| {
                let (parking, tab) = (parking.clone(), tab.clone());
                glib::idle_add_local_once(glib::clone!(
                    #[weak]
                    win,
                    move || win.unpark(&parking, &tab)
                ));
            }
        ));
        imp.tab_view.connect_create_window(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or_default]
            move |_| win.imp().parking.get().cloned()
        ));
        let _ = imp.parking.set(parking);
    }

    /// Bölme başlığından sürüklenen oturum (`TerminalPage`): sekme çubuğuna
    /// bırakılırsa ayrı sekme olur; bir bölmenin kenarına bırakılırsa oraya
    /// taşınır. Sekme sürüklemedeki gibi önizlenir.
    fn setup_pane_drop(&self) {
        let imp = self.imp();
        let target = gtk::DropTarget::new(TerminalPage::static_type(), gdk::DragAction::MOVE);
        target.set_preload(true);
        target.set_propagation_phase(gtk::PropagationPhase::Capture);
        target.connect_motion(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |target, x, y| {
                let dragged = target.value().and_then(|v| v.get::<TerminalPage>().ok());
                match (dragged, win.drop_spot_any(x, y)) {
                    (Some(dragged), Some((_, pane, _))) if pane != dragged => gdk::DragAction::MOVE,
                    _ => {
                        win.imp().drop_preview.set_visible(false);
                        gdk::DragAction::empty()
                    }
                }
            }
        ));
        target.connect_leave(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.imp().drop_preview.set_visible(false)
        ));
        target.connect_drop(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[upgrade_or]
            false,
            move |_, value, x, y| {
                let spot = win.drop_spot_any(x, y);
                win.imp().drop_preview.set_visible(false);
                let Ok(page) = value.get::<TerminalPage>() else {
                    return false;
                };
                let Some((group, pane, edge)) = spot.filter(|(_, pane, _)| *pane != page) else {
                    return false;
                };
                win.move_pane(&page, &group, &pane, edge);
                true
            }
        ));
        imp.tabs_overlay.add_controller(target);

        // Sekme çubuğu: ayrı sekme.
        let titlebar = imp.titlebar.get();
        let target = gtk::DropTarget::new(TerminalPage::static_type(), gdk::DragAction::MOVE);
        target.set_propagation_phase(gtk::PropagationPhase::Capture);
        target.connect_enter(glib::clone!(
            #[weak]
            titlebar,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |_, _, _| {
                titlebar.add_css_class("drop-new-tab");
                gdk::DragAction::MOVE
            }
        ));
        target.connect_leave(glib::clone!(
            #[weak]
            titlebar,
            move |_| titlebar.remove_css_class("drop-new-tab")
        ));
        target.connect_drop(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[weak]
            titlebar,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                titlebar.remove_css_class("drop-new-tab");
                let Ok(page) = value.get::<TerminalPage>() else {
                    return false;
                };
                win.detach_pane(&page);
                true
            }
        ));
        titlebar.add_controller(target);
    }

    /// Bölmeyi `pane`in `edge` kenarına taşır (aynı ya da başka sekmede).
    /// Kaynak sekme boşalırsa kapanır.
    fn move_pane(
        &self,
        page: &TerminalPage,
        group: &SessionGroup,
        pane: &TerminalPage,
        edge: Edge,
    ) {
        let Some(source) = Self::group_of(page) else {
            return;
        };
        let page = page.clone();
        let emptied = source.remove(&page);
        group.insert(pane, page.upcast_ref(), edge);
        if emptied
            && source != *group
            && let Some(tab) = self.tab_of(&source)
        {
            self.imp().tab_view.close_page(&tab);
        }
        if let Some(tab) = self.tab_of(group) {
            self.imp().tab_view.set_selected_page(&tab);
        }
        page.grab_focus();
    }

    /// Park görünümüne düşen sekme: bölmeleri taşındıysa kapatılır, değilse
    /// pencerenin sonuna geri konur.
    fn unpark(&self, parking: &adw::TabView, tab: &adw::TabPage) {
        let empty = tab
            .child()
            .downcast::<SessionGroup>()
            .is_ok_and(|g| g.pages().is_empty());
        if empty {
            parking.close_page(tab);
        } else {
            let tab_view = &self.imp().tab_view;
            parking.transfer_page(tab, tab_view, tab_view.n_pages());
            tab_view.set_selected_page(tab);
        }
    }

    /// Sürüklenen sekme bir oturum sekmesiyse onun grubu.
    fn dragged_group(&self, target: &gtk::DropTarget) -> Option<SessionGroup> {
        target
            .value()?
            .get::<adw::TabPage>()
            .ok()?
            .child()
            .downcast()
            .ok()
    }

    /// `(x, y)` (`tabs_overlay`a göre) seçili sekmedeki hangi bölmenin hangi
    /// kenarı? Önizlemeyi de oraya taşır. Kaynak sekmenin kendisine bırakılamaz.
    fn drop_spot(
        &self,
        source: &SessionGroup,
        x: f64,
        y: f64,
    ) -> Option<(SessionGroup, TerminalPage, Edge)> {
        let spot = self.drop_spot_any(x, y)?;
        (spot.0 != *source).then_some(spot)
    }

    fn drop_spot_any(&self, x: f64, y: f64) -> Option<(SessionGroup, TerminalPage, Edge)> {
        let imp = self.imp();
        let group = self.current_group()?;
        let overlay = imp.tabs_overlay.upcast_ref::<gtk::Widget>();
        let (pane, bounds) = group.pages().into_iter().find_map(|page| {
            let b = page.compute_bounds(overlay)?;
            let (px, py) = (x as f32, y as f32);
            (px >= b.x() && px < b.x() + b.width() && py >= b.y() && py < b.y() + b.height())
                .then_some((page, b))
        })?;
        let (bx, by, bw, bh) = (
            f64::from(bounds.x()),
            f64::from(bounds.y()),
            f64::from(bounds.width()),
            f64::from(bounds.height()),
        );
        let edge = Edge::nearest(x - bx, y - by, bw, bh);
        let (px, py, pw, ph) = match edge {
            Edge::Left => (bx, by, bw / 2.0, bh),
            Edge::Right => (bx + bw / 2.0, by, bw / 2.0, bh),
            Edge::Top => (bx, by, bw, bh / 2.0),
            Edge::Bottom => (bx, by + bh / 2.0, bw, bh / 2.0),
        };
        imp.drop_label.set_label(match edge {
            Edge::Left => "Bırak: sola böl",
            Edge::Right => "Bırak: sağa böl",
            Edge::Top => "Bırak: üste böl",
            Edge::Bottom => "Bırak: alta böl",
        });
        let preview = &imp.drop_preview;
        preview.set_margin_start(px as i32);
        preview.set_margin_top(py as i32);
        preview.set_size_request(pw as i32, ph as i32);
        preview.set_visible(true);
        Some((group, pane, edge))
    }

    fn setup_home(&self) {
        let ctx = self.ctx();
        let tools = KeyTools {
            programs: ctx.programs.clone(),
            askpass: ctx.askpass.clone(),
        };
        let home = HomePage::new(
            &ctx.hosts,
            &ctx.library,
            &ctx.vault,
            &ctx.settings,
            &ctx.snippets,
            tools,
        );
        home.follow_reach(&ctx.reach);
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

        self.imp().main_stack.add_named(&home, Some("home"));
        self.imp().main_stack.set_visible_child_name("home");
        self.imp().tab_strip.set_inactive(true);
        let _ = self.imp().home.set(home);
    }

    /// SFTP sekmesi: Hostlar'ın yanında, sabit.
    fn setup_sftp(&self) {
        let win = self.downgrade();
        let page = SftpPage::new(Connector(Rc::new(move |spec| {
            let win = win.clone();
            Box::pin(async move {
                match win.upgrade() {
                    Some(win) => win.open_sftp(spec).await,
                    None => Err("Pencere kapandı".to_string()),
                }
            })
        })));
        page.connect_toast(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, msg| win.toast(msg)
        ));
        page.follow_reach(&self.ctx().reach);
        self.imp().main_stack.add_named(&page, Some("sftp"));
        let _ = self.imp().sftp.set(page);

        // Host listesi (config + kayıtlı) değişince panellerin seçimi de.
        let ctx = self.ctx();
        ctx.hosts.model().connect_items_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, _, _, _| win.update_sftp_hosts()
        ));
        ctx.library.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.update_sftp_hosts()
        ));
        self.update_sftp_hosts();
    }

    fn update_sftp_hosts(&self) {
        let Some(page) = self.imp().sftp.get() else {
            return;
        };
        page.set_hosts(self.host_items());
    }

    /// Tüm hostlar (config + kayıtlı), görünen bilgileriyle.
    fn host_items(&self) -> Vec<HostItem> {
        let ctx = self.ctx();
        let model = ctx.hosts.model();
        let config: Vec<HostEntry> = (0..model.n_items())
            .filter_map(|i| model.item(i).and_downcast::<HostObject>())
            .map(|h| h.entry().clone())
            .collect();
        ctx.library.get().items(&config)
    }

    /// Kart menüsündeki "SFTP'de aç": SFTP sekmesine geçer, hostu sağ panelde açar.
    fn open_host_in_sftp(&self, key: &HostKey) {
        let Some(item) = self.host_items().into_iter().find(|i| i.key == *key) else {
            return;
        };
        if let Some(page) = self.imp().sftp.get() {
            self.select_sftp_tab();
            page.open_host(item);
        }
    }

    /// "Sunucuya yükle…" (ADR 0020): host sorulur, SFTP ile bağlanılır,
    /// genel anahtar `~/.ssh/authorized_keys` sonuna eklenir.
    fn ask_install_key(&self, id: domain::vault::KeyId) {
        let Some(key) = self.ctx().vault.data().and_then(|d| d.key(&id).cloned()) else {
            self.toast("Anahtar kasada bulunamadı (kasa kilitli mi?)");
            return;
        };
        let line = match domain::authorized_keys::KeyLine::parse(&key.public_key) {
            Ok(line) => line,
            Err(e) => {
                self.toast(&format!("Yüklenemedi: {e}"));
                return;
            }
        };
        let hosts = self.host_items();
        if hosts.is_empty() {
            self.toast("Önce bir host ekle");
            return;
        }
        let names: Vec<String> = hosts
            .iter()
            .map(|h| format!("{} · {}", h.label, h.subtitle))
            .collect();
        let model = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let host_row = adw::ComboRow::builder()
            .title("Host")
            .model(&model)
            .enable_search(true)
            .build();
        host_row.set_expression(Some(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            gtk::Expression::NONE,
            "string",
        )));
        let fields = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["dialog-fields"])
            .build();
        fields.append(&host_row);
        let dialog = ConfirmDialog::new(
            "⇪",
            Tone::Accent,
            "Sunucuya yükle",
            &format!(
                "“{}” genel anahtarı seçtiğin hostun ~/.ssh/authorized_keys \
                 dosyasına eklenir. Zaten varsa dokunulmaz.",
                key.label()
            ),
        );
        dialog.add_extra(&fields);
        dialog.set_note("Bağlanmak için hostun parolası sorulabilir.");
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response("install", "Yükle", Look::Primary);
        dialog.set_default_response("install");
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = win)]
            self,
            async move {
                if dialog.choose(&win).await != "install" {
                    return;
                }
                let Some(host) = usize::try_from(host_row.selected())
                    .ok()
                    .and_then(|i| hosts.get(i).cloned())
                else {
                    return;
                };
                win.toast(&format!("{} bağlanılıyor…", host.label));
                let result = match win.open_sftp(host.session()).await {
                    Ok(client) => {
                        let r = crate::model::key_install::install(&client, &line).await;
                        client.disconnect();
                        r
                    }
                    Err(e) => Err(e),
                };
                use crate::model::key_install::Installed;
                win.toast(&match result {
                    Ok(Installed::Added) => {
                        format!("Anahtar {} sunucusuna eklendi", host.label)
                    }
                    Ok(Installed::AlreadyThere) => {
                        format!("Anahtar {} sunucusunda zaten var", host.label)
                    }
                    Err(e) => format!("{} sunucusuna yüklenemedi: {e}", host.label),
                });
            }
        ));
    }

    /// SFTP bağlantısı: oturumla aynı kasa bilgileri, ama sorular terminal
    /// yerine pencerede (ADR 0011).
    async fn open_sftp(&self, spec: SessionSpec) -> Result<SftpClient, String> {
        let ctx = self.ctx();
        let (spec, env, cleanups) = self.batch_session(spec).await;
        let shared = if ctx.settings.get().hosts.share_connections {
            crate::model::connection_share::socket_for(&spec, &ctx.programs)
        } else {
            None
        };
        let Some(command) = spec.sftp_command(&ctx.programs, shared.as_ref()) else {
            for cleanup in cleanups {
                cleanup();
            }
            return Err("Yerel kabuk için SFTP yok".into());
        };
        SftpClient::connect(&command, &env, cleanups)
            .await
            .map_err(|e| e.to_string())
    }

    /// Terminalsiz bağlantının (SFTP, yapay zekâ komutu) kimlik bilgileri:
    /// oturum, askpass ortamı ve bağlantı bitince çalışacak temizlikler.
    async fn batch_session(
        &self,
        spec: SessionSpec,
    ) -> (SessionSpec, Vec<String>, Vec<Box<dyn FnOnce()>>) {
        let ctx = self.ctx();
        let vault = ctx.vault.clone();
        vault.settled().await;
        let found = spec.host().and_then(|key| {
            let data = vault.data()?;
            let credential = data.credential(key)?.clone();
            Some((data, credential))
        });
        let (spec, secrets) = self.session_secrets(spec, found, false).await;
        let mut cleanups: Vec<Box<dyn FnOnce()>> = Vec::new();
        if let Some(token) = secrets.token {
            let askpass = ctx.askpass.clone();
            cleanups.push(Box::new(move || {
                if let Some(server) = askpass {
                    server.unregister(&token);
                }
            }));
        }
        if let Some(path) = secrets.key_file {
            cleanups.push(Box::new(move || {
                let _ = store::secure_fs::remove_private(&path);
            }));
        }
        (spec, secrets.env, cleanups)
    }

    fn ask_close_tab(&self, page: &adw::TabPage) {
        let dialog = ConfirmDialog::new(
            "✕",
            Tone::Danger,
            "Bağlantı kapatılsın mı?",
            &format!("“{}” sekmesinde açık bağlantı var.", page.title()),
        );
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response("close", "Kapat", Look::Danger);
        dialog.set_default_response("close");
        dialog.connect_response(glib::clone!(
            #[weak(rename_to = win)]
            self,
            #[weak]
            page,
            move |_, response| {
                win.imp()
                    .tab_view
                    .close_page_finish(&page, response == "close");
            }
        ));
        dialog.present(Some(self));
    }

    /// Açık bağlantı varken pencere kapatılmadan önce onay ister.
    fn confirm_close_with_live_sessions(&self) {
        self.connect_close_request(|win| {
            let live = win.live_session_count();
            let transfers = win.imp().sftp.get().map_or(0, SftpPage::running_transfers);
            if (live == 0 && transfers == 0) || win.imp().allow_close.get() {
                return glib::Propagation::Proceed;
            }
            let body = match (live, transfers) {
                (_, 0) => format!("{live} bağlantı açık; hepsi kapanacak."),
                (0, t) => format!("{t} dosya aktarımı sürüyor; yarıda kalacak."),
                (l, t) => format!("{l} bağlantı açık ve {t} dosya aktarımı sürüyor."),
            };
            let dialog = ConfirmDialog::new("⏻", Tone::Danger, "Çıkılsın mı?", &body);
            if live > 0 {
                dialog.set_note("Açık oturumlar kaydedilir; sonraki açılışta “Geri aç” sunulur.");
            }
            dialog.add_response("cancel", "Vazgeç", Look::Plain);
            dialog.add_response("quit", "Çık", Look::Danger);
            dialog.set_default_response("quit");
            dialog.connect_response(glib::clone!(
                #[weak]
                win,
                move |_, response| {
                    if response == "quit" {
                        win.imp().allow_close.set(true);
                        win.close();
                    }
                }
            ));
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
        SessionGroup::of(page)
    }

    /// Grubun bu penceredeki sekmesi. Sürüklenen sekme geçici olarak
    /// görünümden ayrılır; o sırada `None`.
    fn tab_of(&self, group: &SessionGroup) -> Option<adw::TabPage> {
        let tab_view = &self.imp().tab_view;
        (0..tab_view.n_pages())
            .map(|i| tab_view.nth_page(i))
            .find(|tab| tab.child() == *group.upcast_ref::<gtk::Widget>())
    }

    /// Seçili sekme bir oturum sekmesiyse onun grubu.
    /// Ekran görüntüsü için odaktaki bölmede durum ekranı (`devtools`).
    pub fn show_sample_terminal(&self, kind: &str) {
        if let Some(page) = self.current_group().and_then(|g| g.focused()) {
            page.show_sample_state(kind);
        }
    }

    fn current_group(&self) -> Option<SessionGroup> {
        if !self.showing_tabs() {
            return None;
        }
        self.imp().tab_view.selected_page()?.child().downcast().ok()
    }

    fn live_session_count(&self) -> usize {
        self.sessions().iter().filter(|p| p.is_live()).count()
    }

    fn show_home(&self) {
        self.show_fixed("home");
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
                    self.warning_toast(&format!("ssh config: {first}{suffix}"));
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
            self.start_session(spec, SessionSecrets::default(), placement);
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = win)]
            self,
            async move {
                win.open_session_awaited(spec, placement).await;
            }
        ));
    }

    /// Oturumu açar; açıldığı grubu döner (oturum geri açma sırayla bekler).
    async fn open_session_awaited(&self, spec: SessionSpec, placement: Placement) -> SessionGroup {
        if matches!(spec, SessionSpec::LocalShell) {
            return self.start_session(spec, SessionSecrets::default(), placement);
        }
        // Açılışta kasa anahtarlıktan açılırken bağlanıldıysa
        // beklenir; yoksa oturum kasadaki anahtar olmadan başlar.
        let vault = self.ctx().vault.clone();
        vault.settled().await;
        let found = spec.host().and_then(|key| {
            let data = vault.data()?;
            let credential = data.credential(key)?.clone();
            Some((data, credential))
        });
        let (spec, secrets) = self.session_secrets(spec, found, true).await;
        self.start_session(spec, secrets, placement)
    }

    /// Oturumu askpass köprüsüne kaydeder (host anahtarı sorusu için her ssh
    /// oturumu) ve kasadaki kimlik bilgilerini hazırlar (ADR 0008).
    async fn session_secrets(
        &self,
        mut spec: SessionSpec,
        found: Option<(VaultData, Credential)>,
        tty: bool,
    ) -> (SessionSpec, SessionSecrets) {
        let ctx = self.ctx();
        let mut secrets = SessionSecrets::default();
        let mut plan = AskpassPlan::default();
        let register = |server: &askpass::AskpassServer, plan| {
            if tty {
                server.register(plan)
            } else {
                server.register_without_tty(plan)
            }
        };
        // Kasadan anahtar verilmeyecekse hostun anahtar dosyası denetlenir:
        // izinleri açıksa ya da satır sonları Windows biçimindeyse ssh onu
        // kullanamaz. O zaman düzeltilmiş kopyası, kasadaki anahtarlar gibi
        // geçici dosyayla verilir; kullanıcının dosyası değişmez.
        let vault_key = found.as_ref().is_some_and(|(_, c)| c.key.is_some());
        if !vault_key && let Some(identity) = spec.identity() {
            let file = gio::File::for_path(expand_home(identity.as_str()));
            if let Some(text) = crate::model::ssh_keys::usable_copy(&file).await
                && let Some((file, path)) = write_temp_key(&text)
            {
                tracing::info!("anahtar dosyası ssh'ye düzeltilmiş kopyayla veriliyor");
                spec = spec.with_identity(file);
                secrets.key_file = Some(path);
            }
        }

        // Kasada olmayan (ya da kabul edilmeyen) anahtar parolası pencerede
        // sorulup kasaya yazılabilir: anahtarın olası yolları ve yazılacağı yer.
        let mut learn: Option<(Vec<String>, LearnTarget)> = None;
        // Hostun anahtarı açıkça verilmemişse ssh `~/.ssh/config`teki
        // `IdentityFile`ları ya da varsayılan anahtarları dener: hangileri
        // olduğu `ssh -G` ile çözülür (yalnızca var olan dosyalar).
        let needs_target =
            (spec.host().is_some() && spec.identity().is_none() && ctx.vault.is_unlocked())
                || found.as_ref().is_some_and(|(_, c)| c.password.is_some());
        let target = if needs_target {
            match spec.resolve_command(&ctx.programs) {
                Some(cmd) => askpass::resolve_target(&cmd).await,
                None => None,
            }
        } else {
            None
        };
        let host_keys: Vec<String> = match spec.identity() {
            Some(identity) => vec![expand_home(identity.as_str())],
            None => target
                .as_ref()
                .map(|t| {
                    t.identities
                        .iter()
                        .map(|p| expand_home(p))
                        .filter(|p| std::path::Path::new(p).is_file())
                        .collect()
                })
                .unwrap_or_default(),
        };

        let Some((data, credential)) = found else {
            if let Some(host) = spec.host()
                && ctx.vault.is_unlocked()
                && !host_keys.is_empty()
            {
                learn = Some((host_keys, LearnTarget::Host(host.clone())));
            }
            if let Some(server) = &ctx.askpass {
                if let Some((paths, _)) = &learn {
                    plan = plan.learn_passphrase_any(paths);
                }
                let (env, token) = register(server, plan);
                self.set_learner(server, &token, &spec, learn);
                secrets.env = env;
                secrets.token = Some(token);
            }
            return (spec, secrets);
        };
        let (data, credential) = (&data, &credential);

        // Anahtar: çalışma dizinine (bellekte, 0700) geçici dosya olarak
        // yazılır; sekme kapanınca silinir.
        if let Some(key) = credential.key.as_ref().and_then(|id| data.key(id))
            && let Some((file, path)) = write_temp_key(&domain::keygen::normalize_private_key(
                key.private_key.expose(),
            ))
        {
            if let Some(pass) = &key.passphrase {
                plan = plan.with_passphrase(file.as_str(), pass.clone());
            }
            learn = Some((
                vec![file.as_str().to_string()],
                LearnTarget::Key(key.id.clone()),
            ));
            spec = spec.with_identity(file);
            secrets.key_file = Some(path);
        }

        // Hostun kendi anahtar dosyasının parolası (yol ssh'nin gösterdiği
        // biçimde: ~ açılmış; düzeltilmiş kopya verildiyse onun yolu).
        // Anahtar açıkça verilmemişse config'teki anahtarlardan ilk sorulana.
        if credential.key.is_none() {
            let paths = match spec.identity() {
                Some(identity) => vec![expand_home(identity.as_str())],
                None => host_keys,
            };
            if let Some(pass) = &credential.key_passphrase {
                plan = plan.with_passphrase_any(&paths, pass.clone());
            }
            if let Some(host) = spec.host()
                && !paths.is_empty()
            {
                learn = Some((paths, LearnTarget::Host(host.clone())));
            }
        }

        if let Some(password) = &credential.password {
            match &target {
                Some(t) => plan = plan.with_password(&t.user, &t.host, password.clone()),
                None => tracing::debug!("parola hedefi çözülemedi; terminalde sorulacak"),
            }
        }

        if let Some(server) = &ctx.askpass {
            if let Some((paths, _)) = &learn {
                plan = plan.learn_passphrase_any(paths);
            }
            let (env, token) = register(server, plan);
            self.set_learner(server, &token, &spec, learn);
            secrets.env = env;
            secrets.token = Some(token);
        }
        (spec, secrets)
    }

    /// Pencerede girilen anahtar parolasının kasaya yazılması (kullanıcı
    /// "Kasaya kaydet"i seçtiyse). Düzenleme panelinde de görünür.
    fn set_learner(
        &self,
        server: &askpass::AskpassServer,
        token: &str,
        spec: &SessionSpec,
        learn: Option<(Vec<String>, LearnTarget)>,
    ) {
        let Some((_, target)) = learn else {
            return;
        };
        let win = self.downgrade();
        let save = Rc::new(move |secret: Secret| {
            let Some(win) = win.upgrade() else {
                return;
            };
            let result = win.ctx().vault.update(|v| match &target {
                LearnTarget::Key(id) => v.set_key_passphrase(id, Some(secret)),
                LearnTarget::Host(host) => v.set_host_key_passphrase(host, secret),
            });
            match result {
                Ok(()) => win.toast("Anahtar parolası kasaya kaydedildi"),
                Err(e) => {
                    tracing::warn!("anahtar parolası kasaya yazılamadı: {e}");
                    win.toast(&format!("Anahtar parolası kaydedilemedi: {e}"));
                }
            }
        });
        server.set_learner(
            token,
            askpass::Learner {
                title: spec.title(),
                save,
            },
        );
    }

    /// Oturumu başlatır; `secrets` kasadan gelen ortam ve temizlikler.
    fn start_session(
        &self,
        spec: SessionSpec,
        secrets: SessionSecrets,
        placement: Placement,
    ) -> SessionGroup {
        let ctx = self.ctx();
        // Bağlantı paylaşımı: ayar açıksa aynı hedefin sekmeleri arasında
        // (ADR 0023), değilse yalnızca algılama gerekecekse bu oturumda.
        let control = if ctx.settings.get().hosts.share_connections {
            crate::model::connection_share::socket_for(&spec, &ctx.programs)
                .map(domain::Control::Shared)
        } else {
            self.os_probe_target(&spec)
                .and_then(|_| os_probe::new_control_socket())
                .map(domain::Control::Session)
        };
        // Kasadan anahtar verilmiyor ve dosya bu bilgisayarda yok (ör. host
        // başka bilgisayardan eşitlendi): ssh anahtarsız dener, nedeni söylenir.
        if secrets.key_file.is_none()
            && let Some(file) = spec.identity()
            && !std::path::Path::new(&super::key_adoption::expand_home(file.as_str())).exists()
        {
            self.toast(&format!(
                "Anahtar dosyası bu bilgisayarda yok: {}. Dosyanın olduğu bilgisayarda \
                 Anahtarlık › Kasaya al.",
                file.as_str()
            ));
        }
        let command = spec.command(&ctx.programs, control.as_ref());
        // Hostlar ekranı en son bağlanılan hosttan başlar.
        if let Some(key) = spec.host().cloned() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            ctx.library.update(|lib| lib.mark_used(&key, now));
        }
        let page = TerminalPage::new(spec, command, &ctx.settings.get().terminal);
        if ctx.settings.get().session_log.enabled && start_session_log(&page) {
            self.home().logs_changed();
        }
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
        page.connect_activity(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |page| win.mark_attention(page, false)
        ));
        page.connect_bell(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |page| win.mark_attention(page, true)
        ));
        let tab_view = &self.imp().tab_view;
        let group = match placement {
            // Sekme bu arada kapandıysa yeni sekmede açılır.
            Placement::Split(group, orientation) if group.parent().is_some() => {
                group.split(&page, orientation);
                group
            }
            _ => self.add_tab(&page),
        };
        page.connect_detach_requested(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |page| win.detach_pane(page)
        ));
        page.connect_close_requested(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |page| win.close_pane(page)
        ));
        self.update_tab(&group);
        if let Some(tab) = self.tab_of(&group) {
            tab_view.set_selected_page(&tab);
        }
        page.start();
        page.grab_focus();
        self.schedule_os_probe(&page, control.map(|c| c.path().clone()));
        group
    }

    /// Görünmeyen sekmede çıktı geldi ya da zil çaldı: sekmede mavi nokta
    /// (seçilince kalkar). Zil çaldığında pencere arkadaysa masaüstü
    /// bildirimi de gönderilir (içerik değil, yalnızca sekmenin adı).
    fn mark_attention(&self, page: &TerminalPage, bell: bool) {
        let Some(tab) = Self::group_of(page).and_then(|g| self.tab_of(&g)) else {
            return;
        };
        let visible =
            self.showing_tabs() && self.imp().tab_view.selected_page().as_ref() == Some(&tab);
        if bell && !self.is_active() {
            self.notify_bell(page);
        }
        if visible || tab.needs_attention() {
            return;
        }
        tab.set_needs_attention(true);
        self.imp().tab_strip.refresh();
    }

    fn notify_bell(&self, page: &TerminalPage) {
        let Some(app) = self.application() else {
            return;
        };
        let notification = gio::Notification::new(&page.display_title());
        notification.set_body(Some("Terminalde zil çaldı (komut bitmiş olabilir)."));
        // Tıklanınca pencere öne gelir (uygulamanın varsayılan eylemi).
        app.send_notification(Some("sshalperen-bell"), &notification);
    }

    /// Sekmenin başlığı, simgesi ve durum işareti odaktaki oturumdan gelir;
    /// bölünmüşse başlığa diğer bölmelerin sayısı eklenir.
    fn update_tab(&self, group: &SessionGroup) {
        self.update_split_actions();
        let Some(tab) = self.tab_of(group) else {
            return;
        };
        let pages = group.pages();
        let Some(page) = group.focused() else {
            return;
        };
        // Kayıt sürüyorsa sekmede görünsün (kullanıcı unutmasın).
        let rec = if pages.iter().any(TerminalPage::is_recording) {
            "⏺ "
        } else {
            ""
        };
        tab.set_title(&match pages.len() {
            0 | 1 => format!("{rec}{}", page.display_title()),
            n => format!("{rec}{} +{}", page.display_title(), n - 1),
        });
        tab.set_tooltip(
            &pages
                .iter()
                .map(|p| match p.custom_title() {
                    Some(custom) => format!("{custom} ({})", p.title()),
                    None => p.title(),
                })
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
        for page in &pages {
            let (letter, class, icon) = self.page_badge(page);
            page.set_avatar(letter, class, icon);
        }
        self.imp().tab_strip.refresh();
    }

    /// Oturumun harf avatarı: yerel kabukta $, hostta işletim sistemi.
    fn page_badge(&self, page: &TerminalPage) -> (&'static str, &'static str, Option<String>) {
        if matches!(page.spec(), Some(SessionSpec::LocalShell)) {
            return (LOCAL_BADGE.0, LOCAL_BADGE.1, None);
        }
        let os = page
            .spec()
            .and_then(SessionSpec::host)
            .and_then(|key| self.ctx().library.get().meta(key).os());
        let (letter, class) = os_badge(os);
        (letter, class, os.map(os_icon_name))
    }

    /// Sekme şeridindeki avatar ve durum noktası (odaktaki bölmeden).
    fn tab_info(&self, tab: &adw::TabPage) -> TabInfo {
        let Ok(group) = tab.child().downcast::<SessionGroup>() else {
            return TabInfo::default();
        };
        let pages = group.pages();
        let Some(page) = group.focused() else {
            return TabInfo::default();
        };
        let local = matches!(page.spec(), Some(SessionSpec::LocalShell));
        let (letter, color_class, icon) = self.page_badge(&page);
        let (dot_class, dot_tooltip) = if pages.iter().any(|p| p.state().is_finished()) {
            ("closed", "Bağlantı kapalı. Yeniden bağlanmak için Enter")
        } else if tab.needs_attention() {
            ("activity", "Yeni çıktı var")
        } else if local {
            ("local", "Yerel kabuk")
        } else {
            ("live", "Bağlı")
        };
        TabInfo {
            letter: letter.to_string(),
            icon,
            color_class,
            dot_class,
            dot_tooltip: dot_tooltip.to_string(),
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
            if let Some(tab) = self.tab_of(group) {
                self.imp().tab_view.close_page(&tab);
            }
        } else {
            group.remove(page);
        }
    }

    /// Ctrl+Shift+W: bölünmüş sekmede odaktaki bölme, değilse sekme kapanır.
    /// Açık bağlantı varsa önce sorulur.
    fn close_current(&self) {
        let tab_view = &self.imp().tab_view;
        if !self.showing_tabs() {
            return;
        }
        let Some(tab) = tab_view.selected_page() else {
            return;
        };
        let Some(group) = self.current_group().filter(|g| g.pages().len() > 1) else {
            tab_view.close_page(&tab);
            return;
        };
        if let Some(page) = group.focused() {
            self.close_pane(&page);
        }
    }

    /// Yeni sekme açar; içinde yalnızca `page` vardır.
    fn add_tab(&self, page: &TerminalPage) -> SessionGroup {
        let group = SessionGroup::new(page);
        group.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |group| win.update_tab(group)
        ));
        self.imp().tab_view.append(&group);
        group
    }

    /// Bölmeyi bulunduğu sekmeden çıkarıp kendi sekmesine taşır. Oturum
    /// yeniden başlamaz.
    fn detach_pane(&self, page: &TerminalPage) {
        let Some(group) = Self::group_of(page) else {
            return;
        };
        if group.pages().len() <= 1 {
            return;
        }
        let page = page.clone();
        group.remove(&page);
        let new_group = self.add_tab(&page);
        self.update_tab(&new_group);
        let tab_view = &self.imp().tab_view;
        if let Some(tab) = self.tab_of(&new_group) {
            tab_view.set_selected_page(&tab);
        }
        page.grab_focus();
    }

    /// Bölünmüş sekmede bir bölmeyi kapatır (bağlantı açıksa sorar); tek
    /// bölmeyse sekmeyi kapatır.
    fn close_pane(&self, page: &TerminalPage) {
        let Some(group) = Self::group_of(page) else {
            return;
        };
        if group.pages().len() <= 1 {
            if let Some(tab) = self.tab_of(&group) {
                self.imp().tab_view.close_page(&tab);
            }
            return;
        }
        let page = page.clone();
        if !page.is_live() {
            group.remove(&page);
            return;
        }
        let dialog = ConfirmDialog::new(
            "✕",
            Tone::Danger,
            "Bölme kapatılsın mı?",
            &format!("“{}” bölmesindeki bağlantı açık.", page.title()),
        );
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response("close", "Kapat", Look::Danger);
        dialog.set_default_response("close");
        dialog.connect_response(move |_, response| {
            if response == "close" {
                group.remove(&page);
            }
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
        let split = self.current_group().is_some_and(|g| g.pages().len() > 1);
        // Tüm sekmelere yayın: canlı oturum ikiden azsa kendiliğinden kapanır.
        let live: usize = super::session_group::all_groups()
            .iter()
            .map(|g| g.pages().iter().filter(|p| p.is_live()).count())
            .sum();
        if live < 2 {
            super::session_group::set_broadcast_all(false);
        }
        let all = super::session_group::broadcast_all();
        let broadcasting = self.current_group().is_some_and(|g| g.is_broadcasting());
        if let Some(action) = self
            .lookup_action(win::BROADCAST)
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(split || all);
            action.set_state(&broadcasting.to_variant());
        }
        if let Some(action) = self
            .lookup_action(win::BROADCAST_ALL)
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(live > 1);
            action.set_state(&all.to_variant());
        }
        self.imp().broadcast_button.set_visible(broadcasting);
        let panes = self.current_group().map_or(0, |g| g.pages().len());
        self.imp().broadcast_label.set_label(&if all {
            format!("◉ Yazdıkların tüm sekmelerdeki {live} oturuma gidiyor")
        } else {
            format!("◉ Yazdıkların bu sekmedeki {panes} bölmeye gidiyor")
        });
        self.imp().broadcast_strip.set_visible(broadcasting);
        self.imp().snippets_button.set_sensitive(on_session);
        // Tek bölmede Alt+ok terminale gitsin (eylem kapalıyken kısayol yutulmaz).
        if let Some(action) = self
            .lookup_action(win::SAVE_OUTPUT)
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(on_session);
        }
        if let Some(action) = self
            .lookup_action(win::RECORD_OUTPUT)
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(on_session);
            let recording = self.current_session().is_some_and(|p| p.is_recording());
            action.set_state(&recording.to_variant());
        }
        for name in [win::DETACH_PANE, win::FOCUS_PANE] {
            if let Some(action) = self.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                action.set_enabled(split);
            }
        }
        for name in [win::SPLIT_RIGHT, win::SPLIT_DOWN] {
            if let Some(action) = self.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                action.set_enabled(on_session);
            }
        }
    }

    /// Seçili sekmedeki odaktaki oturum (Hostlar sekmesinde `None`).
    /// Uygulamada kayıtlı hostları dosyaya yazar (ADR 0025): parola ve
    /// anahtarlar yazılmaz.
    fn export_hosts(&self) {
        let doc = domain::host_transfer::HostExport::from_library(&self.ctx().library.get());
        if doc.hosts.is_empty() {
            self.toast(
                "Uygulamada kayıtlı host yok. ~/.ssh/config hostlarını önce \
                 “Uygulamaya aktar” ile ekleyebilirsin.",
            );
            return;
        }
        let date = glib::DateTime::now_local()
            .and_then(|d| d.format("%Y-%m-%d"))
            .map(|d| format!("-{d}"))
            .unwrap_or_default();
        let dialog = gtk::FileDialog::builder()
            .title("Hostları dışa aktar")
            .accept_label("Dışa aktar")
            .initial_name(format!(
                "sshalperen-hostlar{date}.{}",
                domain::host_transfer::EXTENSION
            ))
            .modal(true)
            .build();
        dialog.save(
            Some(self),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = win)]
                self,
                move |result| {
                    let Some(path) = result.ok().and_then(|f| f.path()) else {
                        return;
                    };
                    match store::host_transfer::write(&path, &doc) {
                        Ok(()) => win.toast(&format!(
                            "{} host dışa aktarıldı (parola ve anahtarlar hariç)",
                            doc.hosts.len()
                        )),
                        Err(e) => win.toast(&format!("Dışa aktarılamadı: {e}")),
                    }
                }
            ),
        );
    }

    /// Dosyadaki hostları ekler (ADR 0025): önce özet gösterilip onay
    /// istenir; aynı host ikinci kez eklenmez, geçersiz olan atlanır.
    fn import_hosts(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("sshAlperen host dosyası"));
        filter.add_suffix(domain::host_transfer::EXTENSION);
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title("Hostları içe aktar")
            .accept_label("Seç")
            .filters(&filters)
            .modal(true)
            .build();
        dialog.open(
            Some(self),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = win)]
                self,
                move |result| {
                    let Some(path) = result.ok().and_then(|f| f.path()) else {
                        return;
                    };
                    match store::host_transfer::read(&path) {
                        Ok(doc) => win.confirm_import(doc),
                        Err(e) => win.toast(&format!("İçe aktarılamadı: {e}")),
                    }
                }
            ),
        );
    }

    fn confirm_import(&self, doc: domain::host_transfer::HostExport) {
        use super::confirm_dialog::{ConfirmDialog, Look, Tone};
        if doc.hosts.is_empty() {
            self.toast("Dosyada host yok");
            return;
        }
        const SHOWN: usize = 6;
        let mut lines: Vec<String> = doc
            .hosts
            .iter()
            .take(SHOWN)
            .map(|h| {
                let user = if h.user.is_empty() {
                    String::new()
                } else {
                    format!("{}@", h.user)
                };
                let clean = |s: &str| {
                    s.chars()
                        .filter(|c| !c.is_control())
                        .take(60)
                        .collect::<String>()
                };
                format!(
                    "{} — {}{}",
                    clean(&h.label),
                    clean(&user),
                    clean(&h.hostname)
                )
            })
            .collect();
        if doc.hosts.len() > SHOWN {
            lines.push(format!("… ve {} host daha", doc.hosts.len() - SHOWN));
        }
        let dialog = ConfirmDialog::new(
            "⇪",
            Tone::Accent,
            &format!("{} host içe aktarılsın mı?", doc.hosts.len()),
            "Hostlar grup, etiket ve yönlendirmeleriyle eklenir. Zaten olanlar \
             ikinci kez eklenmez. Parola ve anahtarlar dosyada yoktur; gerekirse \
             host panelinden seç.",
        );
        dialog.add_extra(
            &gtk::Label::builder()
                .label(lines.join("\n"))
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["dialog-box", "dialog-mono"])
                .build(),
        );
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response("import", "İçe aktar", Look::Primary);
        dialog.set_default_response("import");
        dialog.set_close_response("cancel");
        dialog.connect_response(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, response| {
                if response != "import" {
                    return;
                }
                let mut report = domain::host_transfer::ImportReport::default();
                win.ctx()
                    .library
                    .update(|lib| report = doc.import_into(lib));
                let mut parts = vec![format!("{} host eklendi", report.added)];
                if report.existing > 0 {
                    parts.push(format!("{} zaten vardı", report.existing));
                }
                if report.invalid > 0 {
                    parts.push(format!("{} geçersiz, atlandı", report.invalid));
                }
                win.toast(&parts.join(" · "));
            }
        ));
        dialog.present(Some(self));
    }

    /// Odaktaki bölmeye (tek bölmede sekmeye) ad verir; boş bırakılırsa
    /// sunucunun adına döner.
    fn rename_tab(&self) {
        let Some(page) = self.current_session() else {
            self.toast("Önce bir terminal sekmesi seç");
            return;
        };
        let current = page.custom_title().unwrap_or_else(|| page.title());
        super::dialogs::ask_name(
            self,
            "Sekmeyi yeniden adlandır",
            &format!("Boş bırakırsan “{}” adı kullanılır.", page.title()),
            "Adlandır",
            &current,
            |_| true,
            glib::clone!(
                #[weak]
                page,
                move |text| page.set_custom_title(domain::validate::tab_label(&text))
            ),
        );
    }

    /// Terminal yazı boyutu: `factor` ile çarpılır, `None` sıfırlar. Tüm
    /// pencerelerdeki bölmelere uygulanır (yeni bölmeler de bununla açılır).
    fn zoom(&self, factor: Option<f64>) {
        let current = super::terminal_page::font_scale();
        let scale = super::terminal_page::set_font_scale(factor.map_or(1.0, |f| current * f));
        for group in super::session_group::all_groups() {
            for page in group.pages() {
                page.set_font_scale(scale);
            }
        }
        if self.current_session().is_none() {
            return;
        }
        let title = format!("Yazı boyutu %{:.0}", scale * 100.0);
        let imp = self.imp();
        if let Some(toast) = imp.zoom_toast.borrow().as_ref() {
            toast.set_title(&title);
            return;
        }
        let toast = adw::Toast::builder().title(&title).timeout(2).build();
        toast.connect_dismissed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| {
                win.imp().zoom_toast.replace(None);
            }
        ));
        imp.toast_overlay.add_toast(toast.clone());
        imp.zoom_toast.replace(Some(toast));
    }

    fn current_session(&self) -> Option<TerminalPage> {
        self.current_group()?.focused()
    }

    // --- Ayarlar ---

    /// Ayar değişince açık terminallere uygula; kayıt hatasını göster.
    fn follow_settings(&self) {
        let settings = &self.ctx().settings;
        // Erişilebilirlik yoklaması: ayar açıksa; testlerde (sahte hostlar) hiç.
        let reach_on = |s: &domain::Settings| s.hosts.reachability && !crate::devtools::test_mode();
        self.ctx().reach.set_enabled(reach_on(&settings.get()));
        self.ctx()
            .vault
            .set_auto_lock(settings.get().vault.auto_lock());
        settings.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |service| {
                win.ctx().reach.set_enabled(reach_on(&service.get()));
                win.ctx()
                    .vault
                    .set_auto_lock(service.get().vault.auto_lock());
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
                    PreferencesDialog::new(&w.ctx().settings, &w.ctx().vault, &w.ctx().sync)
                        .present(Some(w));
                })
                .build(),
            gio::ActionEntry::builder(win::PREFERENCES_VAULT)
                .activate(|w: &Self, _, _| {
                    let dialog =
                        PreferencesDialog::new(&w.ctx().settings, &w.ctx().vault, &w.ctx().sync);
                    dialog.present(Some(w));
                    dialog.show_vault_section();
                })
                .build(),
            gio::ActionEntry::builder(win::AI_HOSTS)
                .activate(|w: &Self, _, _| w.choose_ai_hosts())
                .build(),
            gio::ActionEntry::builder(win::SHOW_SHORTCUTS)
                .activate(|w: &Self, _, _| shortcuts_dialog().present(Some(w)))
                .build(),
            gio::ActionEntry::builder(win::ABOUT)
                .activate(|w: &Self, _, _| about_dialog().present(Some(w)))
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
            gio::ActionEntry::builder(win::FOCUS_PANE)
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|w: &Self, _, param| {
                    let dir = param
                        .and_then(|p| p.get::<String>())
                        .and_then(|s| domain::layout::Direction::parse(&s));
                    if let (Some(dir), Some(group)) = (dir, w.current_group()) {
                        group.focus_neighbor(dir);
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::SPLIT_RIGHT)
                .activate(|w: &Self, _, _| w.split_current(gtk::Orientation::Horizontal))
                .build(),
            gio::ActionEntry::builder(win::DETACH_PANE)
                .activate(|w: &Self, _, _| {
                    if let Some(page) = w.current_session() {
                        w.detach_pane(&page);
                    }
                })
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
            gio::ActionEntry::builder(win::OPEN_SFTP)
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|w: &Self, _, param| {
                    let key = param
                        .and_then(|p| p.get::<String>())
                        .and_then(|t| HostKey::from_token(&t));
                    if let Some(key) = key {
                        w.open_host_in_sftp(&key);
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::INSTALL_KEY)
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|w: &Self, _, param| {
                    let id = param
                        .and_then(|p| p.get::<String>())
                        .and_then(|s| domain::vault::KeyId::new(&s).ok());
                    if let Some(id) = id {
                        w.ask_install_key(id);
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::CHECK_UPDATES)
                .activate(|w: &Self, _, _| w.check_updates(true))
                .build(),
            gio::ActionEntry::builder(win::RELOAD_HOSTS)
                .activate(|w: &Self, _, _| w.reload_hosts())
                .build(),
            gio::ActionEntry::builder(win::SNIPPETS)
                .activate(|w: &Self, _, _| {
                    if w.current_session().is_some() {
                        w.imp().snippets_button.popup();
                    }
                })
                .build(),
            gio::ActionEntry::builder(win::EXPORT_HOSTS)
                .activate(|w: &Self, _, _| w.export_hosts())
                .build(),
            gio::ActionEntry::builder(win::IMPORT_HOSTS)
                .activate(|w: &Self, _, _| w.import_hosts())
                .build(),
            gio::ActionEntry::builder(win::RENAME_TAB)
                .activate(|w: &Self, _, _| w.rename_tab())
                .build(),
            gio::ActionEntry::builder(win::FIND)
                .activate(|w: &Self, _, _| match w.current_session() {
                    Some(page) => page.show_find(),
                    None => w.toast("Önce bir terminal sekmesi seç"),
                })
                .build(),
            gio::ActionEntry::builder(win::ZOOM_IN)
                .activate(|w: &Self, _, _| w.zoom(Some(1.1)))
                .build(),
            gio::ActionEntry::builder(win::ZOOM_OUT)
                .activate(|w: &Self, _, _| w.zoom(Some(1.0 / 1.1)))
                .build(),
            gio::ActionEntry::builder(win::ZOOM_RESET)
                .activate(|w: &Self, _, _| w.zoom(None))
                .build(),
            gio::ActionEntry::builder(win::SHOW_LOGS)
                .activate(|w: &Self, _, _| {
                    w.show_home();
                    w.home().show_logs();
                })
                .build(),
            gio::ActionEntry::builder(win::MANAGE_SNIPPETS)
                .activate(|w: &Self, _, _| {
                    w.imp().snippets_button.popdown();
                    w.show_home();
                    w.home().show_snippets();
                })
                .build(),
            gio::ActionEntry::builder(win::BROADCAST)
                .state(false.to_variant())
                .activate(|w: &Self, _, _| {
                    // Tüm sekmelere yayın açıksa bu düğme/kısayol onu kapatır.
                    if super::session_group::broadcast_all() {
                        super::session_group::set_broadcast_all(false);
                    } else if let Some(group) = w.current_group() {
                        group.set_broadcast(!group.is_tab_broadcasting());
                        group.grab_focus();
                    }
                    w.update_split_actions();
                })
                .build(),
            gio::ActionEntry::builder(win::SAVE_OUTPUT)
                .activate(|w: &Self, _, _| w.save_output())
                .build(),
            gio::ActionEntry::builder(win::RECORD_OUTPUT)
                .state(false.to_variant())
                .activate(|w: &Self, _, _| w.toggle_recording())
                .build(),
            gio::ActionEntry::builder(win::BROADCAST_ALL)
                .state(false.to_variant())
                .activate(|w: &Self, _, _| {
                    let on = !super::session_group::broadcast_all();
                    super::session_group::set_broadcast_all(on);
                    if let Some(group) = w.current_group() {
                        group.grab_focus();
                    }
                    w.update_split_actions();
                })
                .build(),
            gio::ActionEntry::builder(win::RESTORE_SESSIONS)
                .activate(|w: &Self, _, _| w.restore_sessions())
                .build(),
        ];
        self.add_action_entries(entries);
        self.update_split_actions();
    }
}

impl Window {
    // --- Komut parçacıkları (ADR 0015) ---

    // --- Eşitleme (ADR 0027) ---

    fn setup_sync(&self) {
        let sync = self.ctx().sync.clone();
        sync.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.refresh_sync_button()
        ));
        self.imp().sync_button.connect_clicked(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| win.sync_button_clicked()
        ));
        self.refresh_sync_button();
        // Otomatik turdaki yeni hata bir kez bildirilir (Drive bağlı değil vb.);
        // düzelince sessizce kalkar.
        sync.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |sync| {
                let problem = sync.problem();
                let shown = win.imp().sync_problem.replace(problem.clone());
                if let Some(p) = problem
                    && shown.as_ref() != Some(&p)
                    && sync.is_enabled()
                {
                    win.toast(&format!("Eşitlenemedi: {p}"));
                }
            }
        ));
        sync.connect_new_conflicts(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, n| {
                win.toast(&format!(
                    "Eşitleme: {n} değişikliğin yerine başka bilgisayarın daha yeni \
                     sürümü geçti (Tercihler › Eşitleme › Çakışmalar)"
                ));
            }
        ));
        self.ctx().vault.connect_changed(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_| {
                glib::timeout_add_local_once(
                    Duration::from_secs(1),
                    glib::clone!(
                        #[weak]
                        win,
                        move || win.offer_sync()
                    ),
                );
            }
        ));
        // Kapanışta bekleyen tur bitsin (en çok birkaç saniye): son değişiklik
        // öbür bilgisayara gitmeden kapanmasın.
        self.connect_close_request(|win| {
            let sync = win.ctx().sync.clone();
            if win.imp().sync_flushed.get() || !sync.has_pending() {
                return glib::Propagation::Proceed;
            }
            win.imp().sync_flushed.set(true);
            win.toast("Eşitleniyor…");
            win.set_sensitive(false);
            glib::spawn_future_local(glib::clone!(
                #[weak]
                win,
                async move {
                    sync.finish_pending(Duration::from_secs(8)).await;
                    win.close();
                }
            ));
            glib::Propagation::Stop
        });
    }

    /// Başlıktaki bulut: kapalı (gri, çizili), eşitlendi (yeşil), sürüyor
    /// (mavi, yanıp söner), kasa kilitli (sarı), hata (kırmızı).
    fn refresh_sync_button(&self) {
        let ctx = self.ctx();
        let sync = &ctx.sync;
        let settings = sync.sync_settings();
        let (state, tooltip) = if !settings.is_enabled() {
            ("sync-off", "Eşitleme kapalı — açmak için tıkla".to_string())
        } else if sync.is_running() {
            ("sync-busy", "Eşitleniyor…".to_string())
        } else if !ctx.vault.is_unlocked() {
            (
                "sync-locked",
                "Kasa kilitli; eşitleme kasa açılınca sürer".to_string(),
            )
        } else if let Some(problem) = sync.problem() {
            ("sync-error", format!("Eşitlenemedi: {problem}"))
        } else {
            let when = settings
                .last_sync
                .map(|t| format!("Son eşitleme: {}", super::preferences::format_time(t)))
                .unwrap_or_else(|| "Henüz eşitlenmedi".into());
            let conflicts = sync.conflict_count();
            let tooltip = if conflicts > 0 {
                format!("Eşitlendi · {when} · {conflicts} çakışma")
            } else {
                format!("Eşitlendi · {when}")
            };
            ("sync-ok", tooltip)
        };
        let button = &self.imp().sync_button;
        for class in [
            "sync-off",
            "sync-ok",
            "sync-busy",
            "sync-locked",
            "sync-error",
        ] {
            button.remove_css_class(class);
        }
        button.add_css_class(state);
        button.set_icon_name(if state == "sync-off" {
            "sshalperen-cloud-off-symbolic"
        } else {
            "sshalperen-cloud-symbolic"
        });
        button.set_tooltip_text(Some(&tooltip));
    }

    /// Kapalıyken tanıtım (kasa açıksa), değilse Tercihler › Eşitleme.
    fn sync_button_clicked(&self) {
        let ctx = self.ctx();
        if !ctx.sync.is_enabled() && ctx.vault.is_unlocked() {
            self.show_sync_intro();
            return;
        }
        let dialog = PreferencesDialog::new(&ctx.settings, &ctx.vault, &ctx.sync);
        dialog.present(Some(self));
        dialog.show_sync_section();
    }

    /// Kasa açıkken eşitleme kapalıysa bir kez önerilir ("Sorma" denmediyse).
    /// Başka pencere açıksa o kapanınca.
    fn offer_sync(&self) {
        let ctx = self.ctx();
        let settings = ctx.settings.get().sync;
        if self.imp().sync_offered.get()
            || crate::devtools::test_mode()
            || !ctx.vault.is_unlocked()
            || settings.is_enabled()
            || settings.never_offer
        {
            return;
        }
        if self.visible_dialog().is_some() {
            glib::timeout_add_local_once(
                Duration::from_secs(2),
                glib::clone!(
                    #[weak(rename_to = win)]
                    self,
                    move || win.offer_sync()
                ),
            );
            return;
        }
        self.show_sync_intro();
    }

    /// Eşitleme tanıtımı; seçime göre açma akışı, kasaya alma ya da "sorma".
    fn show_sync_intro(&self) {
        self.imp().sync_offered.set(true);
        let win = self.downgrade();
        super::sync_intro::SyncIntro::new(self.disk_key_hosts(), move |choice| {
            let Some(win) = win.upgrade() else {
                return;
            };
            let ctx = win.ctx();
            match choice {
                super::sync_intro::Choice::Folder => {
                    let owner = win.clone();
                    super::sync_ui::enable(&win, &ctx.sync, move |result| match result {
                        Ok(_) => owner.toast("Eşitleme açıldı"),
                        Err(e) => owner.toast(&e),
                    });
                }
                super::sync_intro::Choice::AdoptKeys => win.home().adopt_keys(),
                super::sync_intro::Choice::Never => {
                    ctx.settings.update(|s| s.sync.never_offer = true);
                }
                super::sync_intro::Choice::Later => {}
            }
        })
        .present(Some(self));
    }

    /// Diskteki (bu bilgisayarda var olan) anahtar dosyasını kullanan host sayısı.
    fn disk_key_hosts(&self) -> usize {
        let ctx = self.ctx();
        let Some(data) = ctx.vault.data() else {
            return 0;
        };
        let model = ctx.hosts.model();
        let config: Vec<domain::HostEntry> = (0..model.n_items())
            .filter_map(|i| model.item(i).and_downcast::<HostObject>())
            .map(|h| h.entry().clone())
            .collect();
        domain::key_adoption::disk_key_uses(&ctx.library.get(), &config, &data)
            .into_iter()
            .filter(|u| std::path::Path::new(&super::key_adoption::expand_home(&u.path)).is_file())
            .map(|u| u.hosts.len())
            .sum()
    }

    fn setup_snippets(&self) {
        let popover = SnippetsPopover::new(&self.ctx().snippets);
        popover.connect_chosen(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, command, run| win.choose_snippet(&command, run)
        ));
        self.imp().snippets_button.set_popover(Some(&popover));
    }

    /// Değişkensiz parçacık doğrudan gider; `{{ad}}` varsa değerler sorulur.
    fn choose_snippet(&self, command: &str, run: bool) {
        let names = domain::snippet::variables(command);
        if names.is_empty() {
            self.send_snippet(domain::snippet::terminal_input(command, run).as_bytes());
        } else {
            self.ask_snippet_values(command.to_string(), run, names);
        }
    }

    fn ask_snippet_values(&self, command: String, run: bool, names: Vec<String>) {
        const SEND: &str = "send";
        let dialog = ConfirmDialog::new(
            "{ }",
            Tone::Accent,
            "Parçacık değerleri",
            "Komuttaki değişkenleri doldur; değerler olduğu gibi yazılır.",
        );
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["dialog-fields"])
            .build();
        let remembered = self.imp().snippet_values.borrow().clone();
        let rows: Vec<adw::EntryRow> = names
            .iter()
            .map(|name| {
                let row = adw::EntryRow::builder()
                    .title(name.as_str())
                    .activates_default(true)
                    .build();
                if let Some(value) = remembered.get(name) {
                    row.set_text(value);
                }
                list.append(&row);
                row
            })
            .collect();
        dialog.add_extra(&list);
        let preview = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::Char)
            .css_classes(["dialog-box", "dialog-mono"])
            .build();
        dialog.add_extra(&preview);
        dialog.set_note(if run {
            "Gönderince Enter da basılır; komut hemen çalışır."
        } else {
            "Komut yazılır; Enter'a sen basarsın."
        });
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response(SEND, if run { "Çalıştır" } else { "Yaz" }, Look::Primary);
        dialog.set_close_response("cancel");
        let values = {
            let (names, rows) = (names.clone(), rows.clone());
            move || -> Vec<(String, String)> {
                names
                    .iter()
                    .zip(&rows)
                    .map(|(n, r)| (n.clone(), r.text().trim().to_string()))
                    .collect()
            }
        };
        let values = Rc::new(values);
        let update = {
            let (dialog, preview, command, values) = (
                dialog.downgrade(),
                preview.clone(),
                command.clone(),
                values.clone(),
            );
            move || {
                let Some(dialog) = dialog.upgrade() else {
                    return;
                };
                let mut values = values();
                let complete = values.iter().all(|(_, v)| !v.is_empty());
                // Önizlemede boş değişken `{{ad}}` olarak görünür.
                values.retain(|(_, v)| !v.is_empty());
                let filled = domain::snippet::fill(&command, &values);
                match &filled {
                    Ok(text) => {
                        preview.set_label(text);
                        dialog.set_error(None);
                    }
                    Err(e) => {
                        preview.set_label(&command);
                        dialog.set_error(Some(&format!("Değer {e}")));
                    }
                }
                dialog.set_response_enabled(SEND, complete && filled.is_ok());
            }
        };
        let update = Rc::new(update);
        for row in &rows {
            let update = update.clone();
            row.connect_changed(move |_| update());
        }
        update();
        if let Some(first) = rows.iter().find(|r| r.text().is_empty()).or(rows.first()) {
            dialog.set_focus(Some(first));
        }
        dialog.connect_response(glib::clone!(
            #[weak(rename_to = win)]
            self,
            move |_, response| {
                if response != SEND {
                    return;
                }
                let values = values();
                let Ok(filled) = domain::snippet::fill(&command, &values) else {
                    return;
                };
                win.imp().snippet_values.borrow_mut().extend(values);
                win.send_snippet(domain::snippet::terminal_input(&filled, run).as_bytes());
            }
        ));
        dialog.present(Some(self));
    }

    /// Parçacığı odaktaki bölmeye yazar; yayın açıksa sekmedeki (ya da tüm
    /// sekmelerdeki) bölmelere.
    fn send_snippet(&self, input: &[u8]) {
        let (Some(group), Some(page)) = (self.current_group(), self.current_session()) else {
            self.toast("Parçacık için önce bir terminal sekmesi seç");
            return;
        };
        let targets = if super::session_group::broadcast_all() {
            super::session_group::all_groups()
                .iter()
                .flat_map(SessionGroup::pages)
                .collect()
        } else if group.is_broadcasting() {
            group.pages()
        } else {
            vec![page.clone()]
        };
        if !targets.iter().any(TerminalPage::is_live) {
            self.toast("Oturum kapalı; parçacık gönderilmedi");
            return;
        }
        for target in &targets {
            target.feed_input(input);
        }
        page.grab_focus();
    }

    /// "Oturum çıktısını kaydet…" (ADR 0021): odaktaki bölmenin geçmişi ve
    /// ekranı, kullanıcının seçtiği metin dosyasına (`0600`).
    fn save_output(&self) {
        let Some(page) = self.current_session() else {
            self.toast("Önce bir terminal sekmesi seç");
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title("Oturum çıktısını kaydet")
            .accept_label("Kaydet")
            .initial_name(output_file_name(&page, "txt"))
            .modal(true)
            .build();
        dialog.save(
            Some(self),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = win)]
                self,
                move |result| {
                    let Ok(file) = result else {
                        return;
                    };
                    match page.save_output(&file) {
                        Ok(()) => win.toast("Oturum çıktısı kaydedildi"),
                        Err(e) => win.toast(&format!("Kaydedilemedi: {e}")),
                    }
                }
            ),
        );
    }

    /// Sürekli kayıt (ADR 0021 eki): kapalıysa dosya sorulup başlar,
    /// açıksa durur.
    fn toggle_recording(&self) {
        let Some(page) = self.current_session() else {
            self.toast("Önce bir terminal sekmesi seç");
            return;
        };
        if let Some(path) = page.stop_recording() {
            self.toast(&format!("Kayıt durdu: {path}"));
            self.refresh_page_tab(&page);
            return;
        }
        let dialog = gtk::FileDialog::builder()
            .title("Oturum kaydı")
            .accept_label("Kaydetmeye başla")
            .initial_name(output_file_name(&page, "log"))
            .modal(true)
            .build();
        dialog.save(
            Some(self),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = win)]
                self,
                move |result| {
                    let Ok(file) = result else {
                        win.update_split_actions();
                        return;
                    };
                    match page.start_recording(&file) {
                        Ok(()) => win.toast("Kayıt başladı; durdurmak için menüden yeniden seç"),
                        Err(e) => win.toast(&format!("Kayıt başlatılamadı: {e}")),
                    }
                    win.refresh_page_tab(&page);
                }
            ),
        );
    }

    fn refresh_page_tab(&self, page: &TerminalPage) {
        match Self::group_of(page) {
            Some(group) => self.update_tab(&group),
            None => self.update_split_actions(),
        }
    }

    // --- Oturumları geri açma (ADR 0016) ---

    /// Pencere kapanırken açık oturumlar kaydedilir (yalnızca hedefleri).
    /// Kapanış onay penceresinden sonra bağlanır: vazgeçilirse çalışmaz.
    fn save_sessions_on_close(&self) {
        self.connect_close_request(|win| {
            if !crate::devtools::test_mode() {
                let mut names: Vec<Vec<Option<String>>> = Vec::new();
                let tabs: Vec<(Vec<PaneRef>, Option<domain::restore::Layout>)> = win
                    .groups()
                    .iter()
                    .filter_map(|g| {
                        let kept: Vec<TerminalPage> = g
                            .pages()
                            .into_iter()
                            .filter(|p| p.is_live() && p.spec().is_some())
                            .collect();
                        if kept.is_empty() {
                            return None;
                        }
                        let panes = kept
                            .iter()
                            .filter_map(|p| p.spec().map(PaneRef::of))
                            .collect::<Vec<_>>();
                        let layout = (kept.len() > 1).then(|| g.layout_of(&kept)).flatten();
                        names.push(kept.iter().map(TerminalPage::custom_title).collect());
                        Some((panes, layout))
                    })
                    .collect();
                let doc = OpenSessions::from_tabs_with_layouts(&tabs).with_names(&names);
                win.ctx().sessions.update(|d| *d = doc);
                win.ctx().sessions.flush();
            }
            glib::Propagation::Proceed
        });
    }

    /// Önceki kapanışta açık oturum varsa "Geri aç" önerilir; kendiliğinden açılmaz.
    fn offer_restore(&self) {
        let tabs = self.ctx().sessions.get().tabs();
        let panes: usize = tabs.iter().map(Vec::len).sum();
        if let Some(action) = self
            .lookup_action(win::RESTORE_SESSIONS)
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(panes > 0);
        }
        if panes == 0 || crate::devtools::test_mode() {
            return;
        }
        let title = if tabs.len() == panes {
            format!("Son kapanışta {panes} oturum açıktı")
        } else {
            format!("Son kapanışta {} sekmede {panes} oturum açıktı", tabs.len())
        };
        self.restore_toast(&title);
    }

    /// Kayıtlı sekmeleri sırayla açar: her sekmenin ilk oturumu yeni sekmede,
    /// diğerleri onun yanında bölme olarak; sonra kayıtlı bölme düzeni
    /// uygulanır. Silinmiş hostlar atlanır.
    fn restore_sessions(&self) {
        let doc = self.ctx().sessions.get();
        let tabs: Vec<_> = doc
            .tabs_with_layouts()
            .into_iter()
            .enumerate()
            .map(|(i, (panes, layout))| (panes, layout, doc.names_of(i)))
            .collect();
        if let Some(action) = self
            .lookup_action(win::RESTORE_SESSIONS)
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(false);
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = win)]
            self,
            async move {
                let mut skipped = 0;
                for (panes, layout, names) in tabs {
                    let mut group: Option<SessionGroup> = None;
                    let mut opened: Vec<TerminalPage> = Vec::new();
                    let total = panes.len();
                    for (pane, name) in panes.into_iter().zip(names) {
                        let Some(spec) = win.spec_for(&pane) else {
                            skipped += 1;
                            continue;
                        };
                        let placement = match &group {
                            Some(g) => Placement::Split(g.clone(), gtk::Orientation::Horizontal),
                            None => Placement::Tab,
                        };
                        let g = win.open_session_awaited(spec, placement).await;
                        if let Some(page) = g.focused() {
                            if name.is_some() {
                                page.set_custom_title(name);
                            }
                            opened.push(page);
                        }
                        group = Some(g);
                    }
                    // Kaydedilen bölme düzeni; bölme atlandıysa yan yana kalır.
                    if let (Some(group), Some(layout)) = (&group, &layout)
                        && opened.len() == total
                    {
                        group.arrange(layout, &opened);
                    }
                }
                if skipped > 0 {
                    win.toast(&format!("{skipped} oturumun hostu artık yok; açılmadı"));
                }
            }
        ));
    }

    fn spec_for(&self, pane: &PaneRef) -> Option<SessionSpec> {
        match pane {
            PaneRef::Local => Some(SessionSpec::LocalShell),
            PaneRef::Host(key) => self.home().session_for(key),
            PaneRef::Alias(alias) => Some(SessionSpec::ssh(Destination::Alias(alias.clone()))),
            PaneRef::Address(destination) => Some(SessionSpec::ssh(destination.clone())),
        }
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
    let dialog = ConfirmDialog::new(
        "⛨",
        Tone::Info,
        "Sunucunun kimliğini doğrula",
        &format!(
            "“{host}” ile ilk kez bağlanıyorsun. Parmak izini sunucu yöneticisinden \
             aldığınla karşılaştır."
        ),
    );
    // Gri kutu: "ED25519 parmak izi" ve eş aralıklı değer. Okunamadıysa
    // ssh'nin sorusu olduğu gibi gösterilir.
    let shown = question
        .fingerprint
        .clone()
        .unwrap_or_else(|| question.text.clone());
    let fingerprint = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .css_classes(["dialog-box"])
        .build();
    fingerprint.append(
        &gtk::Label::builder()
            .label(
                match (&question.fingerprint, question.key_type.as_deref()) {
                    (Some(_), Some(kind)) => format!("{kind} parmak izi"),
                    (Some(_), None) => "Parmak izi".to_string(),
                    (None, _) => "ssh'nin sorusu".to_string(),
                },
            )
            .xalign(0.0)
            .css_classes(["caption-label"])
            .build(),
    );
    fingerprint.append(
        &gtk::Label::builder()
            .label(&shown)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::Char)
            .css_classes(["dialog-mono"])
            .build(),
    );
    dialog.add_extra(&fingerprint);
    let copy = gtk::Button::builder()
        .label("⧉ Parmak izini kopyala")
        .css_classes(["dialog-button", "small"])
        .build();
    copy.connect_clicked(glib::clone!(
        #[weak]
        win,
        move |_| {
            win.clipboard().set_text(&shown);
            win.toast("Parmak izi panoya kopyalandı");
        }
    ));
    dialog.add_extra(&copy);
    dialog.set_close_response(REJECT);
    dialog.add_response(REJECT, "Vazgeç", Look::Plain);
    dialog.add_response(ACCEPT, "Güven ve bağlan", Look::Primary);
    // Yanlışlıkla Enter'la güvenilmesin.
    dialog.set_default_widget(None::<&gtk::Widget>);
    dialog.choose(win).await == ACCEPT
}

/// Tek alanlı çerçeveli kutu (tuvalde .fld): başlık küçük, değer altında.
fn dialog_field(row: &impl IsA<gtk::Widget>) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["dialog-fields"])
        .build();
    list.append(row);
    list
}

/// Anahtar parolası: pencerede sorulur, istenirse kasaya kaydedilir.
/// Vazgeçilirse terminalde sorulur (terminali olan oturumda).
async fn passphrase_dialog(
    win: &Window,
    question: &askpass::PassphraseQuestion,
) -> Option<askpass::PassphraseAnswer> {
    const OK: &str = "ok";
    const CANCEL: &str = "cancel";
    let entry = adw::PasswordEntryRow::builder()
        .title("Anahtar parolası")
        .activates_default(true)
        .build();
    let remember = gtk::CheckButton::builder()
        .label("Kasaya kaydet (sonraki bağlantılarda sorulmaz)")
        .active(true)
        .build();
    let dialog = ConfirmDialog::new(
        "⚿",
        Tone::Key,
        "Anahtar parolası",
        &format!(
            "“{}” için SSH anahtarının parolasını gir.",
            domain::sftp::display_name(question.title.as_bytes())
        ),
    );
    dialog.add_extra(&dialog_field(&entry));
    if question.retry {
        dialog.set_error(Some("Önceki parola kabul edilmedi."));
    }
    dialog.add_after(&remember);
    let cancel = if question.tty {
        "Terminalde yaz"
    } else {
        "Vazgeç"
    };
    dialog.add_response(CANCEL, cancel, Look::Plain);
    dialog.add_response(OK, "Gönder", Look::Primary);
    dialog.set_focus(Some(&entry));
    let response = dialog.choose(win).await;
    let secret = Secret::new(entry.text().as_str());
    entry.set_text("");
    (response == OK && !secret.is_empty()).then(|| askpass::PassphraseAnswer {
        secret,
        remember: remember.is_active(),
    })
}

/// Terminalsiz bağlantının (SFTP) sorusu: parola gizli yazılır. `None`:
/// vazgeçildi.
async fn prompt_dialog(win: &Window, prompt: &str) -> Option<Secret> {
    const OK: &str = "ok";
    const CANCEL: &str = "cancel";
    let hide = domain::askpass::hides_input(prompt);
    let entry: adw::EntryRow = if hide {
        adw::PasswordEntryRow::builder()
            .title("Yanıt")
            .activates_default(true)
            .build()
            .upcast()
    } else {
        adw::EntryRow::builder()
            .title("Yanıt")
            .activates_default(true)
            .build()
    };
    let dialog = ConfirmDialog::new("?", Tone::Neutral, "Bağlantı soruyor", "ssh'nin sorusu:");
    // Soru terminaldeki gibi koyu kutuda.
    dialog.add_extra(
        &gtk::Label::builder()
            .label(domain::sftp::display_name(prompt.trim().as_bytes()))
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .css_classes(["dialog-terminal", "dialog-mono"])
            .build(),
    );
    dialog.add_extra(&dialog_field(&entry));
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    dialog.add_response(OK, "Gönder", Look::Primary);
    dialog.set_focus(Some(&entry));
    let response = dialog.choose(win).await;
    let text = entry.text().to_string();
    entry.set_text("");
    (response == OK).then(|| Secret::new(text))
}

/// Özel başlıklı bildirimin `toast` düğümüne CSS sınıfı ekler (AdwToast'ın
/// kendi sınıf ayarı yok; başlık bileşeni yerleşince ataları bulunur).
fn mark_toast(title: &impl IsA<gtk::Widget>, class: &'static str) {
    title.connect_realize(move |w| {
        let mut node = w.parent();
        while let Some(n) = node {
            if n.css_name() == "toast" {
                n.add_css_class(class);
                break;
            }
            node = n.parent();
        }
    });
}

/// Klavye kısayolları penceresi; içerik `actions::SHORTCUTS` kaydından gelir.
fn shortcuts_dialog() -> adw::ShortcutsDialog {
    let dialog = adw::ShortcutsDialog::new();
    let mut sections: Vec<(&str, adw::ShortcutsSection)> = Vec::new();
    let registered = actions::SHORTCUTS
        .iter()
        .map(|s| (s.section, s.title, s.accels.join(" ")));
    let hints = actions::HINTS
        .iter()
        .map(|h| (h.section, h.title, h.accels.to_string()));
    for (name, title, accels) in registered.chain(hints) {
        let section = match sections.iter().find(|(n, _)| *n == name) {
            Some((_, section)) => section.clone(),
            None => {
                let section = adw::ShortcutsSection::new(Some(name));
                sections.push((name, section.clone()));
                section
            }
        };
        section.add(adw::ShortcutsItem::new(title, &accels));
    }
    for (_, section) in sections {
        dialog.add(section);
    }
    dialog
}

/// Uygulama hakkında penceresi.
fn about_dialog() -> adw::AboutDialog {
    let repository = domain::update::RELEASES_PAGE.trim_end_matches("/releases");
    adw::AboutDialog::builder()
        .application_name("sshAlperen")
        // Geliştirme sürümünün kimliği farklıdır; simge her zaman asıl kimlikle.
        .application_icon("io.github.alperen_cpu.SshAlperen")
        .version(env!("CARGO_PKG_VERSION"))
        .comments("GNOME için SSH ve SFTP istemcisi")
        .license_type(gtk::License::Gpl30)
        .website(repository)
        .issue_url(format!("{repository}/issues"))
        .build()
}

/// Oturum çıktısı/kaydı için önerilen dosya adı: `<başlık>-YYYY-MM-DD-HHMM.<uzantı>`.
fn output_file_name(page: &TerminalPage, ext: &str) -> String {
    let stamp = glib::DateTime::now_local()
        .and_then(|d| d.format("%Y-%m-%d-%H%M"))
        .map(|d| d.to_string())
        .unwrap_or_default();
    let name: String = page
        .title()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{name}-{stamp}.{ext}")
}

/// Otomatik oturum kaydını açar (ADR 0024): yalnızca ssh oturumlarında.
/// Dosya açılamazsa oturum yine başlar, yalnızca günlüğe uyarı düşer.
/// Kayıt dosyası açıldıysa `true`.
fn start_session_log(page: &TerminalPage) -> bool {
    let Some(spec) = page.spec() else {
        return false;
    };
    if matches!(spec, SessionSpec::LocalShell) {
        return false;
    }
    let now = glib::DateTime::now_local().ok();
    let format = |f: &str| {
        now.as_ref()
            .and_then(|d| d.format(f).ok())
            .map(|d| d.to_string())
            .unwrap_or_default()
    };
    let title = page.title();
    let name = domain::session_log::file_name(&format("%Y-%m-%d_%H%M%S"), &title);
    match store::session_logs::create(&name) {
        Ok((file, path)) => {
            let address = spec.subtitle().unwrap_or_else(|| title.clone());
            let header =
                domain::session_log::header(&title, &address, &format("%Y-%m-%d %H:%M:%S"));
            page.start_session_log(file, path.display().to_string(), &header);
            true
        }
        Err(e) => {
            tracing::warn!("oturum kaydı açılamadı: {e}");
            false
        }
    }
}
