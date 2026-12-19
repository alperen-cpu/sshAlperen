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

/// Oturum kaydı (`script` gibi): tamamlanan her satır zaman damgasıyla
/// dosyaya eklenir. Kullanıcının başlattığı (ADR 0021 eki) ya da ayar
/// açıksa her ssh oturumunda kendiliğinden (ADR 0024). Satırlar VTE'nin
/// mutlak satır numaralarıyla izlenir; tam ekran programlar (vim, top) düz
/// metin olarak yalnızca kaydırılan satırlarıyla görünür.
pub struct Recording {
    out: Box<dyn std::io::Write>,
    /// Henüz yazılmamış ilk satır.
    next_row: i64,
    /// Kaydın yazıldığı yer (kullanıcıya gösterilir).
    pub path: String,
    /// Otomatik kayıt mı (kullanıcının "sürekli kaydet"i değil).
    auto: bool,
    written: u64,
}

impl std::fmt::Debug for Recording {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recording")
            .field("path", &self.path)
            .field("auto", &self.auto)
            .finish_non_exhaustive()
    }
}

impl Recording {
    /// Yazar; boyut sınırı aşılırsa not düşüp `false` döner (kayıt biter).
    fn write(&mut self, text: &str) -> bool {
        if let Err(e) = self.out.write_all(text.as_bytes()) {
            tracing::warn!("oturum kaydı yazılamadı: {e}");
            return false;
        }
        self.written += text.len() as u64;
        if self.written > domain::session_log::MAX_LOG_BYTES {
            let note = domain::session_log::event(&clock(), "Kayıt boyut sınırına ulaştı; durdu.");
            let _ = self.out.write_all(note.as_bytes());
            return false;
        }
        true
    }
}

thread_local! {
    /// Terminal yazı boyutu çarpanı (Ctrl+artı/eksi/0); oturum boyunca
    /// tüm bölmelerde ortak, saklanmaz. Yeni bölmeler bununla açılır.
    static FONT_SCALE: Cell<f64> = const { Cell::new(1.0) };
}

pub const FONT_SCALE_MIN: f64 = 0.5;
pub const FONT_SCALE_MAX: f64 = 3.0;

pub fn font_scale() -> f64 {
    FONT_SCALE.with(Cell::get)
}

/// Yeni çarpanı sınırlar içinde kaydeder ve döndürür.
pub fn set_font_scale(scale: f64) -> f64 {
    let scale = scale.clamp(FONT_SCALE_MIN, FONT_SCALE_MAX);
    FONT_SCALE.with(|s| s.set(scale));
    scale
}

/// Şu anki saat (`SS:DD:ss`), kayıt satırları için.
fn clock() -> String {
    glib::DateTime::now_local()
        .and_then(|d| d.format("%H:%M:%S"))
        .map(|d| d.to_string())
        .unwrap_or_default()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TerminalPage {
        pub terminal: vte4::Terminal,
        /// Bağlantı bitince altta görünen kart.
        pub bar: gtk::Revealer,
        /// ssh ilk çıktısını verene kadar ortada "Bağlanıyor" ekranı.
        pub connecting: gtk::Box,
        pub connecting_title: gtk::Label,
        pub connecting_command: gtk::Label,
        /// Başlatılamadı (ör. host anahtarı değişti) ekranı.
        pub failed: gtk::Box,
        pub failed_message: gtk::Label,
        /// Süreç başladıktan sonra terminale bir şey yazıldı mı.
        pub got_output: Cell<bool>,
        /// Bölünmüş ekrandaki başlık şeridi (tek bölmede gizli).
        pub header: gtk::Box,
        pub header_label: gtk::Label,
        /// Başlık şeridinde adın baş harfi (renk addan türetilir).
        pub header_avatar: gtk::Box,
        /// Başlık şeridinde adres (`user@host`; başlık zaten adresse gizli).
        pub header_address: gtk::Label,
        /// Yayın açıkken görünen "YAYIN" rozeti.
        pub header_badge: gtk::Label,
        /// Avatar harfi ve renk sınıfı (işletim sistemine göre; pencere verir).
        pub avatar: RefCell<Option<(&'static str, &'static str, Option<String>)>>,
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
        /// Sürekli kayıt açıksa yazılan dosya (ADR 0021 eki).
        pub recording: RefCell<Vec<super::Recording>>,
        /// "Terminalde bul" çubuğu (Ctrl+Shift+F), sağ üstte.
        pub find: gtk::Revealer,
        pub find_entry: gtk::SearchEntry,
        pub find_status: gtk::Label,
        /// Kullanıcının sekmeye verdiği ad (`domain::validate::tab_label`).
        pub custom_title: RefCell<Option<String>>,
        /// Çok satırlı yapıştırmada sorulsun mu (tercih).
        pub confirm_paste: Cell<bool>,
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
                    // Ekrana yeni çıktı geldi; zil çaldı (arka plan sekmesi işareti).
                    Signal::builder("activity").build(),
                    Signal::builder("bell").build(),
                ]
            })
        }

        fn dispose(&self) {
            self.obj().stop_recording();
            self.obj().stop_session_log();
            for cleanup in self.cleanups.take() {
                cleanup();
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            let term = &self.terminal;
            term.set_hexpand(true);
            // Bölünmüşken köşeler yuvarlak (style.css: .split-pane).
            obj.set_overflow(gtk::Overflow::Hidden);
            term.set_vexpand(true);
            term.set_scroll_on_keystroke(true);
            term.set_property("pointer-autohide", true);
            palette::apply(term);

            let overlay = gtk::Overlay::new();
            overlay.set_child(Some(term));
            overlay.add_overlay(&obj.build_connecting());
            overlay.add_overlay(&obj.build_failed());
            overlay.add_overlay(&obj.build_bar());
            overlay.add_overlay(&obj.build_find());
            term.set_font_scale(super::font_scale());
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.append(&obj.build_header());
            content.append(&overlay);
            obj.set_child(Some(&content));

            // İlk çıktı gelince "Bağlanıyor" ekranı kalkar.
            term.connect_contents_changed(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    let imp = obj.imp();
                    if !imp.got_output.replace(true) {
                        imp.connecting.set_visible(false);
                    }
                    obj.record_completed_lines(false);
                    obj.emit_by_name::<()>("activity", &[]);
                }
            ));

            term.connect_bell(glib::clone!(
                #[weak]
                obj,
                move |_| obj.emit_by_name::<()>("bell", &[])
            ));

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
                obj,
                move |gesture, _, _, _| {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    obj.imp().terminal.grab_focus();
                    obj.paste();
                }
            ));
            term.add_controller(right_click);
            // Web adresleri: üzerine gelince el imleci, Ctrl+tıkla tarayıcıda
            // açılır (yalnızca http/https; `domain::terminal_links`).
            match vte4::Regex::for_match(
                domain::terminal_links::URL_PATTERN,
                domain::terminal_search::PCRE2_MULTILINE | domain::terminal_search::PCRE2_CASELESS,
            ) {
                Ok(regex) => {
                    let tag = term.match_add_regex(&regex, 0);
                    term.match_set_cursor_name(tag, "pointer");
                }
                Err(e) => tracing::warn!("adres ifadesi kurulamadı: {e}"),
            }
            let link_click = gtk::GestureClick::builder()
                .button(gtk::gdk::BUTTON_PRIMARY)
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build();
            link_click.connect_pressed(glib::clone!(
                #[weak]
                obj,
                move |gesture, _, x, y| {
                    let ctrl = gesture
                        .current_event_state()
                        .contains(gdk::ModifierType::CONTROL_MASK);
                    if !ctrl {
                        return;
                    }
                    let (found, _) = obj.imp().terminal.check_match_at(x, y);
                    let Some(url) = found
                        .as_deref()
                        .and_then(domain::terminal_links::safe_url)
                        .map(str::to_owned)
                    else {
                        return;
                    };
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    obj.open_url(&url);
                }
            ));
            term.add_controller(link_click);
            term.set_has_tooltip(true);
            term.connect_query_tooltip(|term, x, y, _, tooltip| {
                let (found, _) = term.check_match_at(f64::from(x), f64::from(y));
                if found
                    .as_deref()
                    .and_then(domain::terminal_links::safe_url)
                    .is_some()
                {
                    tooltip.set_text(Some("Ctrl+tıkla: tarayıcıda aç"));
                    true
                } else {
                    false
                }
            });
            // Shift+Insert de aynı yoldan (VTE kendisi sormadan yapıştırırdı).
            let insert = gtk::EventControllerKey::new();
            insert.set_propagation_phase(gtk::PropagationPhase::Capture);
            insert.connect_key_pressed(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, state| {
                    let mods = state & gtk::accelerator_get_default_mod_mask();
                    if matches!(key, gdk::Key::Insert | gdk::Key::KP_Insert)
                        && mods == gdk::ModifierType::SHIFT_MASK
                    {
                        obj.paste();
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
            ));
            term.add_controller(insert);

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
                    obj.record_completed_lines(true);
                    obj.log_event(&format!(
                        "Bağlantı bitti ({})",
                        ExitStatus::from_wait_status(status)
                    ));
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
    /// Bölünmüş ekranda bölmenin başlık şeridi (tuvaldeki gibi): tutamak,
    /// harf avatarı, oturum adı, adres, YAYIN rozeti, ayrı sekmeye al, kapat.
    /// Şeridin kendisi sürüklenebilir (içerik: bu sayfa).
    fn build_header(&self) -> gtk::Box {
        let imp = self.imp();
        let header = &imp.header;
        header.set_visible(false);
        header.set_spacing(8);
        header.add_css_class("pane-header");
        header.set_cursor_from_name(Some("grab"));
        header.set_tooltip_text(Some(
            "Sürükle: sekme çubuğuna bırakınca ayrı sekme olur, başka bölmenin kenarına bırakınca oraya taşınır",
        ));
        let grip = gtk::Label::builder()
            .label("⠿")
            .css_classes(["pane-muted"])
            .build();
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
        address.add_css_class("pane-muted");
        let badge = &imp.header_badge;
        badge.set_label("YAYIN");
        badge.set_visible(false);
        badge.set_valign(gtk::Align::Center);
        badge.set_tooltip_text(Some("Yazdıkların bu sekmedeki tüm bölmelere gidiyor"));
        badge.add_css_class("broadcast-badge");
        let detach = gtk::Button::builder()
            .label("⇱")
            .tooltip_text("Ayrı sekmeye al")
            .valign(gtk::Align::Center)
            .css_classes(["pane-button"])
            .build();
        detach.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.emit_by_name::<()>("detach-requested", &[])
        ));
        let close = gtk::Button::builder()
            .label("✕")
            .tooltip_text("Bölmeyi kapat")
            .valign(gtk::Align::Center)
            .css_classes(["pane-button"])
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
        // Sürüklerken imleçte beyaz çip: avatar ve ad (tuvalde C).
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, drag| {
                let imp = page.imp();
                let avatar = gtk::Box::builder()
                    .valign(gtk::Align::Center)
                    .css_classes(imp.header_avatar.css_classes())
                    .build();
                page.fill_header_avatar(&avatar);
                let chip = gtk::Box::builder()
                    .spacing(8)
                    .css_classes(["drag-chip"])
                    .build();
                chip.append(&avatar);
                chip.append(&gtk::Label::new(Some(&page.display_title())));
                gtk::DragIcon::for_drag(drag).set_child(Some(&chip));
            }
        ));
        header.add_controller(drag);
        header.clone()
    }

    /// Başlık şeridi yalnızca ekran bölünmüşken görünür (`SessionGroup`).
    pub fn set_header_visible(&self, visible: bool) {
        let imp = self.imp();
        let title = self.display_title();
        imp.header_label.set_label(&title);
        self.update_avatar();
        let address = self
            .spec()
            .and_then(SessionSpec::subtitle)
            .unwrap_or_default();
        imp.header_address.set_label(&address);
        imp.header.set_visible(visible);
    }

    /// Başlık şeridindeki harf avatarı: işletim sistemi biliniyorsa onun
    /// harfi ve rengi (sekmedeki gibi), değilse adın baş harfi.
    pub fn set_avatar(&self, letter: &'static str, class: &'static str, icon: Option<String>) {
        let next = Some((letter, class, icon));
        if *self.imp().avatar.borrow() == next {
            return;
        }
        self.imp().avatar.replace(next);
        self.update_avatar();
    }

    fn update_avatar(&self) {
        let imp = self.imp();
        let avatar = &imp.header_avatar;
        let class = match &*imp.avatar.borrow() {
            Some((_, class, _)) => *class,
            None => tag_color_class(&self.title()),
        };
        avatar.set_css_classes(&["pane-avatar", class]);
        self.fill_header_avatar(avatar);
    }

    /// Başlık şeridi avatarının içi: sistemin simgesi, yoksa harf.
    fn fill_header_avatar(&self, avatar: &gtk::Box) {
        match &*self.imp().avatar.borrow() {
            Some((letter, _, icon)) => {
                super::host_card::fill_avatar(avatar, letter, icon.as_deref(), 11);
            }
            None => {
                let initial: String = self
                    .title()
                    .chars()
                    .next()
                    .into_iter()
                    .flat_map(char::to_uppercase)
                    .collect();
                super::host_card::fill_avatar(avatar, &initial, None, 11);
            }
        }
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
    /// Tuvaldeki A: ortada dönen simge, ad, komut ve "Vazgeç".
    fn build_connecting(&self) -> gtk::Box {
        let imp = self.imp();
        let spinner = adw::Spinner::builder()
            .width_request(40)
            .height_request(40)
            .halign(gtk::Align::Center)
            .build();
        imp.connecting_title.add_css_class("state-title");
        imp.connecting_command.add_css_class("state-command");
        imp.connecting_command.set_wrap(true);
        imp.connecting_command
            .set_wrap_mode(pango::WrapMode::WordChar);
        imp.connecting_command
            .set_justify(gtk::Justification::Center);
        let cancel = gtk::Button::builder()
            .label("Vazgeç")
            .halign(gtk::Align::Center)
            .css_classes(["state-button"])
            .build();
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.emit_by_name::<()>("close-requested", &[])
        ));
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        column.append(&spinner);
        column.append(&imp.connecting_title);
        column.append(&imp.connecting_command);
        column.append(&cancel);
        let screen = &imp.connecting;
        screen.add_css_class("state-screen");
        screen.set_visible(false);
        screen.append(&column);
        column.set_hexpand(true);
        screen.clone()
    }

    /// Tuvaldeki D: kırmızı ünlem, "Başlatılamadı", ssh'nin sebebi,
    /// "Çıktıyı kopyala" ve "Sekmeyi kapat".
    fn build_failed(&self) -> gtk::Box {
        let imp = self.imp();
        let icon = gtk::Label::builder()
            .label("!")
            .halign(gtk::Align::Center)
            .css_classes(["state-error-icon"])
            .build();
        let title = gtk::Label::builder()
            .label("Başlatılamadı")
            .css_classes(["state-title"])
            .build();
        let message = &imp.failed_message;
        message.set_wrap(true);
        message.set_justify(gtk::Justification::Center);
        message.set_max_width_chars(70);
        message.set_selectable(true);
        message.add_css_class("state-message");
        let copy = gtk::Button::builder()
            .label("Çıktıyı kopyala")
            .tooltip_text("Terminalde görünen metni panoya kopyalar")
            .css_classes(["state-button"])
            .build();
        copy.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.copy_screen()
        ));
        let close = gtk::Button::builder()
            .label("Sekmeyi kapat")
            .css_classes(["state-button"])
            .build();
        close.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.emit_by_name::<()>("close-requested", &[])
        ));
        let buttons = gtk::Box::builder()
            .spacing(8)
            .halign(gtk::Align::Center)
            .margin_top(6)
            .build();
        buttons.append(&copy);
        buttons.append(&close);
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        column.append(&icon);
        column.append(&title);
        column.append(message);
        column.append(&buttons);
        let screen = &imp.failed;
        screen.add_css_class("state-screen");
        screen.set_visible(false);
        screen.append(&column);
        screen.clone()
    }

    /// Tuvaldeki B: bağlantı bitince altta kart; "Çıktıyı kopyala" ve
    /// "Yeniden bağlan Ctrl+Shift+R".
    /// Sağ üstte "Terminalde bul" çubuğu: yazdıkça en yakın eşleşme
    /// (aşağıdan yukarı), Enter / ↑ daha eski, Shift+Enter / ↓ daha yeni,
    /// Esc kapatır.
    fn build_find(&self) -> gtk::Revealer {
        let imp = self.imp();
        let entry = &imp.find_entry;
        entry.set_placeholder_text(Some("Terminalde bul"));
        entry.set_width_chars(22);
        let status = &imp.find_status;
        status.add_css_class("find-status");
        let button = |label: &str, tip: &str| {
            gtk::Button::builder()
                .label(label)
                .tooltip_text(tip)
                .valign(gtk::Align::Center)
                .css_classes(["flat", "find-button"])
                .build()
        };
        let older = button("↑", "Önceki (Enter)");
        let newer = button("↓", "Sonraki (Shift+Enter)");
        let close = button("✕", "Kapat (Esc)");
        let row = gtk::Box::builder()
            .spacing(4)
            .css_classes(["term-find"])
            .build();
        row.append(entry);
        row.append(status);
        row.append(&older);
        row.append(&newer);
        row.append(&close);
        let find = &imp.find;
        find.set_child(Some(&row));
        find.set_transition_type(gtk::RevealerTransitionType::SlideDown);
        find.set_halign(gtk::Align::End);
        find.set_valign(gtk::Align::Start);
        find.set_reveal_child(false);
        find.set_visible(false);
        imp.terminal.search_set_wrap_around(true);
        entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.find_update()
        ));
        entry.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.find_step(true)
        ));
        entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.hide_find()
        ));
        // Shift+Enter: daha yeni eşleşme.
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
                if enter && state.contains(gdk::ModifierType::SHIFT_MASK) {
                    page.find_step(false);
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        entry.add_controller(keys);
        older.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.find_step(true)
        ));
        newer.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.find_step(false)
        ));
        close.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.hide_find()
        ));
        find.clone()
    }

    /// "Terminalde bul" çubuğunu açar; seçili metin varsa onu arar.
    pub fn show_find(&self) {
        let imp = self.imp();
        if let Some(text) = imp
            .terminal
            .text_selected(vte4::Format::Text)
            .filter(|t| !t.is_empty() && !t.contains('\n') && t.len() <= 200)
        {
            imp.find_entry.set_text(&text);
        }
        imp.find.set_visible(true);
        imp.find.set_reveal_child(true);
        imp.find_entry.grab_focus();
        imp.find_entry.select_region(0, -1);
        self.find_update();
    }

    /// Ekran görüntüsü için: çubuğu `text` ile açar.
    pub fn show_find_text(&self, text: &str) {
        self.show_find();
        self.imp().find_entry.set_text(text);
        self.find_update();
    }

    fn hide_find(&self) {
        let imp = self.imp();
        imp.find.set_reveal_child(false);
        imp.find.set_visible(false);
        imp.terminal.search_set_regex(None, 0);
        imp.terminal.unselect_all();
        imp.terminal.grab_focus();
    }

    /// Arama metni değişti: ifade kurulur, en yeni eşleşmeye gidilir.
    fn find_update(&self) {
        let imp = self.imp();
        let term = &imp.terminal;
        let Some((pattern, flags)) =
            domain::terminal_search::literal_pattern(&imp.find_entry.text())
        else {
            term.search_set_regex(None, 0);
            term.unselect_all();
            imp.find_status.set_label("");
            return;
        };
        match vte4::Regex::for_search(&pattern, flags) {
            Ok(regex) => {
                term.search_set_regex(Some(&regex), 0);
                term.unselect_all();
                self.find_step(true);
            }
            Err(e) => {
                tracing::debug!("arama ifadesi kurulamadı: {e}");
                imp.find_status.set_label("Geçersiz");
            }
        }
    }

    /// `older`: yukarı (daha eski çıktı), değilse aşağı.
    fn find_step(&self, older: bool) {
        let imp = self.imp();
        if imp.terminal.search_get_regex().is_none() {
            return;
        }
        let found = if older {
            imp.terminal.search_find_previous()
        } else {
            imp.terminal.search_find_next()
        };
        imp.find_status
            .set_label(if found { "" } else { "Bulunamadı" });
    }

    /// Yazı boyutu çarpanı (Ctrl+artı/eksi/0); pencere tüm bölmelere uygular.
    pub fn set_font_scale(&self, scale: f64) {
        self.imp().terminal.set_font_scale(scale);
    }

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
            .css_classes(["state-button"])
            .build();
        copy.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.copy_screen()
        ));
        let reconnect_label = gtk::Box::builder().spacing(6).build();
        reconnect_label.append(&gtk::Label::new(Some("Yeniden bağlan")));
        reconnect_label.append(
            &gtk::Label::builder()
                .label("Ctrl+Shift+R")
                .css_classes(["button-accel"])
                .build(),
        );
        let reconnect = gtk::Button::builder()
            .child(&reconnect_label)
            .valign(gtk::Align::Center)
            .css_classes(["state-button", "primary"])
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
            .spacing(10)
            .css_classes(["session-bar"])
            .build();
        row.append(label);
        row.append(&copy);
        row.append(&reconnect);
        imp.bar.set_child(Some(&row));
        imp.bar.set_valign(gtk::Align::End);
        imp.bar
            .set_transition_type(gtk::RevealerTransitionType::SlideUp);
        imp.bar.clone()
    }

    /// Kaydırma geçmişi ve ekranı düz metin olarak `file`a yazar (ADR 0021):
    /// yalnızca kullanıcı isteyince, seçtiği yere, `0600` izinle.
    pub fn save_output(&self, file: &gio::File) -> Result<(), String> {
        let stream = file
            .replace(
                None,
                false,
                gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
                gio::Cancellable::NONE,
            )
            .map_err(|e| e.to_string())?;
        self.imp()
            .terminal
            .write_contents_sync(&stream, vte4::WriteFlags::Default, gio::Cancellable::NONE)
            .map_err(|e| e.to_string())?;
        stream
            .close(gio::Cancellable::NONE)
            .map_err(|e| e.to_string())
    }

    /// Sürekli kaydı başlatır: dosya baştan yazılır (`0600`), o andan sonra
    /// tamamlanan satırlar zaman damgasıyla eklenir.
    pub fn start_recording(&self, file: &gio::File) -> Result<(), String> {
        let stream = file
            .replace(
                None,
                false,
                gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
                gio::Cancellable::NONE,
            )
            .map_err(|e| e.to_string())?;
        let now = glib::DateTime::now_local()
            .and_then(|d| d.format("%Y-%m-%d %H:%M:%S"))
            .map(|d| d.to_string())
            .unwrap_or_default();
        let header = format!("# sshAlperen oturum kaydı: {} ({now})\n", self.title());
        stream
            .write_all(header.as_bytes(), gio::Cancellable::NONE)
            .map_err(|e| e.to_string())?;
        let path = file
            .path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| file.uri().to_string());
        self.stop_recording();
        self.add_recording(
            Box::new(stream.upcast::<gio::OutputStream>().into_write()),
            path,
            false,
        );
        Ok(())
    }

    /// Otomatik oturum kaydı (ADR 0024): başlık yazılmış dosyaya bundan
    /// sonraki satırlar eklenir. Oturum başlamadan çağrılır: ilk satırdan.
    pub fn start_session_log(&self, mut file: std::fs::File, path: String, header: &str) {
        use std::io::Write;
        if let Err(e) = file.write_all(header.as_bytes()) {
            tracing::warn!("oturum kaydı başlatılamadı: {e}");
            return;
        }
        self.add_recording(Box::new(file), path, true);
    }

    fn add_recording(&self, out: Box<dyn std::io::Write>, path: String, auto: bool) {
        let (_, row) = self.imp().terminal.cursor_position();
        self.imp().recording.borrow_mut().push(Recording {
            out,
            next_row: row,
            path,
            auto,
            written: 0,
        });
    }

    /// Kullanıcının kaydını durdurur (imleçteki satır dahil yazılır);
    /// kaydın yolunu döner. Otomatik kayıt sürer.
    pub fn stop_recording(&self) -> Option<String> {
        self.take_recordings(false).pop()
    }

    /// Otomatik kaydı kapatır (sekme kapanırken).
    fn stop_session_log(&self) {
        self.log_event("Oturum kapatıldı");
        self.take_recordings(true);
    }

    fn take_recordings(&self, auto: bool) -> Vec<String> {
        self.record_completed_lines(true);
        let mut all = self.imp().recording.borrow_mut();
        let (taken, kept): (Vec<_>, Vec<_>) = all.drain(..).partition(|r| r.auto == auto);
        *all = kept;
        taken.into_iter().map(|r| r.path).collect()
    }

    /// Kullanıcının başlattığı kayıt sürüyor mu (sekmedeki ⏺).
    pub fn is_recording(&self) -> bool {
        self.imp().recording.borrow().iter().any(|r| !r.auto)
    }

    /// Otomatik kayda olay satırı (bağlantı bitti, yeniden bağlanıldı).
    fn log_event(&self, text: &str) {
        let line = domain::session_log::event(&clock(), text);
        self.imp()
            .recording
            .borrow_mut()
            .retain_mut(|r| !r.auto || r.write(&line));
    }

    /// İmlecin üstündeki (tamamlanmış) yeni satırları kayda ekler;
    /// `with_cursor_line` ise imleçteki satırı da (kayıt biterken).
    fn record_completed_lines(&self, with_cursor_line: bool) {
        let imp = self.imp();
        let mut all = imp.recording.borrow_mut();
        if all.is_empty() {
            return;
        }
        let term = &imp.terminal;
        let (_, row) = term.cursor_position();
        let last = if with_cursor_line { row } else { row - 1 };
        let stamp = clock();
        all.retain_mut(|rec| {
            // Ekran sıfırlandıysa (`reset`) satır numaraları geri gidebilir.
            if row < rec.next_row {
                rec.next_row = row;
            }
            if last < rec.next_row {
                return true;
            }
            let (text, _) = term.text_range_format(
                vte4::Format::Text,
                rec.next_row,
                0,
                last,
                term.column_count(),
            );
            // Yalnızca istenen satırlar (VTE aralığı geniş tutabilir).
            let count = usize::try_from(last - rec.next_row + 1).unwrap_or(0);
            rec.next_row = last + 1;
            let out: String = text
                .as_deref()
                .unwrap_or_default()
                .lines()
                .take(count)
                .map(|line| domain::session_log::line(&stamp, line))
                .collect();
            rec.write(&out)
        });
    }

    /// Terminalde görünen metni (ör. bağlantı hatası) panoya kopyalar.
    fn copy_screen(&self) {
        let term = &self.imp().terminal;
        let text = term.text_format(vte4::Format::Text).unwrap_or_default();
        let text = text.trim_end();
        if !text.is_empty() {
            term.clipboard().set_text(text);
            self.imp().bar_label.set_label("Çıktı panoya kopyalandı.");
            self.imp()
                .failed_message
                .set_tooltip_text(Some("Çıktı panoya kopyalandı."));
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
        self.imp()
            .confirm_paste
            .set(settings.confirm_multiline_paste);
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

    /// Sekmede ve bölme başlığında gösterilen ad: kullanıcının verdiği ad
    /// ya da sunucunun adı.
    pub fn display_title(&self) -> String {
        self.imp()
            .custom_title
            .borrow()
            .clone()
            .unwrap_or_else(|| self.title())
    }

    pub fn custom_title(&self) -> Option<String> {
        self.imp().custom_title.borrow().clone()
    }

    /// Sekmeye ad verir (`None`: sunucunun adına döner); pencere sekmeyi
    /// `state-changed` ile günceller.
    pub fn set_custom_title(&self, title: Option<String>) {
        self.imp().custom_title.replace(title);
        self.imp().header_label.set_label(&self.display_title());
        self.emit_by_name::<()>("state-changed", &[]);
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
        self.show_connecting();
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

    /// Ekran görüntüsü için durum ekranı (`devtools`, `terminal-demo=`):
    /// `connecting`, `exited` ya da `hostkey` (tuvaldeki A, B, D).
    pub fn show_sample_state(&self, kind: &str) {
        if !crate::devtools::screenshot_requested() {
            return;
        }
        let imp = self.imp();
        match kind {
            "connecting" => {
                imp.connecting_title.set_label("web-01 · prod");
                imp.connecting_command.set_label("ssh deploy@10.0.1.11");
                imp.connecting.set_visible(true);
            }
            "exited" => {
                imp.terminal.feed(
                    b"\x1b[2J\x1b[H\x1b[32mdeploy@web-01\x1b[0m:\x1b[34m~\x1b[0m$ sudo reboot\r\n\
                      Connection to 10.0.1.11 closed by remote host.\r\n\
                      \x1b[90mBa\xc4\x9flant\xc4\xb1 kapal\xc4\xb1. Yeniden ba\xc4\x9flanmak i\xc3\xa7in Enter\x1b[0m",
                );
                imp.bar_label.set_label(
                    "Bağlantı sona erdi (çıkış 255). Enter ile de yeniden bağlanabilirsin.",
                );
                imp.bar.set_reveal_child(true);
            }
            "hostkey" => {
                imp.failed_message.set_label(
                    "ssh: Host key for 10.0.1.11 has changed. Sunucunun kimliği değişmiş; bu \
                     bir saldırı ya da yeniden kurulum olabilir. Uygulama host anahtarı \
                     denetimini gevşetmez.",
                );
                imp.failed.set_visible(true);
            }
            _ => {}
        }
    }

    /// ssh oturumunda ilk çıktıya kadar "Bağlanıyor" ekranı (yerel kabukta yok).
    fn show_connecting(&self) {
        let imp = self.imp();
        imp.got_output.set(false);
        let ssh = !matches!(self.spec(), Some(SessionSpec::LocalShell) | None);
        if ssh {
            imp.connecting_title.set_label(&self.title());
            imp.connecting_command
                .set_label(&self.spec().map(SessionSpec::preview).unwrap_or_default());
        }
        imp.connecting.set_visible(ssh);
        imp.failed.set_visible(false);
    }

    /// Bitmiş bir oturumu aynı tanımla yeniden başlatır. Önceki çıktı kaydırma
    /// geçmişinde kalır.
    pub fn restart(&self) {
        if !self.state().is_finished() {
            return;
        }
        self.imp().terminal.feed(b"\r\n");
        self.log_event("Yeniden bağlanılıyor");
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

    /// Panodakini yapıştırır. Birden çok satırlıysa (her satır komut
    /// olarak çalışabilir) önce özetini gösterip sorar (`domain::paste`).
    pub fn paste(&self) {
        let clipboard = self.imp().terminal.clipboard();
        clipboard.read_text_async(
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |result| {
                    let text = match result {
                        Ok(Some(text)) if !text.is_empty() => text.to_string(),
                        Ok(_) => return,
                        Err(e) => {
                            tracing::debug!("pano okunamadı: {e}");
                            return;
                        }
                    };
                    if page.imp().confirm_paste.get() && domain::paste::needs_confirm(&text) {
                        page.ask_paste(text);
                    } else {
                        page.imp().terminal.paste_text(&text);
                    }
                }
            ),
        );
    }

    /// Web adresini sistemin tarayıcısında açar (adres `safe_url`den geçmiş).
    fn open_url(&self, url: &str) {
        let root = self.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(url).launch(root.as_ref(), gio::Cancellable::NONE, |result| {
            if let Err(e) = result {
                tracing::warn!("adres açılamadı: {e}");
            }
        });
    }

    /// Onay penceresi (ekran görüntüsünde `dialog-demo=paste` de açar).
    pub fn ask_paste(&self, text: String) {
        use super::confirm_dialog::{ConfirmDialog, Look, Tone};
        let preview = domain::paste::preview(&text);
        let target = self.title();
        let dialog = ConfirmDialog::new(
            "⚠",
            Tone::Warn,
            &format!("{} satır yapıştırılsın mı?", preview.lines),
            &format!(
                "“{target}” oturumuna yapıştırılacak. Her satır komut olarak hemen \
                 çalışabilir; metni kontrol et."
            ),
        );
        dialog.add_extra(
            &gtk::Label::builder()
                .label(&preview.text)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(pango::WrapMode::Char)
                .css_classes(["dialog-box", "dialog-mono"])
                .build(),
        );
        dialog.set_note("Bu soru Tercihler › Terminal'den kapatılabilir.");
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response("paste", "Yapıştır", Look::Primary);
        dialog.set_default_response("paste");
        dialog.set_close_response("cancel");
        dialog.connect_response(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, response| {
                if response == "paste" {
                    page.imp().terminal.paste_text(&text);
                }
                page.imp().terminal.grab_focus();
            }
        ));
        dialog.present(Some(self));
    }

    /// Ekrana yeni çıktı geldi (her değişiklikte; dinleyen ucuz tutmalı).
    pub fn connect_activity<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "activity",
            false,
            glib::closure_local!(move |page: &Self| f(page)),
        )
    }

    /// Terminal zili (`\a`, ör. `uzun_komut; tput bel`).
    pub fn connect_bell<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "bell",
            false,
            glib::closure_local!(move |page: &Self| f(page)),
        )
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
        let imp = self.imp();
        let (bar, label) = (&imp.bar, &imp.bar_label);
        if state.is_finished() {
            imp.connecting.set_visible(false);
        }
        imp.failed.set_visible(false);
        match &state {
            SessionState::Exited(status) if !status.success() => {
                let output = imp
                    .terminal
                    .text_format(vte4::Format::Text)
                    .unwrap_or_default();
                // Host anahtarı değiştiyse yeniden bağlanmak işe yaramaz:
                // tuvaldeki D ekranı (denetim gevşetilmez).
                if let Some(reason) = domain::session::host_key_changed(&output) {
                    imp.failed_message.set_label(&format!(
                        "ssh: {reason}. Sunucunun kimliği değişmiş; bu bir saldırı ya da \
                         yeniden kurulum olabilir. Uygulama host anahtarı denetimini gevşetmez."
                    ));
                    imp.failed.set_visible(true);
                    bar.set_reveal_child(false);
                } else {
                    label.set_label(&format!(
                        "Bağlantı sona erdi ({status}). Enter ile de yeniden bağlanabilirsin."
                    ));
                    bar.set_reveal_child(true);
                }
                imp.terminal.feed(
                    "\r\n\x1b[90mBağlantı kapalı. Yeniden bağlanmak için Enter\x1b[0m".as_bytes(),
                );
            }
            SessionState::Failed(msg) => {
                imp.failed_message.set_label(msg);
                imp.failed.set_visible(true);
                bar.set_reveal_child(false);
            }
            _ => bar.set_reveal_child(false),
        }
        self.imp().state.replace(state);
        self.emit_by_name::<()>("state-changed", &[]);
    }
}
