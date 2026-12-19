//! Hostlar ekranının kart ızgarası. Düzen `resources/ui/host-grid.ui`.
//!
//! Gruplar ve hostlar satır satır durur; her satır sütun sayısı kadar kart
//! taşır. Satırlar `RowsView`te sanaldır: yalnızca pencerede görünen satırlar
//! (ve birer yedek) kurulur, kaydırdıkça aynı satır widget'ları başka
//! satırlara bağlanır. 1000 hostta da ekranda birkaç düzine kart vardır.
//!
//! Neden `GtkListView` değil: GTK, ekranda görünenden bağımsız ~200 satırı
//! bağlı tutar ve hepsini ölçer; 1000 hostta her aramada ~600 kart yeniden
//! ölçülüyordu (0,5 sn). Sanal satırların yüksekliği türe göre sabittir
//! (başlık, grup satırı, host satırı): kartlar etiketleri olmasa da aynı
//! yüksekliktedir, böylece hiçbir satırın konumu ölçmeden bilinir.
//!
//! Izgara iş kuralı bilmez: tıklama, bırakma ve seçim sinyallerle `HomePage`e
//! gider. Seçim kipinde karta tıklamak hostu seçer/bırakır.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::OnceLock;

use adw::subclass::prelude::*;
use domain::settings::HostView;
use domain::{GroupName, GroupSummary, HostItem, HostKey, Reachability};
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::{gdk, glib};

use super::columns_layout::ColumnsLayout;
use super::group_card::GroupCard;
use super::host_card::HostCard;

/// Bir kartın en küçük genişliği (`.host-tile` en az genişliği ve iç boşluğu).
const TILE_WIDTH: i32 = 200;
/// Kartlar arası boşluk.
const TILE_SPACING: i32 = 12;
/// Satırın iki yanındaki boşlukların toplamı (`.card-row`).
const ROW_PADDING: i32 = 48;
const MAX_COLUMNS: usize = 8;
/// Fare tekerleği/ok tuşuyla bir adımda kayan mesafe.
const SCROLL_STEP: f64 = 48.0;

/// Bir satır.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Title(&'static str),
    Groups(Vec<GroupSummary>),
    Hosts(Vec<HostItem>),
    /// Liste görünümünün son satırı: tablonun alt köşeleri yuvarlak.
    LastHosts(Vec<HostItem>),
    /// Liste görünümünde tablonun sütun başlıkları.
    ListHeader,
}

impl Row {
    /// Aynı türdeki satırlar aynı yüksekliktedir.
    fn kind(&self) -> usize {
        match self {
            Row::Title(_) => 0,
            Row::Groups(_) => 1,
            Row::Hosts(_) | Row::LastHosts(_) => 2,
            Row::ListHeader => 3,
        }
    }
}

/// Izgarada gösterilecekler.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GridContent {
    pub groups: Vec<GroupSummary>,
    pub hosts: Vec<HostItem>,
    /// Kart menüsündeki "Gruba taşı" için tüm gruplar.
    pub all_groups: Vec<GroupName>,
}

type ReachFn = dyn Fn(&HostKey) -> Reachability;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/host-grid.ui")]
    pub struct HostGrid {
        #[template_child]
        pub scroller: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub view: TemplateChild<super::RowsView>,
        pub content: RefCell<GridContent>,
        /// `all_groups` her değiştiğinde artar (kart menüleri güncel kalsın).
        pub groups_rev: Cell<u64>,
        pub rows: RefCell<Vec<Row>>,
        pub view_mode: Cell<HostView>,
        pub columns: Cell<usize>,
        pub selection_mode: Cell<bool>,
        /// Seçili hostların kimlikleri (`HostKey::token`).
        pub selected: RefCell<BTreeSet<String>>,
        pub reach: RefCell<Option<Rc<ReachFn>>>,
    }

    impl std::fmt::Debug for HostGrid {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("HostGrid")
                .field("rows", &self.rows.borrow().len())
                .field("columns", &self.columns.get())
                .field("selection_mode", &self.selection_mode.get())
                .finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HostGrid {
        const NAME: &'static str = "SshAlperenHostGrid";
        type Type = super::HostGrid;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            super::RowsView::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HostGrid {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("host-activated")
                        .param_types([String::static_type()])
                        .build(),
                    Signal::builder("group-activated")
                        .param_types([String::static_type()])
                        .build(),
                    Signal::builder("host-dropped")
                        .param_types([String::static_type(), String::static_type()])
                        .build(),
                    Signal::builder("selection-changed").build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.view.imp().grid.set(Some(&*self.obj()));
        }
    }

    impl WidgetImpl for HostGrid {}
    impl BinImpl for HostGrid {}
}

glib::wrapper! {
    pub struct HostGrid(ObjectSubclass<imp::HostGrid>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for HostGrid {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl HostGrid {
    // --- Dışarıya açık ---

    /// Gösterilecekleri değiştirir; ekrandaki satırlar yeniden bağlanır.
    pub fn set_content(&self, content: GridContent) {
        let imp = self.imp();
        if *imp.content.borrow() == content && !imp.rows.borrow().is_empty() {
            return;
        }
        let old = imp.content.replace(content);
        if old.all_groups != imp.content.borrow().all_groups {
            imp.groups_rev.set(imp.groups_rev.get() + 1);
        }
        self.rebuild_rows();
    }

    /// Izgara ya da liste.
    pub fn set_view(&self, view: HostView) {
        if self.imp().view_mode.replace(view) != view {
            self.rebuild_rows();
        }
    }

    pub fn scroll_to_top(&self) {
        self.imp().scroller.vadjustment().set_value(0.0);
    }

    pub fn scroller(&self) -> gtk::ScrolledWindow {
        self.imp().scroller.clone()
    }

    /// Kartın erişilebilirlik noktası için durum kaynağı.
    pub fn set_reach_source(&self, f: impl Fn(&HostKey) -> Reachability + 'static) {
        self.imp().reach.replace(Some(Rc::new(f)));
        self.refresh_cards();
    }

    /// Erişilebilirlik ya da seçim değişti: ekrandaki kartlar güncellenir.
    pub fn refresh_cards(&self) {
        self.apply_card_state(&self.imp().view.host_cards());
    }

    /// Kartlara seçim ve erişilebilirlik durumunu uygular.
    fn apply_card_state(&self, cards: &[HostCard]) {
        let imp = self.imp();
        let mode = imp.selection_mode.get();
        let selected = imp.selected.borrow();
        let reach = imp.reach.borrow().clone();
        for card in cards {
            let token = card.token();
            card.set_selection(mode, selected.contains(&token));
            card.set_reach(reach_of(reach.as_deref(), &token));
        }
    }

    pub fn set_selection_mode(&self, on: bool) {
        let imp = self.imp();
        if imp.selection_mode.replace(on) == on {
            return;
        }
        if !on {
            imp.selected.borrow_mut().clear();
        }
        // Seçim kipinde kart başlığı değişir (onay kutusu): satırlar yeniden ölçülür.
        imp.view.invalidate();
        self.refresh_cards();
        self.emit_by_name::<()>("selection-changed", &[]);
    }

    /// Seçili hostlar, ekrandaki sırayla.
    pub fn selected(&self) -> Vec<HostItem> {
        let imp = self.imp();
        let selected = imp.selected.borrow();
        imp.content
            .borrow()
            .hosts
            .iter()
            .filter(|h| selected.contains(&h.key.token()))
            .cloned()
            .collect()
    }

    /// Ekrandaki tüm hostları seçer (hepsi seçiliyse seçimi kaldırır).
    pub fn toggle_select_all(&self) {
        let imp = self.imp();
        let all: BTreeSet<String> = imp
            .content
            .borrow()
            .hosts
            .iter()
            .map(|h| h.key.token())
            .collect();
        let next = if *imp.selected.borrow() == all {
            BTreeSet::new()
        } else {
            all
        };
        imp.selected.replace(next);
        self.refresh_cards();
        self.emit_by_name::<()>("selection-changed", &[]);
    }

    /// Ekranda artık olmayan hostlar seçimden çıkar (ör. silindi, filtre değişti).
    pub fn prune_selection(&self) {
        let imp = self.imp();
        let present: BTreeSet<String> = imp
            .content
            .borrow()
            .hosts
            .iter()
            .map(|h| h.key.token())
            .collect();
        let changed = {
            let mut selected = imp.selected.borrow_mut();
            let before = selected.len();
            selected.retain(|t| present.contains(t));
            selected.len() != before
        };
        if changed {
            self.refresh_cards();
            self.emit_by_name::<()>("selection-changed", &[]);
        }
    }

    pub fn connect_host_activated<F: Fn(&Self, &str) + 'static>(&self, f: F) {
        self.connect_closure(
            "host-activated",
            false,
            glib::closure_local!(move |grid: &Self, token: String| f(grid, &token)),
        );
    }

    pub fn connect_group_activated<F: Fn(&Self, &str) + 'static>(&self, f: F) {
        self.connect_closure(
            "group-activated",
            false,
            glib::closure_local!(move |grid: &Self, name: String| f(grid, &name)),
        );
    }

    /// Bir grup kartına host bırakıldı: (host kimliği, grup adı). Doğrulanmamış.
    pub fn connect_host_dropped<F: Fn(&Self, &str, &str) + 'static>(&self, f: F) {
        self.connect_closure(
            "host-dropped",
            false,
            glib::closure_local!(move |grid: &Self, token: String, group: String| f(
                grid, &token, &group
            )),
        );
    }

    pub fn connect_selection_changed<F: Fn(&Self) + 'static>(&self, f: F) {
        self.connect_closure(
            "selection-changed",
            false,
            glib::closure_local!(move |grid: &Self| f(grid)),
        );
    }

    // --- İç işler ---

    fn columns(&self) -> usize {
        self.imp().columns.get().max(1)
    }

    /// Genişlik değişti (`RowsView` yerleşimi sırasında): sütun sayısı
    /// değiştiyse satırlar yeniden bölünür. `true`: satırlar değişti.
    fn set_width(&self, width: i32) -> bool {
        let fit = (width - ROW_PADDING + TILE_SPACING) / (TILE_WIDTH + TILE_SPACING);
        let columns = usize::try_from(fit).unwrap_or(1).clamp(1, MAX_COLUMNS);
        if self.imp().columns.replace(columns) == columns {
            return false;
        }
        self.split();
        true
    }

    fn rebuild_rows(&self) {
        self.split();
        self.imp().view.invalidate();
    }

    fn split(&self) {
        let imp = self.imp();
        let list_mode = imp.view_mode.get() == HostView::List;
        let rows = split_rows(&imp.content.borrow(), self.columns(), list_mode);
        imp.rows.replace(rows);
    }

    fn on_host_activated(&self, token: &str) {
        let imp = self.imp();
        if !imp.selection_mode.get() {
            self.emit_by_name::<()>("host-activated", &[&token.to_string()]);
            return;
        }
        {
            let mut selected = imp.selected.borrow_mut();
            if !selected.remove(token) {
                selected.insert(token.to_string());
            }
        }
        self.refresh_cards();
        self.emit_by_name::<()>("selection-changed", &[]);
    }
}

fn reach_of(reach: Option<&ReachFn>, token: &str) -> Reachability {
    match (reach, HostKey::from_token(token)) {
        (Some(f), Some(key)) => f(&key),
        _ => Reachability::Unknown,
    }
}

/// İçeriği satırlara böler: başlık, grup satırları, başlık, host satırları.
fn split_rows(content: &GridContent, columns: usize, list_mode: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let headings = !content.groups.is_empty();
    if headings {
        rows.push(Row::Title("GRUPLAR"));
        rows.extend(
            content
                .groups
                .chunks(columns)
                .map(|c| Row::Groups(c.to_vec())),
        );
    }
    if !content.hosts.is_empty() {
        if headings {
            rows.push(Row::Title("HOSTLAR"));
        }
        if list_mode {
            rows.push(Row::ListHeader);
            let last = content.hosts.len() - 1;
            rows.extend(content.hosts.iter().enumerate().map(|(i, h)| {
                if i == last {
                    Row::LastHosts(vec![h.clone()])
                } else {
                    Row::Hosts(vec![h.clone()])
                }
            }));
        } else {
            rows.extend(
                content
                    .hosts
                    .chunks(columns)
                    .map(|c| Row::Hosts(c.to_vec())),
            );
        }
    }
    rows
}

// --- Sanal satırlar ---

mod view_imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct RowsView {
        pub grid: glib::WeakRef<super::HostGrid>,
        pub hadjustment: RefCell<Option<gtk::Adjustment>>,
        pub vadjustment: RefCell<Option<gtk::Adjustment>>,
        pub vhandler: RefCell<Option<glib::SignalHandlerId>>,
        pub hscroll_policy: Cell<Option<gtk::ScrollablePolicy>>,
        pub vscroll_policy: Cell<Option<gtk::ScrollablePolicy>>,
        /// Satır widget'ları ve şu an gösterdikleri satırın sırası.
        pub pool: RefCell<Vec<(super::CardRow, Option<usize>)>>,
        /// Türe göre satır yüksekliği (genişlik değişince ya da `invalidate` ile silinir).
        pub heights: RefCell<[Option<i32>; 4]>,
        /// Yüksekliklerin ölçüldüğü genişlik.
        pub width: Cell<i32>,
        /// Tür başına ölçüm satırı (görünmez; yalnızca ölçülür).
        pub probes: RefCell<Vec<super::CardRow>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RowsView {
        const NAME: &'static str = "SshAlperenRowsView";
        type Type = super::RowsView;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);
    }

    impl ObjectImpl for RowsView {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPS: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPS.get_or_init(|| {
                vec![
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("hadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("vadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("hscroll-policy"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("vscroll-policy"),
                ]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "hadjustment" => {
                    self.hadjustment
                        .replace(value.get::<Option<gtk::Adjustment>>().ok().flatten());
                }
                "vadjustment" => {
                    let adj = value.get::<Option<gtk::Adjustment>>().ok().flatten();
                    if let (Some(old), Some(id)) = (self.vadjustment.take(), self.vhandler.take()) {
                        old.disconnect(id);
                    }
                    if let Some(adj) = &adj {
                        let weak = self.obj().downgrade();
                        let id = adj.connect_value_changed(move |_| {
                            if let Some(view) = weak.upgrade() {
                                view.queue_allocate();
                            }
                        });
                        self.vhandler.replace(Some(id));
                    }
                    self.vadjustment.replace(adj);
                    self.obj().queue_allocate();
                }
                "hscroll-policy" => {
                    if let Ok(p) = value.get() {
                        self.hscroll_policy.set(Some(p));
                    }
                }
                "vscroll-policy" => {
                    if let Ok(p) = value.get() {
                        self.vscroll_policy.set(Some(p));
                    }
                }
                _ => {}
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "hadjustment" => self.hadjustment.borrow().to_value(),
                "vadjustment" => self.vadjustment.borrow().to_value(),
                "hscroll-policy" => self
                    .hscroll_policy
                    .get()
                    .unwrap_or(gtk::ScrollablePolicy::Minimum)
                    .to_value(),
                "vscroll-policy" => self
                    .vscroll_policy
                    .get()
                    .unwrap_or(gtk::ScrollablePolicy::Minimum)
                    .to_value(),
                _ => glib::Value::from_type(pspec.value_type()),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
            self.obj().add_css_class("host-rows");
        }

        fn dispose(&self) {
            for (row, _) in self.pool.take() {
                row.unparent();
            }
            for row in self.probes.take() {
                row.unparent();
            }
        }
    }

    impl WidgetImpl for RowsView {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            // Kaydırılan alan: boyutu kaydırma çubuğu belirler.
            match orientation {
                gtk::Orientation::Horizontal => {
                    (TILE_WIDTH + ROW_PADDING, TILE_WIDTH + ROW_PADDING, -1, -1)
                }
                _ => (0, 0, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            self.obj().layout(width, height);
        }

        // Klavyeyle ekran dışındaki (yedek) satıra geçilince oraya kaydır.
        fn set_focus_child(&self, child: Option<&gtk::Widget>) {
            self.parent_set_focus_child(child);
            if let Some(child) = child {
                self.obj().scroll_to_row_of(child);
            }
        }
    }

    impl ScrollableImpl for RowsView {}
}

glib::wrapper! {
    pub struct RowsView(ObjectSubclass<view_imp::RowsView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl RowsView {
    fn grid(&self) -> Option<HostGrid> {
        self.imp().grid.upgrade()
    }

    /// Satırlar değişti: ekrandakiler yeniden bağlanır, yükseklikler yeniden ölçülür.
    fn invalidate(&self) {
        let imp = self.imp();
        imp.heights.replace([None; 4]);
        for (_, index) in imp.pool.borrow_mut().iter_mut() {
            *index = None;
        }
        self.queue_allocate();
    }

    /// `child` satırını görünür alana getirir.
    fn scroll_to_row_of(&self, child: &gtk::Widget) {
        let imp = self.imp();
        let Some(index) = imp
            .pool
            .borrow()
            .iter()
            .find(|(row, _)| row.upcast_ref::<gtk::Widget>() == child)
            .and_then(|(_, index)| *index)
        else {
            return;
        };
        let (Some(grid), Some(adj)) = (self.grid(), imp.vadjustment.borrow().clone()) else {
            return;
        };
        let heights = *imp.heights.borrow();
        let height_of = |row: &Row| f64::from(heights[row.kind()].unwrap_or(0));
        let rows = grid.imp().rows.borrow();
        let top: f64 = rows.iter().take(index).map(height_of).sum();
        let bottom = top + rows.get(index).map_or(0.0, height_of);
        let (value, page) = (adj.value(), adj.page_size());
        if top < value {
            adj.set_value(top);
        } else if bottom > value + page {
            adj.set_value(bottom - page);
        }
    }

    /// Ekranda kurulu host kartları.
    fn host_cards(&self) -> Vec<HostCard> {
        self.imp()
            .pool
            .borrow()
            .iter()
            .filter(|(_, i)| i.is_some())
            .flat_map(|(row, _)| row.visible_host_cards())
            .collect()
    }

    /// Bir türün satır yüksekliği: o türden ilk satır görünmez bir ölçüm
    /// satırına bağlanıp ölçülür.
    fn row_height(&self, grid: &HostGrid, rows: &[Row], kind: usize, width: i32) -> i32 {
        let imp = self.imp();
        if let Some(h) = imp.heights.borrow()[kind] {
            return h;
        }
        let Some(sample) = rows.iter().find(|r| r.kind() == kind) else {
            return 0;
        };
        let probe = {
            let mut probes = imp.probes.borrow_mut();
            while probes.len() <= kind {
                let probe = CardRow::new(grid);
                probe.set_parent(self);
                probe.set_child_visible(false);
                probes.push(probe);
            }
            probes[kind].clone()
        };
        probe.bind(sample, grid);
        let (_, natural, _, _) = probe.measure(gtk::Orientation::Vertical, width);
        imp.heights.borrow_mut()[kind] = Some(natural);
        natural
    }

    fn layout(&self, width: i32, height: i32) {
        let imp = self.imp();
        let Some(grid) = self.grid() else {
            return;
        };
        if imp.width.replace(width) != width {
            imp.heights.replace([None; 4]);
            if grid.set_width(width) {
                for (_, index) in imp.pool.borrow_mut().iter_mut() {
                    *index = None;
                }
            }
        }
        let rows = grid.imp().rows.borrow().clone();
        let heights: Vec<i32> = (0..4)
            .map(|kind| self.row_height(&grid, &rows, kind, width))
            .collect();
        let total: i32 = rows.iter().map(|r| heights[r.kind()]).sum();

        if let Some(adj) = imp.hadjustment.borrow().as_ref() {
            adj.configure(0.0, 0.0, f64::from(width), 1.0, 1.0, f64::from(width));
        }
        let mut offset_top = 0.0;
        if let Some(adj) = imp.vadjustment.borrow().as_ref() {
            let max = f64::from((total - height).max(0));
            let value = adj.value().clamp(0.0, max);
            // configure() value-changed yayarsa yeniden yerleşim istenir; zararsız.
            adj.configure(
                value,
                0.0,
                // Üst sınır en az bir sayfa (GTK: lower + page_size <= upper).
                f64::from(total.max(height)),
                SCROLL_STEP,
                f64::from(height) * 0.9,
                f64::from(height),
            );
            offset_top = value;
        }
        let top = offset_top as i32;

        // Görünen satırlar (üstte ve altta birer yedek: klavyeyle gezinirken odak kaybolmasın).
        let mut visible = Vec::new();
        let mut y = 0;
        for (i, row) in rows.iter().enumerate() {
            let h = heights[row.kind()];
            if y + h >= top - h && y <= top + height + h {
                visible.push((i, y, h));
            }
            if y > top + height + h {
                break;
            }
            y += h;
        }

        let mut pool = imp.pool.borrow_mut();
        // Görünmeyen satırları gösteren widget'lar boşa çıkar.
        for (row, index) in pool.iter_mut() {
            if index.is_some_and(|i| !visible.iter().any(|(v, _, _)| *v == i)) {
                *index = None;
                row.set_child_visible(false);
            }
        }
        // Yeni bağlanan satırların kartları (seçim/erişilebilirlik uygulanacak).
        let mut fresh = Vec::new();
        for &(i, y, h) in &visible {
            let pos = match pool.iter().position(|(_, index)| *index == Some(i)) {
                Some(pos) => pos,
                None => {
                    let pos = match pool.iter().position(|(_, index)| index.is_none()) {
                        Some(pos) => pos,
                        None => {
                            let row = CardRow::new(&grid);
                            row.set_parent(self);
                            pool.push((row, None));
                            pool.len() - 1
                        }
                    };
                    pool[pos].1 = Some(i);
                    pool[pos].0.bind(&rows[i], &grid);
                    fresh.extend(pool[pos].0.visible_host_cards());
                    pos
                }
            };
            let row = &pool[pos].0;
            row.set_child_visible(true);
            let _ = row.measure(gtk::Orientation::Vertical, width);
            row.size_allocate(&gtk::Allocation::new(0, y - top, width, h), -1);
        }
        for (row, index) in pool.iter() {
            if index.is_none() {
                row.set_child_visible(false);
            }
        }
        // Widget sırası satır sırasıyla aynı olsun: Tab sırası buna göre.
        let mut order: Vec<(usize, CardRow)> = pool
            .iter()
            .filter_map(|(row, index)| index.map(|i| (i, row.clone())))
            .collect();
        order.sort_by_key(|(i, _)| *i);
        let mut prev: Option<gtk::Widget> = None;
        for (_, row) in &order {
            if row.prev_sibling() != prev {
                row.insert_after(self, prev.as_ref());
            }
            prev = Some(row.clone().upcast());
        }
        drop(pool);
        grid.apply_card_state(&fresh);
    }
}

// --- Satır ---

/// Bir satırın son bağlandığı durum: (satır, sütun, liste mi, seçim kipi mi,
/// grup sürümü).
type RowState = (Row, usize, bool, bool, u64);

mod row_imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct CardRow {
        pub grid: glib::WeakRef<super::HostGrid>,
        pub title: OnceCell<gtk::Label>,
        /// Liste görünümünde tablonun başlık satırı.
        pub list_header: OnceCell<gtk::Box>,
        pub groups: RefCell<Vec<GroupCard>>,
        /// Izgara ve liste düzenindeki host kartları (görünüm değişince
        /// kartlar yeniden kurulmaz; diğer düzenin kartları gizlenir).
        pub hosts: RefCell<Vec<HostCard>>,
        pub list_hosts: RefCell<Vec<HostCard>>,
        /// Son bağlanan satır ve onu etkileyen durum; aynıysa yeniden bağlanmaz.
        pub last: RefCell<Option<super::RowState>>,
        /// Son satırda boş kalan hücreler: kartlar diğer satırlarla aynı genişlikte kalsın.
        pub fillers: RefCell<Vec<gtk::Box>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CardRow {
        const NAME: &'static str = "SshAlperenCardRow";
        type Type = super::CardRow;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for CardRow {}
    impl WidgetImpl for CardRow {}
    impl BoxImpl for CardRow {}
}

glib::wrapper! {
    pub struct CardRow(ObjectSubclass<row_imp::CardRow>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl CardRow {
    fn new(grid: &HostGrid) -> Self {
        let row: Self = glib::Object::builder()
            .property("orientation", gtk::Orientation::Horizontal)
            .property("spacing", TILE_SPACING)
            .build();
        row.add_css_class("card-row");
        row.imp().grid.set(Some(grid));
        row
    }

    fn bind(&self, row: &Row, grid: &HostGrid) {
        let imp = self.imp();
        let gimp = grid.imp();
        let columns = grid.columns();
        let list_mode = gimp.view_mode.get() == HostView::List;
        // Seçim ve erişilebilirlik `refresh_cards` ile ayrıca güncellenir.
        let state = (
            row.clone(),
            columns,
            list_mode,
            gimp.selection_mode.get(),
            gimp.groups_rev.get(),
        );
        if imp.last.borrow().as_ref() == Some(&state) {
            return;
        }
        imp.last.replace(Some(state));
        let (groups, hosts, title): (&[GroupSummary], &[HostItem], Option<&str>) = match row {
            Row::Title(t) => (&[], &[], Some(t)),
            Row::Groups(g) => (g, &[], None),
            Row::Hosts(h) | Row::LastHosts(h) => (&[], h, None),
            Row::ListHeader => (&[], &[], None),
        };
        let cells = match row {
            Row::Title(_) | Row::ListHeader => 0,
            Row::Groups(_) => columns,
            Row::Hosts(_) | Row::LastHosts(_) if list_mode => 1,
            Row::Hosts(_) | Row::LastHosts(_) => columns,
        };
        let header = matches!(row, Row::ListHeader);
        if header {
            let head = self.list_header();
            // Onay kutusu sütunu yalnızca seçim kipinde.
            if let Some(check) = head.first_child() {
                check.set_visible(gimp.selection_mode.get());
            }
        }
        if let Some(head) = imp.list_header.get() {
            head.set_visible(header);
        }
        // Tablo satırları (başlık ve hostlar) aralıksız; bölüm başlığı ve
        // grup satırı ızgaradaki boşluklarını korur.
        let table_row = matches!(row, Row::Hosts(_) | Row::LastHosts(_) | Row::ListHeader);
        if list_mode && table_row {
            self.add_css_class("list-row");
        } else {
            self.remove_css_class("list-row");
        }
        let last_row = matches!(row, Row::LastHosts(_));

        self.set_homogeneous(title.is_none());
        if title.is_some() {
            self.add_css_class("title-row");
        } else {
            self.remove_css_class("title-row");
        }
        if let Some(text) = title {
            self.title_label().set_label(text);
        }
        if let Some(label) = imp.title.get() {
            label.set_visible(title.is_some());
        }

        self.ensure_groups(groups.len());
        for (i, card) in imp.groups.borrow().iter().enumerate() {
            match groups.get(i) {
                Some(group) => {
                    card.bind(group);
                    card.set_visible(true);
                }
                None => card.set_visible(false),
            }
        }

        let (pool, other) = if list_mode {
            (&imp.list_hosts, &imp.hosts)
        } else {
            (&imp.hosts, &imp.list_hosts)
        };
        for card in other.borrow().iter() {
            card.set_visible(false);
        }
        self.ensure_hosts(hosts.len(), list_mode);
        let mode = gimp.selection_mode.get();
        let selected = gimp.selected.borrow();
        let reach = gimp.reach.borrow().clone();
        let all_groups = gimp.content.borrow().all_groups.clone();
        for (i, card) in pool.borrow().iter().enumerate() {
            match hosts.get(i) {
                Some(item) => {
                    card.bind(item, &all_groups);
                    let token = item.key.token();
                    card.set_selection(mode, selected.contains(&token));
                    card.set_reach(reach_of(reach.as_deref(), &token));
                    if last_row {
                        card.add_css_class("last");
                    } else {
                        card.remove_css_class("last");
                    }
                    card.set_visible(true);
                }
                None => card.set_visible(false),
            }
        }

        let empty = cells.saturating_sub(groups.len() + hosts.len());
        while imp.fillers.borrow().len() < empty {
            let filler = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            self.append(&filler);
            imp.fillers.borrow_mut().push(filler);
        }
        for (i, filler) in imp.fillers.borrow().iter().enumerate() {
            filler.set_visible(i < empty);
        }
    }

    /// Görünen host kartları (seçim ve erişilebilirlik güncellemesi için).
    fn visible_host_cards(&self) -> Vec<HostCard> {
        let imp = self.imp();
        imp.hosts
            .borrow()
            .iter()
            .chain(imp.list_hosts.borrow().iter())
            .filter(|c| c.is_visible())
            .cloned()
            .collect()
    }

    /// Tablo başlığı: host satırlarıyla aynı sütun yerleşimi.
    fn list_header(&self) -> gtk::Box {
        self.imp()
            .list_header
            .get_or_init(|| {
                let head = gtk::Box::builder()
                    .hexpand(true)
                    .css_classes(["list-header"])
                    .build();
                for text in ["", "", "AD", "ADRES", "ETİKETLER", "SON BAĞLANTI", ""] {
                    head.append(&gtk::Label::builder().label(text).xalign(0.0).build());
                }
                head.set_layout_manager(Some(ColumnsLayout::default()));
                self.append(&head);
                head
            })
            .clone()
    }

    fn title_label(&self) -> gtk::Label {
        self.imp()
            .title
            .get_or_init(|| {
                let label = gtk::Label::builder()
                    .xalign(0.0)
                    .hexpand(true)
                    .css_classes(["shelf-title"])
                    .build();
                self.prepend(&label);
                label
            })
            .clone()
    }

    /// Kartın eklenmesi gereken yer: kendi türünün son kartından sonra; boş
    /// hücreler hep en sonda kalır.
    fn insert_card(&self, card: &impl IsA<gtk::Widget>, after: Option<gtk::Widget>) {
        let after = after.or_else(|| self.imp().title.get().map(|t| t.clone().upcast()));
        match after {
            Some(after) => self.insert_child_after(card, Some(&after)),
            None => self.prepend(card),
        }
    }

    fn ensure_groups(&self, n: usize) {
        let imp = self.imp();
        while imp.groups.borrow().len() < n {
            let card = GroupCard::default();
            let after = imp.groups.borrow().last().map(|c| c.clone().upcast());
            self.insert_card(&card, after);
            let grid = imp.grid.clone();
            card.connect_activated(move |card| {
                if let (Some(grid), Some(name)) = (grid.upgrade(), card.name()) {
                    grid.emit_by_name::<()>("group-activated", &[&name.to_string()]);
                }
            });
            accept_drops(&card, imp.grid.clone());
            imp.groups.borrow_mut().push(card);
        }
    }

    fn ensure_hosts(&self, n: usize, list_mode: bool) {
        let imp = self.imp();
        let pool = if list_mode {
            &imp.list_hosts
        } else {
            &imp.hosts
        };
        while pool.borrow().len() < n {
            let card = HostCard::default();
            if list_mode {
                card.set_list_layout();
            }
            // Boş hücreler hep en sonda kalsın: kart, var olan kartların ardına.
            let after = imp
                .list_hosts
                .borrow()
                .last()
                .or(imp.hosts.borrow().last())
                .map(|c| c.clone().upcast())
                .or_else(|| imp.groups.borrow().last().map(|c| c.clone().upcast()));
            self.insert_card(&card, after);
            let grid = imp.grid.clone();
            card.connect_activated(move |card| {
                if let Some(grid) = grid.upgrade() {
                    grid.on_host_activated(&card.token());
                }
            });
            pool.borrow_mut().push(card);
        }
    }
}

/// Grup kartına bırakılan host kimliği ızgaranın `host-dropped` sinyaline gider.
fn accept_drops(card: &GroupCard, grid: glib::WeakRef<HostGrid>) {
    let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
    let weak = card.downgrade();
    target.connect_enter(glib::clone!(
        #[weak]
        card,
        #[upgrade_or]
        gdk::DragAction::empty(),
        move |_, _, _| {
            card.set_drop_hover(true);
            gdk::DragAction::MOVE
        }
    ));
    target.connect_leave(glib::clone!(
        #[weak]
        card,
        move |_| card.set_drop_hover(false)
    ));
    target.connect_drop(move |_, value, _, _| {
        if let Some(card) = weak.upgrade() {
            card.set_drop_hover(false);
        }
        let (Some(card), Some(grid)) = (weak.upgrade(), grid.upgrade()) else {
            return false;
        };
        let (Some(name), Ok(token)) = (card.name(), value.get::<String>()) else {
            return false;
        };
        grid.emit_by_name::<()>("host-dropped", &[&token, &name.to_string()]);
        true
    });
    card.add_controller(target);
}
