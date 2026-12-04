//! Uygulama nesnesi: kısayolların kaydı ve pencerenin oluşturulması.

use std::rc::Rc;

use adw::prelude::*;
use domain::settings::ColorScheme;
use gtk::glib;

use crate::context::AppContext;
use crate::ui::Window;
use crate::{APP_ID, DEVEL, RESOURCE_BASE, actions};

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .resource_base_path(RESOURCE_BASE)
        .build();

    for shortcut in actions::SHORTCUTS {
        app.set_accels_for_action(&actions::detailed(shortcut.action), shortcut.accels);
    }

    app.connect_activate(|app| {
        // Uygulama tek örnek çalışır; ikinci açılış mevcut pencereyi öne getirir.
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        let ctx = Rc::new(AppContext::load());
        apply_color_scheme(ctx.settings.appearance.color_scheme);
        let window = Window::new(app, ctx);
        if DEVEL {
            // libadwaita'nın çizgili başlık çubuğu: geliştirme sürümü olduğu belli olsun.
            window.add_css_class("devel");
            window.set_title(Some("sshAlperen (geliştirme)"));
        }
        window.present();
    });

    app.run()
}

fn apply_color_scheme(scheme: ColorScheme) {
    let scheme = match scheme {
        ColorScheme::System => adw::ColorScheme::Default,
        ColorScheme::Light => adw::ColorScheme::ForceLight,
        ColorScheme::Dark => adw::ColorScheme::ForceDark,
    };
    adw::StyleManager::default().set_color_scheme(scheme);
}
