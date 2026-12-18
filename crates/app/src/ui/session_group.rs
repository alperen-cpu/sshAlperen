//! Bir sekmenin içeriği: bölünmüş ekran. Bir ya da daha çok oturum
//! (`TerminalPage`), iç içe `gtk::Paned`lerle yan yana ve alt alta dizilir.
//!
//! Ağaç: kök tek bir oturum ya da bir `Paned`dır; her `Paned`in iki çocuğu
//! vardır (oturum ya da yine `Paned`). Bölme, bir oturumun yerine o oturumu
//! ve yeni parçayı taşıyan bir `Paned` koyar; kapatma, `Paned`in yerine kalan
//! çocuğu koyar. Yeni parça tek oturum ya da başka bir sekmeden sürüklenip
//! bırakılmış bütün bir ağaç olabilir (ADR 0009). Düzende yapı yalnızca
//! koddadır (şablonu yoktur); oturumlar `TerminalPage` gibi koddan kurulur.
//!
//! Odaktaki oturum (son tıklanan/yazılan) izlenir: bölme ve kapatma ona
//! uygulanır, sekme başlığı ve simgesi ondan gelir. Bölme sayısı ya da odak
//! değişince `changed` sinyali gider.
//!
//! Yayın (broadcast): açıkken bir bölmeye yazılan her şey (tuşlar,
//! yapıştırma) gruptaki diğer canlı bölmelere de gider. Yalnızca birden çok
//! bölme varken açılabilir; bölmeler turuncu çerçeveyle işaretlenir.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use gtk::glib::subclass::Signal;

use super::terminal_page::TerminalPage;

/// Odaktaki bölmeyi belirten CSS sınıfı (yalnızca birden çok bölme varken).
const FOCUSED_CLASS: &str = "focused-pane";
/// Bölünmüşken her bölme ayrı, yuvarlak köşeli bir kutudur (tuvaldeki gibi).
const SPLIT_CLASS: &str = "split-pane";
/// Yayın açıkken bölmelerin CSS sınıfı.
const BROADCAST_CLASS: &str = "broadcast-pane";

/// Bir bölmenin hangi kenarına eklenecek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    /// Bölmenin içindeki `(x, y)` noktasına en yakın kenar (`w`×`h` bölme).
    pub fn nearest(x: f64, y: f64, w: f64, h: f64) -> Self {
        let (dx, dy) = (x / w.max(1.0) - 0.5, y / h.max(1.0) - 0.5);
        if dx.abs() >= dy.abs() {
            if dx < 0.0 { Edge::Left } else { Edge::Right }
        } else if dy < 0.0 {
            Edge::Top
        } else {
            Edge::Bottom
        }
    }

    fn orientation(self) -> gtk::Orientation {
        match self {
            Edge::Left | Edge::Right => gtk::Orientation::Horizontal,
            Edge::Top | Edge::Bottom => gtk::Orientation::Vertical,
        }
    }

    /// Yeni parça `Paned`in başına mı gelir?
    fn first(self) -> bool {
        matches!(self, Edge::Left | Edge::Top)
    }
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct SessionGroup {
        pub focused: RefCell<glib::WeakRef<TerminalPage>>,
        /// Yazılanlar tüm bölmelere gidiyor mu.
        pub broadcast: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SessionGroup {
        const NAME: &'static str = "SshAlperenSessionGroup";
        type Type = super::SessionGroup;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for SessionGroup {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }

    impl WidgetImpl for SessionGroup {
        fn grab_focus(&self) -> bool {
            match self.obj().focused() {
                Some(page) => page.grab_focus(),
                None => false,
            }
        }
    }

    impl BinImpl for SessionGroup {}
}

glib::wrapper! {
    pub struct SessionGroup(ObjectSubclass<imp::SessionGroup>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl SessionGroup {
    pub fn new(first: &TerminalPage) -> Self {
        let group: Self = glib::Object::new();
        GROUPS.with(|g| {
            let mut g = g.borrow_mut();
            g.retain(|w| w.upgrade().is_some());
            g.push(group.downgrade());
        });
        group.add_css_class("session-group");
        group.set_child(Some(first));
        group.imp().focused.replace(first.downgrade());
        group.update_focus_marks();
        group
    }

    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("changed", false, glib::closure_local!(move |g: &Self| f(g)))
    }

    /// `page` hangi gruptaysa o.
    pub fn of(page: &TerminalPage) -> Option<Self> {
        page.ancestor(Self::static_type()).and_downcast()
    }

    /// İçindeki oturumlar, soldan sağa / yukarıdan aşağıya.
    pub fn pages(&self) -> Vec<TerminalPage> {
        let mut out = Vec::new();
        if let Some(child) = self.child() {
            collect(&child, &mut out);
        }
        out
    }

    /// Odaktaki oturum; yoksa ilki.
    pub fn focused(&self) -> Option<TerminalPage> {
        let focused = self.imp().focused.borrow().upgrade();
        focused
            .filter(|p| p.is_ancestor(self))
            .or_else(|| self.pages().into_iter().next())
    }

    /// Odaktaki oturumu böler: `page` onun sağına (`Horizontal`) ya da altına
    /// (`Vertical`) gelir ve odak ona geçer.
    pub fn split(&self, page: &TerminalPage, orientation: gtk::Orientation) {
        let edge = match orientation {
            gtk::Orientation::Vertical => Edge::Bottom,
            _ => Edge::Right,
        };
        match self.focused() {
            Some(target) => self.insert(&target, page.upcast_ref(), edge),
            None => {
                self.set_child(Some(page));
                self.set_focused(page);
            }
        }
        page.grab_focus();
    }

    /// `part`ı (oturum ya da bütün bir bölme ağacı) `target` bölmesinin
    /// `edge` kenarına yerleştirir; odak `part`ın ilk oturumuna geçer.
    pub fn insert(&self, target: &TerminalPage, part: &gtk::Widget, edge: Edge) {
        let paned = gtk::Paned::builder()
            .orientation(edge.orientation())
            .wide_handle(true)
            .css_classes(["terminal-split"])
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();
        keep_centered(&paned);
        self.replace(target.upcast_ref(), paned.upcast_ref());
        let (start, end) = if edge.first() {
            (part, target.upcast_ref())
        } else {
            (target.upcast_ref(), part)
        };
        paned.set_start_child(Some(start));
        paned.set_end_child(Some(end));
        match first_page(part) {
            Some(page) => self.set_focused(&page),
            None => self.changed(),
        }
    }

    /// Bölme ağacı (ADR 0016 eki); yapraklar `kept` içindeki sıra. `kept`te
    /// olmayan bölmeler ağaçtan düşülür (tek çocuklu bölme kalkar).
    pub fn layout_of(&self, kept: &[TerminalPage]) -> Option<domain::restore::Layout> {
        fn walk(w: &gtk::Widget, kept: &[TerminalPage]) -> Option<domain::restore::Layout> {
            use domain::restore::Layout;
            if let Some(page) = w.downcast_ref::<TerminalPage>() {
                return kept.iter().position(|p| p == page).map(Layout::Pane);
            }
            let paned = w.downcast_ref::<gtk::Paned>()?;
            let start = paned.start_child().and_then(|c| walk(&c, kept));
            let end = paned.end_child().and_then(|c| walk(&c, kept));
            match (start, end) {
                (Some(start), Some(end)) => Some(Layout::Split {
                    side_by_side: paned.orientation() == gtk::Orientation::Horizontal,
                    start: Box::new(start),
                    end: Box::new(end),
                }),
                (one, other) => one.or(other),
            }
        }
        walk(&self.child()?, kept)
    }

    /// Oturumları `layout`a göre yeniden yerleştirir (geri açmada). `pages`
    /// gruptaki oturumların tamamı olmalı; düzen geçersizse dokunulmaz.
    pub fn arrange(&self, layout: &domain::restore::Layout, pages: &[TerminalPage]) {
        let mut valid = vec![false; pages.len()];
        let ok = layout.leaves(&mut |i| match valid.get_mut(i) {
            Some(v) if !*v => {
                *v = true;
                true
            }
            _ => false,
        });
        if !ok || valid.iter().any(|v| !v) || self.pages().len() != pages.len() {
            return;
        }
        let focused = self.focused();
        if let Some(root) = self.child() {
            self.set_child(None::<&gtk::Widget>);
            detach(&root);
        }
        fn build(layout: &domain::restore::Layout, pages: &[TerminalPage]) -> gtk::Widget {
            use domain::restore::Layout;
            match layout {
                Layout::Pane(i) => pages[*i].clone().upcast(),
                Layout::Split {
                    side_by_side,
                    start,
                    end,
                } => {
                    let paned = gtk::Paned::builder()
                        .orientation(if *side_by_side {
                            gtk::Orientation::Horizontal
                        } else {
                            gtk::Orientation::Vertical
                        })
                        .wide_handle(true)
                        .css_classes(["terminal-split"])
                        .shrink_start_child(false)
                        .shrink_end_child(false)
                        .build();
                    keep_centered(&paned);
                    paned.set_start_child(Some(&build(start, pages)));
                    paned.set_end_child(Some(&build(end, pages)));
                    paned.upcast()
                }
            }
        }
        self.set_child(Some(&build(layout, pages)));
        match focused {
            Some(page) => self.set_focused(&page),
            None => self.changed(),
        }
    }

    /// Bütün ağacı gruptan çıkarıp döner (başka bir gruba taşımak için);
    /// grup boşalır.
    pub fn take_all(&self) -> Option<gtk::Widget> {
        let root = self.child()?;
        release_focus(&root);
        self.set_child(None::<&gtk::Widget>);
        self.changed();
        Some(root)
    }

    /// Oturumu çıkarır; yerini kardeşi alır. Grup boşaldıysa `true`.
    pub fn remove(&self, page: &TerminalPage) -> bool {
        let Some(parent) = page.parent() else {
            return self.pages().is_empty();
        };
        release_focus(page.upcast_ref());
        if let Ok(paned) = parent.clone().downcast::<gtk::Paned>() {
            let start = paned.start_child();
            let sibling = if start.as_ref() == Some(page.upcast_ref()) {
                paned.end_child()
            } else {
                start
            };
            paned.set_start_child(None::<&gtk::Widget>);
            paned.set_end_child(None::<&gtk::Widget>);
            if let Some(sibling) = sibling {
                self.replace(paned.upcast_ref(), &sibling);
                if let Some(next) = first_page(&sibling) {
                    self.set_focused(&next);
                    if self.is_mapped() {
                        next.grab_focus();
                    }
                }
            }
        } else if parent == *self.upcast_ref::<gtk::Widget>() {
            self.set_child(None::<&gtk::Widget>);
        }
        self.changed();
        self.pages().is_empty()
    }

    /// Bu sekmede yayın açık mı (sekmeninki ya da tüm sekmelere yayın)?
    pub fn is_broadcasting(&self) -> bool {
        self.imp().broadcast.get() || broadcast_all()
    }

    /// Yalnızca bu sekmenin yayını.
    pub fn is_tab_broadcasting(&self) -> bool {
        self.imp().broadcast.get()
    }

    /// Yayını açar/kapatır; tek bölmede açılmaz.
    pub fn set_broadcast(&self, on: bool) {
        let on = on && self.pages().len() > 1;
        if self.imp().broadcast.replace(on) != on {
            self.changed();
        }
    }

    /// `source`a yazılanları diğer canlı bölmelere iletir (yayın açıksa).
    pub fn broadcast_from(&self, source: &TerminalPage, data: &[u8]) {
        if !self.is_broadcasting() {
            return;
        }
        let pages = if broadcast_all() {
            all_groups().iter().flat_map(Self::pages).collect()
        } else {
            self.pages()
        };
        for page in pages {
            if &page != source && page.is_live() {
                page.feed_input(data);
            }
        }
    }

    /// Odağı `dir` yönündeki komşu bölmeye taşır; yoksa bir şey olmaz.
    pub fn focus_neighbor(&self, dir: domain::layout::Direction) {
        let Some(current) = self.focused() else {
            return;
        };
        let rect = |p: &TerminalPage| {
            p.compute_bounds(self).map(|b| domain::layout::Rect {
                x: f64::from(b.x()),
                y: f64::from(b.y()),
                w: f64::from(b.width()),
                h: f64::from(b.height()),
            })
        };
        let Some(from) = rect(&current) else {
            return;
        };
        let others: Vec<(TerminalPage, domain::layout::Rect)> = self
            .pages()
            .into_iter()
            .filter(|p| *p != current)
            .filter_map(|p| rect(&p).map(|r| (p, r)))
            .collect();
        let rects: Vec<_> = others.iter().map(|(_, r)| *r).collect();
        if let Some(i) = domain::layout::neighbor(from, &rects, dir) {
            others[i].0.grab_focus();
        }
    }

    /// Bir oturum odak aldı (`TerminalPage` bildirir).
    pub fn set_focused(&self, page: &TerminalPage) {
        let changed = self.imp().focused.borrow().upgrade().as_ref() != Some(page);
        self.imp().focused.replace(page.downgrade());
        if changed {
            self.changed();
        } else {
            self.update_focus_marks();
        }
    }

    fn changed(&self) {
        self.update_focus_marks();
        self.emit_by_name::<()>("changed", &[]);
    }

    /// `old` ağaçta nerede duruyorsa yerine `new` konur.
    fn replace(&self, old: &gtk::Widget, new: &gtk::Widget) {
        let Some(parent) = old.parent() else {
            return;
        };
        if let Ok(paned) = parent.clone().downcast::<gtk::Paned>() {
            if paned.start_child().as_ref() == Some(old) {
                paned.set_start_child(Some(new));
            } else {
                paned.set_end_child(Some(new));
            }
        } else if parent == *self.upcast_ref::<gtk::Widget>() {
            self.set_child(Some(new));
        }
    }

    fn update_focus_marks(&self) {
        let pages = self.pages();
        // Bölme kalmadıysa yayın kendiliğinden kapanır.
        if pages.len() < 2 {
            self.imp().broadcast.set(false);
        }
        let broadcast = self.is_broadcasting();
        let focused = self.focused();
        if pages.len() > 1 {
            self.add_css_class("is-split");
        } else {
            self.remove_css_class("is-split");
        }
        for page in &pages {
            if broadcast {
                page.add_css_class(BROADCAST_CLASS);
            } else {
                page.remove_css_class(BROADCAST_CLASS);
            }
            page.set_header_visible(pages.len() > 1);
            if pages.len() > 1 {
                page.add_css_class(SPLIT_CLASS);
            } else {
                page.remove_css_class(SPLIT_CLASS);
            }
            page.set_broadcast_badge(broadcast);
            if pages.len() > 1 && Some(page) == focused.as_ref() {
                page.add_css_class(FOCUSED_CLASS);
            } else {
                page.remove_css_class(FOCUSED_CLASS);
            }
        }
    }
}

/// Bölme, kullanıcı tutamacı sürükleyene kadar ortada kalır: pencere
/// açılırken ve boyutu değişirken de. (`Paned` kendi başına çocukların
/// doğal genişliğine göre böler.)
fn keep_centered(paned: &gtk::Paned) {
    let moved = Rc::new(Cell::new(false));
    paned.connect_max_position_notify(glib::clone!(
        #[strong]
        moved,
        move |paned| {
            // `max_position` öbür bölmenin en küçük boyutu düşülmüş sınırdır:
            // orta, iki sınırın ortasıdır.
            let (min, max) = (paned.min_position(), paned.max_position());
            if !moved.get() && max > min {
                paned.set_position((min + max) / 2);
            }
        }
    ));
    // Tutamaca basıldı mı? Hareketi `Paned` kendisi yapar; burada yalnızca
    // gözlenir (hareket sahiplenilmez).
    let drag = gtk::GestureDrag::new();
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    drag.connect_drag_begin(glib::clone!(
        #[weak]
        paned,
        move |_, x, y| {
            let at = match paned.orientation() {
                gtk::Orientation::Horizontal => x,
                _ => y,
            };
            if (at - f64::from(paned.position())).abs() <= 12.0 {
                moved.set(true);
            }
        }
    ));
    paned.add_controller(drag);
}

/// Odak `part`ın içindeyse bırakılır. Odaktaki widget ağaçtan çıkarılırsa
/// `Paned` son odağını bulamaz ve GTK uyarı verir.
fn release_focus(part: &gtk::Widget) {
    let Some(root) = part.root() else {
        return;
    };
    if root
        .focus()
        .is_some_and(|f| f == *part || f.is_ancestor(part))
    {
        root.set_focus(None::<&gtk::Widget>);
    }
}

fn collect(widget: &gtk::Widget, out: &mut Vec<TerminalPage>) {
    if let Some(page) = widget.downcast_ref::<TerminalPage>() {
        out.push(page.clone());
    } else if let Some(paned) = widget.downcast_ref::<gtk::Paned>() {
        for child in [paned.start_child(), paned.end_child()]
            .into_iter()
            .flatten()
        {
            collect(&child, out);
        }
    }
}

thread_local! {
    /// Açık sekme grupları ("tüm sekmelere yaz" için).
    static GROUPS: RefCell<Vec<glib::WeakRef<SessionGroup>>> = const { RefCell::new(Vec::new()) };
    /// Tüm sekmelere yayın açık mı (ADR 0015 eki).
    static ALL: Cell<bool> = const { Cell::new(false) };
}

/// Açık sekme grupları.
pub fn all_groups() -> Vec<SessionGroup> {
    GROUPS.with(|g| {
        g.borrow()
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect()
    })
}

pub fn broadcast_all() -> bool {
    ALL.with(Cell::get)
}

/// Tüm sekmelere yayını açar/kapatır; çerçeveler her sekmede güncellenir.
pub fn set_broadcast_all(on: bool) {
    if ALL.with(|a| a.replace(on)) != on {
        for group in all_groups() {
            group.changed();
        }
    }
}

/// Ağaçtaki bölmeleri birbirinden ayırır (oturumlar yeniden yerleştirilecek).
fn detach(widget: &gtk::Widget) {
    if let Some(paned) = widget.downcast_ref::<gtk::Paned>() {
        let children = [paned.start_child(), paned.end_child()];
        paned.set_start_child(None::<&gtk::Widget>);
        paned.set_end_child(None::<&gtk::Widget>);
        for child in children.into_iter().flatten() {
            detach(&child);
        }
    }
}

fn first_page(widget: &gtk::Widget) -> Option<TerminalPage> {
    let mut out = Vec::new();
    collect(widget, &mut out);
    out.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::Edge;

    #[test]
    fn nearest_edge() {
        assert_eq!(Edge::nearest(10.0, 50.0, 100.0, 100.0), Edge::Left);
        assert_eq!(Edge::nearest(90.0, 50.0, 100.0, 100.0), Edge::Right);
        assert_eq!(Edge::nearest(50.0, 5.0, 100.0, 100.0), Edge::Top);
        assert_eq!(Edge::nearest(50.0, 95.0, 100.0, 100.0), Edge::Bottom);
        // Geniş bölmede oranlar karşılaştırılır, piksel değil.
        assert_eq!(Edge::nearest(150.0, 90.0, 1000.0, 100.0), Edge::Bottom);
        assert_eq!(Edge::nearest(100.0, 60.0, 1000.0, 100.0), Edge::Left);
    }
}
