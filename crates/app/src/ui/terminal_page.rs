//! Bir sekmenin içeriği: VTE terminali ve içinde çalışan oturum.
//!
//! Oturumun ne olduğu (`SessionSpec`), nasıl başlatılacağı (`CommandLine`) ve
//! hangi durumda olduğu (`SessionState`) `domain`de tanımlıdır; bu bileşen
//! yalnızca VTE olaylarını durum makinesine iletir ve sonucu gösterir.
//! Bağlantı bitince üstte bir şerit (`AdwBanner`) "Yeniden bağlan" sunar.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::settings::TerminalSettings;
use domain::{CommandLine, ExitStatus, SessionEvent, SessionSpec, SessionState};
use gtk::glib::subclass::Signal;
use gtk::{gdk, gio, glib, pango};
use vte4::prelude::*;

use super::palette;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TerminalPage {
        pub terminal: vte4::Terminal,
        pub banner: adw::Banner,
        pub spec: OnceCell<SessionSpec>,
        pub command: OnceCell<CommandLine>,
        /// Sürece eklenen ortam değişkenleri (`KEY=değer`; askpass).
        pub env: RefCell<Vec<String>>,
        pub state: RefCell<SessionState>,
        /// Sekme kapanınca çalışır: geçici anahtarı siler, askpass kaydını kaldırır.
        pub cleanups: RefCell<Vec<Box<dyn FnOnce()>>>,
        /// Yeniden bağlanmadan hemen önce çalışır (askpass cevaplarını yeniler).
        pub restart_hooks: RefCell<Vec<Box<dyn Fn()>>>,
    }

    impl std::fmt::Debug for TerminalPage {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("TerminalPage")
                .field("spec", &self.spec)
                .field("state", &self.state)
                .finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TerminalPage {
        const NAME: &'static str = "SshAlperenTerminalPage";
        type Type = super::TerminalPage;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for TerminalPage {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("state-changed").build()])
        }

        fn dispose(&self) {
            for cleanup in self.cleanups.take() {
                cleanup();
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            let term = &self.terminal;
            term.set_hexpand(true);
            term.set_vexpand(true);
            term.set_scroll_on_keystroke(true);
            term.set_property("pointer-autohide", true);
            palette::follow_style(term);

            self.banner.set_button_label(Some("Yeniden bağlan"));
            self.banner.connect_button_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.restart();
                    obj.grab_focus();
                }
            ));
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.append(&self.banner);
            content.append(term);
            obj.set_child(Some(&content));

            term.connect_child_exited(glib::clone!(
                #[weak]
                obj,
                move |_, status| {
                    obj.apply(SessionEvent::ChildExited(ExitStatus::from_wait_status(
                        status,
                    )));
                }
            ));

            // Oturum bittiyse Enter yeniden bağlar.
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, _| {
                    if obj.state().is_finished()
                        && matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                    {
                        obj.restart();
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
            ));
            term.add_controller(keys);
        }
    }

    impl WidgetImpl for TerminalPage {
        fn grab_focus(&self) -> bool {
            self.terminal.grab_focus()
        }
    }

    impl BinImpl for TerminalPage {}
}

glib::wrapper! {
    pub struct TerminalPage(ObjectSubclass<imp::TerminalPage>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TerminalPage {
    pub fn new(spec: SessionSpec, command: CommandLine, settings: &TerminalSettings) -> Self {
        let page: Self = glib::Object::new();
        let imp = page.imp();
        let _ = imp.spec.set(spec);
        let _ = imp.command.set(command);
        page.apply_settings(settings);
        page
    }

    /// Terminal ayarlarını uygular; açık sekmelerde ayar değiştiğinde de çağrılır.
    /// Yazı tipi yoksa sistemin eş aralıklı yazı tipine dönülür.
    pub fn apply_settings(&self, settings: &TerminalSettings) {
        let term = &self.imp().terminal;
        term.set_scrollback_lines(settings.scrollback_lines.into());
        let font = settings
            .font
            .as_deref()
            .map(pango::FontDescription::from_string);
        term.set_font(font.as_ref());
    }

    /// Sürece eklenecek ortam değişkenleri (başlatmadan önce).
    pub fn set_env(&self, env: Vec<String>) {
        self.imp().env.replace(env);
    }

    /// Sekme kapanınca (sayfa yok edilince) çalışacak temizlik.
    pub fn add_cleanup(&self, f: impl FnOnce() + 'static) {
        self.imp().cleanups.borrow_mut().push(Box::new(f));
    }

    pub fn add_restart_hook(&self, f: impl Fn() + 'static) {
        self.imp().restart_hooks.borrow_mut().push(Box::new(f));
    }

    pub fn spec(&self) -> Option<&SessionSpec> {
        self.imp().spec.get()
    }

    /// Süreç çalışıyor mu (kapatmadan önce onay için)?
    pub fn is_live(&self) -> bool {
        matches!(self.state(), SessionState::Starting | SessionState::Running)
    }

    pub fn title(&self) -> String {
        self.imp()
            .spec
            .get()
            .map(SessionSpec::title)
            .unwrap_or_default()
    }

    pub fn state(&self) -> SessionState {
        self.imp().state.borrow().clone()
    }

    /// Süreci başlatır. Komut doğrudan çalıştırılır: kabuk yorumlaması ve
    /// `PATH` araması yoktur (program yolu mutlaktır).
    pub fn start(&self) {
        let Some(command) = self.imp().command.get() else {
            return;
        };
        let argv: Vec<&str> = command.argv().iter().map(String::as_str).collect();
        let env = self.imp().env.borrow().clone();
        let env: Vec<&str> = env.iter().map(String::as_str).collect();
        self.imp().terminal.spawn_async(
            vte4::PtyFlags::DEFAULT,
            None,
            &argv,
            &env,
            glib::SpawnFlags::DEFAULT,
            || {},
            -1,
            None::<&gio::Cancellable>,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |result| match result {
                    Ok(_) => page.apply(SessionEvent::Spawned),
                    Err(e) => page.apply(SessionEvent::SpawnFailed(e.to_string())),
                }
            ),
        );
    }

    /// Bitmiş bir oturumu aynı tanımla yeniden başlatır. Önceki çıktı kaydırma
    /// geçmişinde kalır.
    pub fn restart(&self) {
        if !self.state().is_finished() {
            return;
        }
        self.imp().terminal.feed(b"\r\n");
        for hook in self.imp().restart_hooks.borrow().iter() {
            hook();
        }
        self.apply(SessionEvent::Restart);
        self.start();
    }

    pub fn copy_selection(&self) {
        self.imp()
            .terminal
            .copy_clipboard_format(vte4::Format::Text);
    }

    pub fn paste(&self) {
        TerminalExt::paste_clipboard(&self.imp().terminal);
    }

    pub fn connect_state_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "state-changed",
            false,
            glib::closure_local!(move |page: &Self| f(page)),
        )
    }

    fn apply(&self, event: SessionEvent) {
        let next = self.imp().state.borrow().on(event);
        let state = match next {
            Ok(state) => state,
            // Ör. süreç, başlatma geri çağrısından önce bittiyse: zararsız, yok say.
            Err(e) => {
                tracing::debug!("{e}");
                return;
            }
        };
        let banner = &self.imp().banner;
        match &state {
            SessionState::Exited(status) if !status.success() => {
                banner.set_title(&format!(
                    "Bağlantı sona erdi ({status}). Enter ile de yeniden bağlanabilirsin."
                ));
                banner.set_revealed(true);
            }
            SessionState::Failed(msg) => {
                // Banner başlığı Pango işaretlemesi yorumlar; hata metni kaçırılır.
                banner.set_title(&format!("Başlatılamadı: {}", glib::markup_escape_text(msg)));
                banner.set_revealed(true);
            }
            _ => banner.set_revealed(false),
        }
        self.imp().state.replace(state);
        self.emit_by_name::<()>("state-changed", &[]);
    }
}
