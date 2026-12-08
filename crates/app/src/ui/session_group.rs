//! Bir sekmenin içeriği: bölünmüş ekran. Bir ya da daha çok oturum
//! (`TerminalPage`), iç içe `gtk::Paned`lerle yan yana ve alt alta dizilir.
//!
//! Ağaç: kök tek bir oturum ya da bir `Paned`dır; her `Paned`in iki çocuğu
//! vardır (oturum ya da yine `Paned`). Bölme, odaktaki oturumun yerine o
//! oturumu ve yenisini taşıyan bir `Paned` koyar; kapatma, `Paned`in yerine
//! kalan çocuğu koyar. Düzende yapı yalnızca koddadır (şablonu yoktur);
//! oturumlar `TerminalPage` gibi koddan kurulur.
//!
//! Odaktaki oturum (son tıklanan/yazılan) izlenir: bölme ve kapatma ona
//! uygulanır, sekme başlığı ve simgesi ondan gelir. Bölme sayısı ya da odak
//! değişince `changed` sinyali gider.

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

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct SessionGroup {
        pub focused: RefCell<glib::WeakRef<TerminalPage>>,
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
        group.track(first);
        group.set_child(Some(first));
        group.imp().focused.replace(first.downgrade());
        group
    }

    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("changed", false, glib::closure_local!(move |g: &Self| f(g)))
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
        let Some(target) = self.focused() else {
            self.set_child(Some(page));
            self.track(page);
            self.set_focused(page);
            return;
        };
        let paned = gtk::Paned::builder()
            .orientation(orientation)
            .wide_handle(true)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();
        keep_centered(&paned);
        self.replace(target.upcast_ref(), paned.upcast_ref());
        paned.set_start_child(Some(&target));
        paned.set_end_child(Some(page));
        self.track(page);
        self.set_focused(page);
        page.grab_focus();
    }

    /// Oturumu çıkarır; yerini kardeşi alır. Grup boşaldıysa `true`.
    pub fn remove(&self, page: &TerminalPage) -> bool {
        let Some(parent) = page.parent() else {
            return self.pages().is_empty();
        };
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
                    if self.is_visible() && self.is_mapped() {
                        next.grab_focus();
                    }
                }
            }
        } else if parent == *self.upcast_ref::<gtk::Widget>() {
            self.set_child(None::<&gtk::Widget>);
        }
        let empty = self.pages().is_empty();
        self.update_focus_marks();
        self.emit_by_name::<()>("changed", &[]);
        empty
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

    /// Odağa giren oturum, odaktaki oturum olur.
    fn track(&self, page: &TerminalPage) {
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to = group)]
            self,
            #[weak]
            page,
            move |_| group.set_focused(&page)
        ));
        page.add_controller(focus);
    }

    fn set_focused(&self, page: &TerminalPage) {
        let changed = self.imp().focused.borrow().upgrade().as_ref() != Some(page);
        self.imp().focused.replace(page.downgrade());
        self.update_focus_marks();
        if changed {
            self.emit_by_name::<()>("changed", &[]);
        }
    }

    fn update_focus_marks(&self) {
        let pages = self.pages();
        let focused = self.focused();
        for page in &pages {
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

fn first_page(widget: &gtk::Widget) -> Option<TerminalPage> {
    let mut out = Vec::new();
    collect(widget, &mut out);
    out.into_iter().next()
}
