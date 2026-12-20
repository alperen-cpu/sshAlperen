//! SFTP sekmesi (ADR 0011). Düzen `resources/ui/sftp-page.ui`.
//!
//! İki dosya paneli (`FilePane`) yan yanadır; solda yerel bilgisayar açılır,
//! sağda host seçilir (ikisi de değiştirilebilir: yerel↔yerel, host↔host da
//! olur). Bir panelden diğerine sürüklenen ya da dosya yöneticisinden
//! bırakılan öğeler aktarılır; hedefte aynı adla öğe varsa önce sorulur.
//! Aktarımlar altta ilerlemeleriyle listelenir ve iptal edilebilir.

use std::cell::{Cell, OnceCell};
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::HostItem;
use domain::sftp;
use gtk::glib::subclass::Signal;
use gtk::{gdk, gio, glib};

use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use super::file_pane::{Connector, FilePane};
use crate::model::files::{Direction, Entry, Location, Transfer, TransferState};

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/sftp-page.ui")]
    pub struct SftpPage {
        #[template_child]
        pub panes: TemplateChild<gtk::Paned>,
        /// Paneller kullanıcı ayırıcıyı sürükleyene dek eşit bölünür.
        pub user_split: Cell<bool>,
        #[template_child]
        pub left: TemplateChild<FilePane>,
        #[template_child]
        pub right: TemplateChild<FilePane>,
        #[template_child]
        pub transfers_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub transfers_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub transfers_hint: TemplateChild<gtk::Label>,
        #[template_child]
        pub transfers_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub clear_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub transfers_list: TemplateChild<gtk::ListBox>,

        pub transfers: OnceCell<gio::ListStore>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SftpPage {
        const NAME: &'static str = "SshAlperenSftpPage";
        type Type = super::SftpPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            FilePane::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SftpPage {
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

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_transfers();
            obj.setup_panes();
            // Ayırıcıdan başlayan sürükleme kullanıcının bölmesidir.
            let drag = gtk::GestureDrag::new();
            drag.set_propagation_phase(gtk::PropagationPhase::Capture);
            drag.connect_drag_begin(glib::clone!(
                #[weak(rename_to = imp)]
                self,
                move |_, x, _| {
                    let left_end = imp
                        .left
                        .compute_bounds(&*imp.panes)
                        .map(|b| f64::from(b.x() + b.width()))
                        .unwrap_or(f64::MAX);
                    let right_start = imp
                        .right
                        .compute_bounds(&*imp.panes)
                        .map(|b| f64::from(b.x()))
                        .unwrap_or(f64::MIN);
                    if x >= left_end - 2.0 && x <= right_start + 2.0 {
                        imp.user_split.set(true);
                    }
                }
            ));
            self.panes.add_controller(drag);
        }
    }

    impl WidgetImpl for SftpPage {
        /// Tuvaldeki gibi iki eşit panel (doğal genişliğe göre değil);
        /// kullanıcı ayırıcıyı sürükleyince onun bölmesi kalır.
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            let half = self.panes.max_position() / 2;
            if !self.user_split.get() && half > 0 && self.panes.position() != half {
                self.panes.set_position(half);
            }
        }
    }
    impl BinImpl for SftpPage {}
}

glib::wrapper! {
    pub struct SftpPage(ObjectSubclass<imp::SftpPage>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for SftpPage {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl SftpPage {
    pub fn new(connector: Connector) -> Self {
        let page = Self::default();
        for pane in page.panes() {
            pane.set_connector(connector.clone());
        }
        page.imp().left.open_local();
        page.imp().right.show_chooser();
        page
    }

    /// Hostu sağ panelde açar (kart menüsünden "SFTP'de aç").
    pub fn open_host(&self, host: HostItem) {
        self.imp().right.open_host(host);
    }

    pub fn set_hosts(&self, hosts: Vec<HostItem>) {
        for pane in self.panes() {
            pane.set_hosts(hosts.clone());
        }
    }

    pub fn follow_reach(&self, reach: &crate::model::ReachService) {
        for pane in self.panes() {
            pane.follow_reach(reach);
        }
    }

    /// Sürmekte olan aktarım sayısı (pencere kapanırken sorulur).
    pub fn running_transfers(&self) -> usize {
        self.transfer_list()
            .iter()
            .filter(|t| t.state() == TransferState::Running)
            .count()
    }

    pub fn connect_toast<F: Fn(&Self, &str) + 'static>(&self, f: F) {
        self.connect_local("toast", false, move |args| {
            let page = args[0].get::<Self>().ok()?;
            let msg = args[1].get::<String>().ok()?;
            f(&page, &msg);
            None
        });
    }

    fn toast(&self, msg: &str) {
        self.emit_by_name::<()>("toast", &[&msg.to_string()]);
    }

    /// Sağ panelin yer seçme listesinin kaydırıcısı (performans testi).
    pub(crate) fn chooser_scroller(&self) -> gtk::ScrolledWindow {
        self.imp().right.chooser_scroller()
    }

    fn panes(&self) -> [FilePane; 2] {
        [self.imp().left.get(), self.imp().right.get()]
    }

    fn other(&self, pane: &FilePane) -> FilePane {
        let [left, right] = self.panes();
        if *pane == left { right } else { left }
    }

    /// Ekran görüntüsü için (`devtools`): `menu` sol panelde iki dosya seçili
    /// sağ tık menüsü, `drop` sağ panele sürükleme anı, `transfers` örnek
    /// aktarımlar, `error` solda bağlanıyor sağda açılamadı, `conflict`
    /// çakışma sorusu.
    pub(crate) fn show_sample(&self, kind: &str) {
        let imp = self.imp();
        let (left, right) = (imp.left.get(), imp.right.get());
        if kind == "transfers" {
            // Listeye başa eklenir: tuvaldeki sıranın tersiyle.
            for (title, detail, direction, state, fraction, status) in [
                (
                    "logs/",
                    "web-01:/var/log → ~/İndirilenler",
                    Direction::Download,
                    TransferState::Failed,
                    0.35,
                    "Aktarım başarısız: izin yok",
                ),
                (
                    "nginx.conf",
                    "~/İndirilenler → web-01:/srv/app",
                    Direction::Upload,
                    TransferState::Done,
                    1.0,
                    "Bitti",
                ),
                (
                    "yedek.sql.gz",
                    "~/İndirilenler → web-01:/srv/app/shared",
                    Direction::Upload,
                    TransferState::Running,
                    0.62,
                    "%62 · 740 MB / 1,2 GB",
                ),
            ] {
                self.add_transfer(&Transfer::sample(
                    title, detail, direction, state, fraction, status,
                ));
            }
            return;
        }
        // `filter:metin`: sol panelde süzgeç (görüntü için).
        if let Some(text) = kind.strip_prefix("filter:") {
            left.show_sample_filter(text);
            return;
        }
        if kind == "connecting" || kind == "error" {
            left.show_sample_state("connecting");
            right.show_sample_state("error");
            return;
        }
        if kind == "conflict" {
            glib::spawn_future_local(glib::clone!(
                #[weak(rename_to = page)]
                self,
                async move {
                    let names: Vec<Vec<u8>> = ["nginx.conf", "deploy.sh", "README"]
                        .iter()
                        .map(|n| n.as_bytes().to_vec())
                        .collect();
                    page.ask_conflict(&names).await;
                }
            ));
            return;
        }
        if kind == "permissions" {
            left.show_sample(&[5], false);
            left.activate_action("pane.permissions", None).ok();
            return;
        }
        left.show_sample(&[3, 4], kind == "menu");
        if kind == "drop" {
            right.open_local();
            self.set_active(&right);
            glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                right.show_sample_drop(&left);
            });
        }
    }

    /// Etkin panel tuvaldeki gibi 2px yeşil çerçeveyle belirir.
    fn set_active(&self, active: &FilePane) {
        for pane in self.panes() {
            if pane == *active {
                pane.add_css_class("active");
            } else {
                pane.remove_css_class("active");
            }
        }
    }

    fn setup_panes(&self) {
        self.set_active(&self.imp().right);
        for pane in self.panes() {
            let focus = gtk::EventControllerFocus::new();
            focus.connect_enter(glib::clone!(
                #[weak(rename_to = page)]
                self,
                #[weak]
                pane,
                move |_| page.set_active(&pane)
            ));
            pane.add_controller(focus);
            let click = gtk::GestureClick::new();
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            click.connect_pressed(glib::clone!(
                #[weak(rename_to = page)]
                self,
                #[weak]
                pane,
                move |_, _, _, _| page.set_active(&pane)
            ));
            pane.add_controller(click);
            pane.connect_transfer_requested(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |dst, src| page.transfer_from_pane(src, dst)
            ));
            pane.connect_copy_to_other(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |src| {
                    let dst = page.other(src);
                    if !dst.is_ready() {
                        page.toast("Önce karşı panelde bir yer aç");
                        return;
                    }
                    page.transfer_from_pane(src, &dst);
                }
            ));
            pane.connect_files_dropped(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |dst, files| page.transfer_dropped_files(files, dst)
            ));
            pane.connect_changed(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |pane| page.refresh_showing(pane.location().as_ref(), &pane.dir(), Some(pane))
            ));
            pane.connect_toast(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, msg| page.toast(msg)
            ));
        }
    }

    /// Aynı yeri ve dizini gösteren paneller yenilenir.
    fn refresh_showing(&self, location: Option<&Location>, dir: &[u8], except: Option<&FilePane>) {
        for pane in self.panes() {
            if Some(&pane) != except && pane.location().as_ref() == location && pane.dir() == dir {
                pane.reload();
            }
        }
    }

    // --- Aktarım ---

    fn transfer_from_pane(&self, src: &FilePane, dst: &FilePane) {
        let Some(location) = src.location() else {
            return;
        };
        let items = src.selected_entries();
        if items.is_empty() {
            return;
        }
        self.transfer(location, src.dir(), items, src.location_name(), dst);
    }

    /// Dosya yöneticisinden bırakılanlar: her üst dizin için ayrı aktarım.
    fn transfer_dropped_files(&self, files: &gdk::FileList, dst: &FilePane) {
        let mut by_dir: BTreeMap<Vec<u8>, Vec<Vec<u8>>> = BTreeMap::new();
        for file in files.files() {
            let Some(path) = file.path() else {
                continue;
            };
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                continue;
            };
            by_dir
                .entry(parent.as_os_str().as_bytes().to_vec())
                .or_default()
                .push(name.as_bytes().to_vec());
        }
        if by_dir.is_empty() {
            self.toast("Yalnızca yerel dosyalar bırakılabilir");
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[weak]
            dst,
            async move {
                for (dir, names) in by_dir {
                    let mut items = Vec::new();
                    for name in names {
                        if let Ok(Some(entry)) =
                            Location::Local.lookup(&sftp::join(&dir, &name)).await
                        {
                            items.push(entry);
                        }
                    }
                    if !items.is_empty() {
                        page.transfer(Location::Local, dir, items, "Yerel bilgisayar".into(), &dst);
                    }
                }
            }
        ));
    }

    fn transfer(
        &self,
        src: Location,
        src_dir: Vec<u8>,
        items: Vec<Entry>,
        src_label: String,
        dst_pane: &FilePane,
    ) {
        let Some(dst) = dst_pane.location().filter(|_| dst_pane.is_ready()) else {
            self.toast("Hedef panelde bir yer açık değil");
            return;
        };
        let dst_dir = dst_pane.dir();
        if src == dst {
            if src_dir == dst_dir {
                self.toast("Kaynak ve hedef aynı dizin");
                return;
            }
            // Dizin kendi içine kopyalanamaz.
            let into_itself = items.iter().any(|e| {
                let path = sftp::join(&src_dir, &e.name);
                dst_dir == path || dst_dir.starts_with(&sftp::join(&path, b""))
            });
            if into_itself {
                self.toast("Klasör kendi içine kopyalanamaz");
                return;
            }
        }
        let dst_label = dst_pane.location_name();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = page)]
            self,
            async move {
                let mut existing = Vec::new();
                for item in &items {
                    if let Ok(Some(_)) = dst.lookup(&sftp::join(&dst_dir, &item.name)).await {
                        existing.push(item.name.clone());
                    }
                }
                // Çakışan her ad için sorulur; "hepsine uygula" seçilirse
                // cevap kalanların hepsine geçer.
                let mut skip: Vec<Vec<u8>> = Vec::new();
                let mut pending = existing.as_slice();
                while let Some(first) = pending.first() {
                    let (answer, all) = page.ask_conflict(pending).await;
                    let decided = if all { pending.len() } else { 1 };
                    match answer {
                        Conflict::Cancel => return,
                        Conflict::Overwrite => {}
                        Conflict::Skip if all => skip.extend_from_slice(pending),
                        Conflict::Skip => skip.push(first.clone()),
                    }
                    pending = &pending[decided..];
                }
                let items: Vec<Entry> = items
                    .into_iter()
                    .filter(|i| !skip.contains(&i.name))
                    .collect();
                if items.is_empty() {
                    return;
                }
                let refresh_dst = dst.clone();
                let refresh_dir = dst_dir.clone();
                let weak = page.downgrade();
                let transfer = Transfer::start(
                    src,
                    src_dir,
                    items,
                    dst,
                    dst_dir,
                    (src_label, dst_label),
                    move |t| {
                        if let Some(page) = weak.upgrade() {
                            page.refresh_showing(Some(&refresh_dst), &refresh_dir, None);
                            if t.state() == TransferState::Failed {
                                page.toast(&format!("Aktarım başarısız: {}", t.status()));
                            }
                        }
                    },
                );
                page.add_transfer(&transfer);
            }
        ));
    }

    /// Çakışma sorusu: `pending`in ilki için sorulur. Birden çok çakışma
    /// varsa adlar listelenir ve "Bu aktarımdaki hepsine uygula" kutusu çıkar;
    /// işaretliyse cevap kalanların hepsi içindir (ikinci değer).
    async fn ask_conflict(&self, pending: &[Vec<u8>]) -> (Conflict, bool) {
        let body = match pending {
            [one] => format!("Hedefte “{}” zaten var.", sftp::display_name(one)),
            [first, ..] => format!(
                "Hedefte bu adlarla {} öğe zaten var; sıradaki “{}”.",
                pending.len(),
                sftp::display_name(first)
            ),
            [] => String::new(),
        };
        let dialog = ConfirmDialog::new("", Tone::Danger, "Üzerine yazılsın mı?", &body);
        let all = gtk::CheckButton::builder()
            .label("Bu aktarımdaki hepsine uygula")
            .css_classes(["dialog-check"])
            .build();
        if pending.len() > 1 {
            // Tuvaldeki D: çakışan adlar eş aralıklı bir kutuda (en çok 6 ad).
            const SHOWN: usize = 6;
            let mut names: Vec<String> = pending
                .iter()
                .take(SHOWN)
                .map(|n| sftp::display_name(n))
                .collect();
            if pending.len() > SHOWN {
                names.push(format!("… ve {} öğe daha", pending.len() - SHOWN));
            }
            let list = gtk::Label::builder()
                .label(names.join("\n"))
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::Middle)
                .css_classes(["dialog-box", "dialog-mono"])
                .build();
            dialog.add_extra(&list);
            dialog.add_extra(&all);
        }
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.add_response("skip", "Atla", Look::Plain);
        dialog.add_response("overwrite", "Üzerine yaz", Look::Danger);
        dialog.set_default_response("skip");
        let answer = match dialog.choose(self).await.as_str() {
            "overwrite" => Conflict::Overwrite,
            "skip" => Conflict::Skip,
            _ => Conflict::Cancel,
        };
        (answer, all.is_active())
    }

    // --- Aktarım listesi ---

    fn transfer_list(&self) -> Vec<Transfer> {
        let Some(store) = self.imp().transfers.get() else {
            return Vec::new();
        };
        (0..store.n_items())
            .filter_map(|i| store.item(i).and_downcast::<Transfer>())
            .collect()
    }

    fn setup_transfers(&self) {
        let imp = self.imp();
        let store = gio::ListStore::new::<Transfer>();
        imp.transfers_list.bind_model(Some(&store), |obj| {
            let Some(transfer) = obj.downcast_ref::<Transfer>() else {
                return gtk::ListBoxRow::new().upcast();
            };
            transfer_row(transfer).upcast()
        });
        let _ = imp.transfers.set(store);
        imp.transfers_toggle.connect_toggled(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.sync_toggle()
        ));
        self.sync_toggle();
        imp.clear_button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                let Some(store) = page.imp().transfers.get() else {
                    return;
                };
                store.retain(|obj| {
                    obj.downcast_ref::<Transfer>()
                        .is_some_and(|t| t.state() == TransferState::Running)
                });
                page.update_summary();
            }
        ));
    }

    fn add_transfer(&self, transfer: &Transfer) {
        let imp = self.imp();
        if let Some(store) = imp.transfers.get() {
            store.insert(0, transfer);
        }
        transfer.connect_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.update_summary()
        ));
        imp.transfers_toggle.set_active(true);
        self.update_summary();
    }

    /// ▾ gizler, ▴ gösterir; liste açıkken çubuğun altında çizgi.
    fn sync_toggle(&self) {
        let imp = self.imp();
        let toggle = &imp.transfers_toggle;
        let open = toggle.is_active();
        toggle.set_label(if open { "▾" } else { "▴" });
        toggle.set_tooltip_text(Some(if open {
            "Aktarımları gizle"
        } else {
            "Aktarımları göster"
        }));
        let has_rows = imp.transfers.get().is_some_and(|s| s.n_items() > 0);
        if let Some(card) = imp.transfers_revealer.parent() {
            if open && has_rows {
                card.add_css_class("open");
            } else {
                card.remove_css_class("open");
            }
        }
    }

    fn update_summary(&self) {
        let imp = self.imp();
        let all = self.transfer_list();
        let running = all
            .iter()
            .filter(|t| t.state() == TransferState::Running)
            .count();
        imp.transfers_label.set_label(&match (all.len(), running) {
            (0, _) => "⇅ Aktarımlar".to_string(),
            (_, 0) => format!("⇅ Aktarımlar ({})", all.len()),
            (_, n) => format!("⇅ Aktarımlar ({n} sürüyor)"),
        });
        imp.clear_button.set_sensitive(all.len() > running);
        self.sync_toggle();
    }
}

enum Conflict {
    Cancel,
    Skip,
    Overwrite,
}

/// Aktarım satırı (tuval): durum simgesi, ad ve eş aralıklı kaynak → hedef,
/// ince ilerleme çubuğu, durum yazısı, iptal.
fn transfer_row(transfer: &Transfer) -> gtk::ListBoxRow {
    let icon = gtk::Label::builder()
        .valign(gtk::Align::Center)
        .css_classes(["transfer-icon"])
        .build();
    let title = gtk::Label::builder()
        .label(transfer.title())
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .css_classes(["transfer-name"])
        .build();
    let detail = gtk::Label::builder()
        .label(transfer.detail())
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .tooltip_text(transfer.detail())
        .css_classes(["transfer-detail"])
        .build();
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .width_request(300)
        .build();
    text.append(&title);
    text.append(&detail);
    let progress = gtk::ProgressBar::builder()
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    let status = gtk::Label::builder()
        .xalign(1.0)
        .width_request(170)
        .max_width_chars(1)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["transfer-status"])
        .build();
    let cancel = gtk::Button::builder()
        .label("✕")
        .tooltip_text("İptal et")
        .valign(gtk::Align::Center)
        .css_classes(["transfer-cancel"])
        .build();
    cancel.connect_clicked(glib::clone!(
        #[weak]
        transfer,
        move |_| transfer.cancel()
    ));
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    content.append(&icon);
    content.append(&text);
    content.append(&progress);
    content.append(&status);
    content.append(&cancel);
    let row = gtk::ListBoxRow::builder()
        .child(&content)
        .activatable(false)
        .css_classes(["transfer-row"])
        .build();

    let direction = transfer.direction();
    let update = glib::clone!(
        #[weak]
        icon,
        #[weak]
        progress,
        #[weak]
        status,
        #[weak]
        cancel,
        #[weak]
        row,
        move |t: &Transfer| {
            progress.set_fraction(t.fraction());
            status.set_label(&t.status());
            status.set_tooltip_text(Some(&t.status()));
            let state = t.state();
            icon.set_label(match state {
                TransferState::Done => "✓",
                TransferState::Failed => "!",
                TransferState::Cancelled => "–",
                TransferState::Running => match direction {
                    Direction::Upload => "↑",
                    Direction::Download => "↓",
                    Direction::Other => "⇄",
                },
            });
            // Bitince düğme yerini korur ama görünmez ve tıklanmaz.
            let running = state == TransferState::Running;
            cancel.set_sensitive(running);
            cancel.set_can_target(running);
            if running {
                cancel.remove_css_class("gone");
            } else {
                cancel.add_css_class("gone");
            }
            for (class, on) in [
                ("done", state == TransferState::Done),
                ("failed", state == TransferState::Failed),
                ("cancelled", state == TransferState::Cancelled),
            ] {
                if on {
                    row.add_css_class(class);
                } else {
                    row.remove_css_class(class);
                }
            }
        }
    );
    update(transfer);
    transfer.connect_changed(update);
    row
}
