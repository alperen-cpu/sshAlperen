//! Uygulama nesnesi: kısayolların kaydı ve pencerenin oluşturulması.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use domain::settings::ColorScheme;
use gtk::{gio, glib};

use crate::context::AppContext;
use crate::ui::Window;
use crate::{APP_ID, DEVEL, RESOURCE_BASE, actions};

/// Güncellemeden sonra "Yeniden başlat": uygulama kapanınca bu program
/// yeniden çalıştırılır (`main`).
static RESTART: OnceLock<PathBuf> = OnceLock::new();

pub fn request_restart(program: PathBuf) {
    let _ = RESTART.set(program);
}

pub fn restart_program() -> Option<&'static PathBuf> {
    RESTART.get()
}

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .resource_base_path(RESOURCE_BASE)
        .flags(if crate::devtools::screenshot_requested() {
            // Açık bir geliştirme sürümü varsa ona devretme; ayrı örnek çalış.
            gio::ApplicationFlags::NON_UNIQUE
        } else {
            gio::ApplicationFlags::empty()
        })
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
        let settings = ctx.settings.clone();
        apply_color_scheme(settings.get().appearance.color_scheme);
        settings.connect_changed(|s| apply_color_scheme(s.get().appearance.color_scheme));
        // Kapanırken bekleyen kayıtları kaybetme.
        let library = ctx.library.clone();
        let snippets = ctx.snippets.clone();
        let sessions = ctx.sessions.clone();
        let ai = ctx.ai.clone();
        app.connect_shutdown(move |_| {
            settings.flush();
            library.flush();
            snippets.flush();
            sessions.flush();
            ai.close();
            // Paylaşılan ana bağlantılar, geçici anahtarlar ve soketler.
            crate::model::connection_share::close_all();
            store::runtime::cleanup();
        });
        // Saklama süresi dolan oturum kayıtları (ADR 0024); ayar kapalıysa da
        // eskiden kalanlar temizlenir.
        let keep_days = ctx.settings.get().session_log.keep_days;
        glib::idle_add_local_once(move || match store::session_logs::prune(keep_days) {
            Ok(0) => {}
            Ok(n) => tracing::info!(silinen = n, "eski oturum kayıtları silindi"),
            Err(e) => tracing::warn!("oturum kayıtları temizlenemedi: {e}"),
        });
        let window = Window::new(app, ctx);
        if DEVEL {
            // libadwaita'nın çizgili başlık çubuğu: geliştirme sürümü olduğu belli olsun.
            window.add_css_class("devel");
            window.set_title(Some("sshAlperen (geliştirme)"));
        }
        window.present();
        if DEVEL {
            crate::devtools::schedule_screenshot(&window);
            crate::devtools::load_hidden_templates();
            crate::perf::schedule(&window);
        }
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
