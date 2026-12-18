//! Terminal renk paleti. Tuvaldeki gibi terminal her zaman koyudur (uygulama
//! açık temadayken de): GitHub koyu temasına yakın renkler.

use gtk::gdk;
use vte4::prelude::*;

/// 16 renk: siyah, kırmızı, yeşil, sarı, mavi, mor, camgöbeği, beyaz ve
/// parlak hâlleri.
const PALETTE: [&str; 16] = [
    "#484f58", "#ff7b72", "#3fb950", "#d29922", "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
    "#6e7681", "#ffa198", "#56d364", "#e3b341", "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
];

/// Ön ve arka plan (style.css'te bölme zemini de bununla aynı).
const FOREGROUND: &str = "#c9d1d9";
const BACKGROUND: &str = "#0d1117";

/// Paleti uygular.
pub fn apply(term: &vte4::Terminal) {
    let rgba = |s: &str| gdk::RGBA::parse(s).unwrap_or(gdk::RGBA::BLACK);
    let palette: Vec<gdk::RGBA> = PALETTE.iter().map(|c| rgba(c)).collect();
    let palette_refs: Vec<&gdk::RGBA> = palette.iter().collect();
    term.set_colors(
        Some(&rgba(FOREGROUND)),
        Some(&rgba(BACKGROUND)),
        &palette_refs,
    );
    term.set_color_cursor(Some(&rgba(FOREGROUND)));
    term.set_color_cursor_foreground(Some(&rgba(BACKGROUND)));
}
