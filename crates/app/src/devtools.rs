//! Yalnızca geliştirme sürümünde çalışan yardımcılar.
//!
//! `SSHALPEREN_SCREENSHOT=<yol.png>`: pencere çizildikten kısa süre sonra
//! görüntüsünü PNG olarak kaydeder ve uygulamayı kapatır. Arayüz
//! değişikliklerini ekran başında olmadan görmek için (`make screenshot`).
//! Pencere içeriğini GTK'nın kendi çiziminden alır; ekranın geri kalanını
//! görmez. `SSHALPEREN_SCREENSHOT_ACTIONS=local-tab,search`: görüntüden önce
//! bu pencere eylemlerini sırayla çalıştırır.

use std::time::Duration;

use gtk::prelude::*;
use gtk::{glib, graphene};

/// Ekran görüntüsü istendi mi (yalnızca geliştirme sürümünde)?
pub fn screenshot_requested() -> bool {
    crate::DEVEL && std::env::var_os("SSHALPEREN_SCREENSHOT").is_some()
}

/// Ortam değişkeni verilmişse ekran görüntüsünü planlar.
pub fn schedule_screenshot(window: &impl IsA<gtk::Window>) {
    let Some(path) = std::env::var_os("SSHALPEREN_SCREENSHOT") else {
        return;
    };
    let window = window.as_ref().clone();
    let actions = std::env::var("SSHALPEREN_SCREENSHOT_ACTIONS").unwrap_or_default();
    for action in actions.split(',').map(str::trim).filter(|a| !a.is_empty()) {
        if let Err(e) = window.activate_action(&format!("win.{action}"), None) {
            tracing::warn!("eylem çalıştırılamadı: {action}: {e}");
        }
    }
    // Yerleşim ve ilk çizim bitsin.
    glib::timeout_add_local_once(Duration::from_millis(1500), move || {
        match render(&window) {
            Some(texture) => match texture.save_to_png(&path) {
                Ok(()) => tracing::info!("ekran görüntüsü kaydedildi: {}", path.display()),
                Err(e) => tracing::warn!("ekran görüntüsü kaydedilemedi: {e}"),
            },
            None => tracing::warn!("ekran görüntüsü alınamadı"),
        }
        if let Some(app) = window.application() {
            app.quit();
        }
    });
}

fn render(window: &gtk::Window) -> Option<gtk::gdk::Texture> {
    let (w, h) = (window.width(), window.height());
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
    let node = snapshot.to_node()?;
    let renderer = window.renderer()?;
    let bounds = graphene::Rect::new(0.0, 0.0, w as f32, h as f32);
    Some(renderer.render_texture(&node, Some(&bounds)))
}
