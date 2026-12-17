//! Uzun listeleri partiler halinde kurmak: önce bir parti, kalanı kaydırma
//! sonuna yaklaştıkça. Yüzlerce satır/kartı birden kurmak ve yerleştirmek
//! arayüzü saniyelerce kilitliyordu (275 host).
//!
//! Kullanım: `Batched::new(&scroller)`, sonra her yeniden kurulumda
//! `fill(adet, parti, |i| { ... i. öğeyi ekle ...; true })`. Kapanış `false`
//! dönerse (ör. kap widget gitti) kalan öğeler bırakılır.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

type AddItem = Box<dyn Fn(usize) -> bool>;

struct Pending {
    next: usize,
    len: usize,
    batch: usize,
    add: AddItem,
}

#[derive(Default)]
struct Inner {
    pending: RefCell<Option<Pending>>,
    /// Parti eklemesi sırada mı? Yerleşim bitmeden ikinci parti eklenmez.
    queued: Cell<bool>,
}

#[derive(Clone, Default)]
pub struct Batched(Rc<Inner>);

impl fmt::Debug for Batched {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pending = self.0.pending.borrow();
        f.debug_struct("Batched")
            .field("next", &pending.as_ref().map(|p| p.next))
            .field("len", &pending.as_ref().map(|p| p.len))
            .finish()
    }
}

impl Batched {
    /// `scroller` sonuna yaklaşınca (ya da içerik pencereyi doldurmuyorsa)
    /// sıradaki parti eklenir.
    pub fn new(scroller: &gtk::ScrolledWindow) -> Self {
        let this = Self::default();
        let weak = Rc::downgrade(&this.0);
        let near_end = move |adj: &gtk::Adjustment| {
            let Some(inner) = weak.upgrade() else { return };
            if adj.value() + 2.0 * adj.page_size() < adj.upper()
                || inner.pending.borrow().is_none()
                || inner.queued.replace(true)
            {
                return;
            }
            // Sinyal yerleşim sırasında gelir; ekleme sonraya bırakılır.
            let weak = Rc::downgrade(&inner);
            glib::idle_add_local_once(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.queued.set(false);
                    Batched(inner).add_next();
                }
            });
        };
        let adjustment = scroller.vadjustment();
        adjustment.connect_value_changed(near_end.clone());
        adjustment.connect_changed(near_end);
        this
    }

    /// Önceki listeyi unutur; `len` öğenin ilk partisini hemen ekler.
    pub fn fill(&self, len: usize, batch: usize, add: impl Fn(usize) -> bool + 'static) {
        self.0.pending.replace(Some(Pending {
            next: 0,
            len,
            batch: batch.max(1),
            add: Box::new(add),
        }));
        self.add_next();
    }

    /// Bekleyen öğeleri bırakır (liste kaldırıldı).
    pub fn clear(&self) {
        self.0.pending.replace(None);
    }

    fn add_next(&self) {
        // Ekleme sırasında yeniden girilirse çakışmasın diye dışarı alınır.
        let Some(mut p) = self.0.pending.take() else {
            return;
        };
        let end = (p.next + p.batch).min(p.len);
        for i in p.next..end {
            if !(p.add)(i) {
                return;
            }
        }
        p.next = end;
        if end < p.len && self.0.pending.borrow().is_none() {
            self.0.pending.replace(Some(p));
        }
    }
}
