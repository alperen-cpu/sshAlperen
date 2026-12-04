//! Terminal renk paleti; sistemin açık/koyu temasını izler.

use gtk::{gdk, glib};
use vte4::prelude::*;

/// GNOME Console'a yakın 16 renk.
const PALETTE: [&str; 16] = [
    "#241f31", "#c01c28", "#2ec27e", "#f5c211", "#1e78e4", "#9841bb", "#0ab9dc", "#c0bfbc",
    "#5e5c64", "#ed333b", "#57e389", "#f8e45c", "#51a1ff", "#c061cb", "#4fd2fd", "#f6f5f4",
];

/// Paleti uygular ve tema değiştikçe günceller.
pub fn follow_style(term: &vte4::Terminal) {
    let style = adw::StyleManager::default();
    set_colors(term, style.is_dark());
    style.connect_dark_notify(glib::clone!(
        #[weak]
        term,
        move |style| set_colors(&term, style.is_dark())
    ));
}

fn set_colors(term: &vte4::Terminal, dark: bool) {
    let rgba = |s: &str| gdk::RGBA::parse(s).unwrap_or(gdk::RGBA::BLACK);
    let palette: Vec<gdk::RGBA> = PALETTE.iter().map(|c| rgba(c)).collect();
    let palette_refs: Vec<&gdk::RGBA> = palette.iter().collect();
    // Ön/arka plan uygulama paletinden (style.css: --ls-fg, --ls-surface).
    let (fg, bg) = if dark {
        ("#e8eaed", "#171a21")
    } else {
        ("#15181e", "#ffffff")
    };
    term.set_colors(Some(&rgba(fg)), Some(&rgba(bg)), &palette_refs);
}
