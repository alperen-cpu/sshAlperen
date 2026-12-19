//! Liste görünümünün sütun yerleşimi: tuvaldeki CSS grid'in karşılığı
//! (`40px 44px 1.3fr 1.6fr 1fr 110px 92px`). Başlık satırı ve host satırları
//! aynı yerleşimi kullandığı için sütunlar alt alta hizalı durur.
//!
//! Çocuklar sırayla sütunlara yerleşir. Görünmeyen çocuğun sütunu yer
//! kaplamaz (seçim kipi kapalıyken onay kutusu sütunu). Şablonu yoktur:
//! yalnızca bir `LayoutManager`.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

/// Bir sütunun genişliği.
#[derive(Debug, Clone, Copy)]
pub enum Col {
    /// Sabit piksel.
    Px(i32),
    /// Kalan genişlikten pay (CSS `fr`).
    Fr(f64),
}

/// Host listesinin sütunları: onay, avatar, ad, adres, etiketler, son
/// bağlantı, düğmeler.
pub const HOST_COLUMNS: [Col; 7] = [
    Col::Px(40),
    Col::Px(44),
    Col::Fr(1.3),
    Col::Fr(1.6),
    Col::Fr(1.0),
    Col::Px(110),
    Col::Px(92),
];

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct ColumnsLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for ColumnsLayout {
        const NAME: &'static str = "SshAlperenColumnsLayout";
        type Type = super::ColumnsLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for ColumnsLayout {}

    impl LayoutManagerImpl for ColumnsLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            _for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let mut min = 0;
            let mut nat = 0;
            for (child, col) in children(widget) {
                let (cmin, cnat, _, _) = child.measure(orientation, -1);
                match orientation {
                    gtk::Orientation::Horizontal => {
                        let fixed = match col {
                            Col::Px(px) => px,
                            Col::Fr(_) => cmin,
                        };
                        min += fixed;
                        nat += fixed;
                    }
                    _ => {
                        min = min.max(cmin);
                        nat = nat.max(cnat);
                    }
                }
            }
            (min, nat, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let cols: Vec<(gtk::Widget, Col)> = children(widget).collect();
            let fixed: i32 = cols
                .iter()
                .map(|(_, c)| match c {
                    Col::Px(px) => *px,
                    Col::Fr(_) => 0,
                })
                .sum();
            let total_fr: f64 = cols
                .iter()
                .map(|(_, c)| match c {
                    Col::Fr(fr) => *fr,
                    Col::Px(_) => 0.0,
                })
                .sum();
            let free = f64::from((width - fixed).max(0));
            let mut x = 0;
            for (child, col) in cols {
                let w = match col {
                    Col::Px(px) => px,
                    Col::Fr(fr) if total_fr > 0.0 => (free * fr / total_fr).round() as i32,
                    Col::Fr(_) => 0,
                };
                // Gizli esnek sütun (ör. etiketsiz satırda etiketler) yerini
                // korur: yoksa sonraki sütunlar başlıkla hizasız kayar.
                if child.is_visible() {
                    child.size_allocate(&gtk::Allocation::new(x, 0, w, height), -1);
                }
                x += w;
            }
        }
    }

    /// Yer kaplayan çocuklar ve sütunları (çocuk sırası = sütun sırası):
    /// gizli sabit sütun (seçim kutusu) kapanır, gizli esnek sütun boş kalır.
    fn children(widget: &gtk::Widget) -> impl Iterator<Item = (gtk::Widget, Col)> + use<> {
        let mut out = Vec::new();
        let mut child = widget.first_child();
        let mut index = 0;
        while let Some(c) = child {
            if let Some(col) = HOST_COLUMNS.get(index)
                && (c.is_visible() || matches!(col, Col::Fr(_)))
            {
                out.push((c.clone(), *col));
            }
            index += 1;
            child = c.next_sibling();
        }
        out.into_iter()
    }
}

glib::wrapper! {
    pub struct ColumnsLayout(ObjectSubclass<imp::ColumnsLayout>)
        @extends gtk::LayoutManager;
}

impl Default for ColumnsLayout {
    fn default() -> Self {
        glib::Object::new()
    }
}
