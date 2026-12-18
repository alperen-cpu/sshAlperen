//! Hostlar ekranındaki arama kutusunun yerleşimi: tuvaldeki CSS flex'in
//! karşılığı. Kutu, sağındaki boşlukla kalan yeri paylaşır; yarıdan biraz
//! geniştir (içeriğin payı), en çok `MAX` px olur ve solda durur.
//! Şablonu yoktur: yalnızca tek çocuğu yerleştiren bir `LayoutManager`.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

/// Kutunun en büyük genişliği.
const MAX: i32 = 620;
/// Flex'te kutunun içerik payı (boşluğun payı 0): yarıya eklenen fark.
const CONTENT_SHARE: i32 = 18;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct SearchLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for SearchLayout {
        const NAME: &'static str = "SshAlperenSearchLayout";
        type Type = super::SearchLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for SearchLayout {}

    impl LayoutManagerImpl for SearchLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let Some(child) = widget.first_child() else {
                return (0, 0, -1, -1);
            };
            let (min, nat, _, _) = child.measure(orientation, for_size);
            match orientation {
                // Yatayda doğal genişlik en küçüğü: kalan yeri kutu dağıtır.
                gtk::Orientation::Horizontal => (min, min, -1, -1),
                _ => (min, nat, -1, -1),
            }
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let Some(child) = widget.first_child() else {
                return;
            };
            let (min, _, _, _) = child.measure(gtk::Orientation::Horizontal, height);
            let w = ((width + CONTENT_SHARE) / 2).min(MAX).min(width).max(min);
            child.size_allocate(&gtk::Allocation::new(0, 0, w, height), -1);
        }
    }
}

glib::wrapper! {
    pub struct SearchLayout(ObjectSubclass<imp::SearchLayout>)
        @extends gtk::LayoutManager;
}

impl Default for SearchLayout {
    fn default() -> Self {
        glib::Object::new()
    }
}
