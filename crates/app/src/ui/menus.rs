//! Açılır menülerin ortak görünümü (tuvaldeki `.mn` / `.mi`): oksuz kart,
//! satır başında simge karakteri, isteğe bağlı kalın ilk satır ve kırmızı
//! son satır.
//!
//! Hangi vurgunun uygulanacağı menü modelinin kendisinde durur (ilk öğedeki
//! `ls-classes` niteliği); böylece aynı model ⋯ düğmesinde de sağ tıkta da
//! aynı görünür.

use gtk::prelude::*;
use gtk::{gio, glib};

/// İlk satır kalın (ör. "▶ Bağlan").
pub const BOLD_FIRST: &str = "bold-first";
/// İlk satır önerilen eylem: kalın, yeşil zeminli (ör. "→ Karşı panele kopyala").
pub const PRIMARY_FIRST: &str = "primary-first";
/// Son satır yıkıcı, kırmızı (ör. "✕ Sil…").
pub const DANGER_LAST: &str = "danger-last";

const ATTRIBUTE: &str = "ls-classes";
const KNOWN: [&str; 3] = [BOLD_FIRST, PRIMARY_FIRST, DANGER_LAST];

/// Tuvaldeki gibi simge karakteri ve ardından ~10 px boşluk.
pub fn label(glyph: &str, text: &str) -> String {
    format!("{glyph}\u{2002}\u{2009}{text}")
}

/// Menünün açıldığında alacağı vurguları modele yazar.
pub fn tag(menu: &gio::Menu, classes: &[&str]) {
    if menu.n_items() == 0 {
        return;
    }
    let item = gio::MenuItem::from_model(menu, 0);
    item.set_attribute_value(ATTRIBUTE, Some(&classes.join(" ").to_variant()));
    menu.remove(0);
    menu.insert_item(0, &item);
}

/// Açılır pencereye ortak görünümü ve modeldeki vurguları uygular.
pub fn style_popover(popover: &impl IsA<gtk::Popover>, model: Option<&gio::MenuModel>) {
    let popover = popover.as_ref();
    popover.set_has_arrow(false);
    popover.add_css_class("ls-menu");
    for class in KNOWN {
        popover.remove_css_class(class);
    }
    let classes = model
        .filter(|m| m.n_items() > 0)
        .and_then(|m| m.item_attribute_value(0, ATTRIBUTE, Some(glib::VariantTy::STRING)))
        .and_then(|v| v.get::<String>())
        .unwrap_or_default();
    for class in classes.split_whitespace() {
        if KNOWN.contains(&class) {
            popover.add_css_class(class);
        }
    }
}

/// ⋯ düğmesinin (yeni kurulan) menüsüne `style_popover`.
pub fn style_button(button: &gtk::MenuButton) {
    if let Some(popover) = button.popover() {
        style_popover(&popover, button.menu_model().as_ref());
    }
}
