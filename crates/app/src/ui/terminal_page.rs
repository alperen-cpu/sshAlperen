//! Bir sekmenin içeriği: VTE terminali ve içinde çalışan oturum.
//!
//! Oturumun ne olduğu (`SessionSpec`), nasıl başlatılacağı (`CommandLine`) ve
//! hangi durumda olduğu (`SessionState`) `domain`de tanımlıdır; bu bileşen
//! yalnızca VTE olaylarını durum makinesine iletir ve sonucu gösterir.
//! Bağlantı bitince üstte bir şerit "Çıktıyı kopyala" ve "Yeniden bağlan"
//! sunar. Terminalde seçilen metin otomatik olarak panoya kopyalanır.
//! Ekran bölünmüşken üstte ince bir başlık şeridi görünür: tutup sürükleyerek
//! bölme taşınır ya da ayrı sekme yapılır (ADR 0009); düğmeleri aynı işi ve
//! kapatmayı yapar. Ne yapılacağına pencere karar verir (sinyaller).

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::settings::TerminalSettings;
use domain::{CommandLine, ExitStatus, SessionEvent, SessionSpec, SessionState};
use gtk::glib::subclass::Signal;
use gtk::{gdk, gio, glib, pango};
use vte4::prelude::*;

use super::host_card::tag_color_class;
use super::palette;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TerminalPage {
        pub terminal: vte4::Terminal,
        /// Bağlantı bitince görünen şerit.
        pub bar: gtk::Revealer,
        /// Bölünmüş ekrandaki başlık şeridi (tek bölmede gizli).
        pub header: gtk::Box,
        pub header_label: gtk::Label,
        /// Başlık şeridinde adın baş harfi (renk addan türetilir).
        pub header_avatar: gtk::Label,
        /// Başlık şeridinde adres (`user@host`; başlık zaten adresse gizli).
        pub header_address: gtk::Label,
        /// Yayın açıkken görünen "YAYIN" rozeti.
        pub header_badge: gtk::Label,
        pub bar_label: gtk::Label,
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
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("state-changed").build(),
                    // Başlık şeridindeki düğmeler.
                    Signal::builder("detach-requested").build(),
                    Signal::builder("close-requested").build(),
                ]
            })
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

            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.append(&obj.build_header());
            content.append(&obj.build_bar());
            content.append(term);
            obj.set_child(Some(&content));

            // Seçilen metin panoya kopyalanır (sürükleme bitince, bir kez).
            let pending = Rc::new(Cell::new(None::<glib::SourceId>));
            term.connect_selection_changed(move |term| {
                if let Some(old) = pending.take() {
                    old.remove();
                }
                if !term.has_selection() {
                    return;
                }
                let inner = pending.clone();
                pending.set(Some(glib::timeout_add_local_once(
                    Duration::from_millis(250),
                    glib::clone!(
                        #[weak]
                        term,
                        move || {
                            inner.take();
                            if term.has_selection() {
                                term.copy_clipboard_format(vte4::Format::Text);
                            }
                        }
                    ),
                )));
            });

            // Sağ tık panodakini yapıştırır (PuTTY/Termius gibi). Yakalama
            // aşamasında alınır; fareyi izleyen programlara (vim, htop) gitmez.
            let right_click = gtk::GestureClick::builder()
                .button(gtk::gdk::BUTTON_SECONDARY)
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build();
            right_click.connect_pressed(glib::clone!(
                #[weak]
                term,
                move |gesture, _, _, _| {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    term.grab_focus();
                    TerminalExt::paste_clipboard(&term);
                }
            ));
            term.add_controller(right_click);

            // Yayın açıksa yazılanlar gruptaki diğer bölmelere de gider.
            // `commit` yalnızca kullanıcı girdisinde (tuş, yapıştırma) yayılır;
            // `feed_child` ile gelen metin yeniden yayılmaz (döngü olmaz).
            term.connect_commit(glib::clone!(
                #[weak]
                obj,
                move |_, text, _| {
                    if let Some(group) = crate::ui::session_group::SessionGroup::of(&obj) {
                        group.broadcast_from(&obj, text.as_bytes());
                    }
                }
            ));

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

            // Odak alan oturum, içinde bulunduğu bölünmüş ekranın odaktaki
            // bölmesi olur. Grup her seferinde yeniden bulunur: bölme
            // sürüklenip başka sekmeye taşınabilir.
            let focus = gtk::EventControllerFocus::new();
            focus.connect_enter(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    if let Some(group) = crate::ui::session_group::SessionGroup::of(&obj) {
                        group.set_focused(&obj);
                    }
                }
            ));
            obj.add_controller(focus);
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
    /// Bölünmüş ekranda bölmenin başlık şeridi: oturum adı, ayrı sekmeye al,
    /// kapat. Şeridin kendisi sürüklenebilir (içerik: bu sayfa).
    fn build_header(&self) -> gtk::Box {
        let imp = self.imp();
        let header = &imp.header;
        header.set_visible(false);
        header.set_spacing(4);
        header.add_css_class("pane-header");
        header.set_cursor_from_name(Some("grab"));
        header.set_tooltip_text(Some(
            "Sürükle: sekme çubuğuna bırakınca ayrı sekme olur, başka bölmenin kenarına bırakınca oraya taşınır",
        ));
        let grip = gtk::Image::from_icon_name("list-drag-handle-symbolic");
        grip.add_css_class("dim-label");
        let avatar = &imp.header_avatar;
        avatar.set_valign(gtk::Align::Center);
        avatar.add_css_class("pane-avatar");
        let label = &imp.header_label;
        label.set_xalign(0.0);
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.add_css_class("pane-title");
        let address = &imp.header_address;
        address.set_xalign(0.0);
        address.set_hexpand(true);
        address.set_ellipsize(pango::EllipsizeMode::End);
        address.add_css_class("dim-label");
        let badge = &imp.header_badge;
        badge.set_label("YAYIN");
        badge.set_visible(false);
        badge.set_valign(gtk::Align::Center);
        badge.set_tooltip_text(Some("Yazdıkların bu sekmedeki tüm bölmelere gidiyor"));
        badge.add_css_class("broadcast-badge");
        let detach = gtk::Button::builder()
            .icon_name("window-new-symbolic")
            .tooltip_text("Ayrı sekmeye al")
            .css_classes(["flat", "circular"])
            .build();
        detach.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.emit_by_name::<()>("detach-requested", &[])
        ));
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Bölmeyi kapat")
            .css_classes(["flat", "circular"])
            .build();
        close.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.emit_by_name::<()>("close-requested", &[])
        ));
        header.append(&grip);
        header.append(avatar);
        header.append(label);
        header.append(address);
        header.append(badge);
        header.append(&detach);
        header.append(&close);

        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::MOVE);
        drag.connect_prepare(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[upgrade_or]
            None,
            move |_, _, _| Some(gdk::ContentProvider::for_value(&page.to_value()))
        ));
        drag.connect_drag_begin(glib::clone!(
            #[weak]
            header,
            move |source, _| {
                let icon = gtk::WidgetPaintable::new(Some(&header));
                source.set_icon(Some(&icon), 16, 16);
            }
        ));
        header.add_controller(drag);
        header.clone()
    }

    /// Başlık şeridi yalnızca ekran bölünmüşken görünür (`SessionGroup`).
    pub fn set_header_visible(&self, visible: bool) {
        let imp = self.imp();
        let title = self.title();
        imp.header_label.set_label(&title);
        let initial: String = title
            .chars()
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .collect();
        imp.header_avatar.set_label(&initial);
        imp.header_avatar
            .set_css_classes(&["pane-avatar", tag_color_class(&title)]);
        let address = self
            .spec()
            .and_then(SessionSpec::subtitle)
            .unwrap_or_default();
        imp.header_address.set_label(&address);
        imp.header.set_visible(visible);
    }

    /// Yayın açıkken başlık şeridindeki rozet (`SessionGroup`).
    pub fn set_broadcast_badge(&self, on: bool) {
        self.imp().header_badge.set_visible(on);
    }

    pub fn connect_detach_requested<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "detach-requested",
            false,
            glib::closure_local!(move |page: &Self| f(page)),
        )
    }

    pub fn connect_close_requested<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "close-requested",
            false,
            glib::closure_local!(move |page: &Self| f(page)),
        )
    }
    /// Bağlantı bitince görünen şerit: durum, çıktıyı kopyala, yeniden bağlan.
    fn build_bar(&self) -> gtk::Revealer {
        let imp = self.imp();
        let label = &imp.bar_label;
        label.set_hexpand(true);
        label.set_xalign(0.0);
        label.set_wrap(true);
        let copy = gtk::Button::builder()
            .label("Çıktıyı kopyala")
            .tooltip_text("Terminalde görünen metni panoya kopyalar")
            .valign(gtk::Align::Center)
            .build();
        copy.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.copy_screen()
        ));
        let reconnect = gtk::Button::builder()
            .label("Yeniden bağlan")
            .valign(gtk::Align::Center)
            .css_classes(["suggested-action"])
            .build();
        reconnect.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                page.restart();
                page.grab_focus();
            }
        ));
        let row = gtk::Box::builder()
            .spacing(8)
            .css_classes(["session-bar"])
            .build();
        row.append(label);
        row.append(&copy);
        row.append(&reconnect);
        imp.bar.set_child(Some(&row));
        imp.bar.clone()
    }

    /// Terminalde görünen metni (ör. bağlantı hatası) panoya kopyalar.
    fn copy_screen(&self) {
        let term = &self.imp().terminal;
        let text = term.text_format(vte4::Format::Text).unwrap_or_default();
        let text = text.trim_end();
        if !text.is_empty() {
            term.clipboard().set_text(text);
            self.imp().bar_label.set_label("Çıktı panoya kopyalandı.");
        }
    }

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

    /// Metni, kullanıcı yazmış gibi oturuma gönderir (parçacık, yayın).
    /// Bitmiş oturuma gitmez.
    pub fn feed_input(&self, data: &[u8]) {
        if self.is_live() {
            self.imp().terminal.feed_child(data);
        }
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
        let (bar, label) = (&self.imp().bar, &self.imp().bar_label);
        match &state {
            SessionState::Exited(status) if !status.success() => {
                label.set_label(&format!(
                    "Bağlantı sona erdi ({status}). Enter ile de yeniden bağlanabilirsin."
                ));
                bar.set_reveal_child(true);
            }
            SessionState::Failed(msg) => {
                label.set_label(&format!("Başlatılamadı: {msg}"));
                bar.set_reveal_child(true);
            }
            _ => bar.set_reveal_child(false),
        }
        self.imp().state.replace(state);
        self.emit_by_name::<()>("state-changed", &[]);
    }
}
