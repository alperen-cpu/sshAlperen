//! sshAlperen giriş noktası.
//!
//! Katmanlar (bkz. `docs/ARCHITECTURE.md`):
//! `domain` (saf model) ← `ssh-config`, `store` (adaptörler) ← bu crate (arayüz).
//! Bu crate iş kuralı içermez: kararlar `domain`de, IO adaptörlerde verilir.

mod actions;
mod ai_bridge;
mod application;
mod askpass_helper;
mod context;
mod devtools;
mod model;
mod perf;
mod ui;

use std::io::IsTerminal;

use gtk::{gio, glib};
use tracing_subscriber::EnvFilter;

/// Debug derlemesi mi? Geliştirme sürümü, günlük kullanılan sürümle yan yana
/// çalışabilsin diye ayrı bir uygulama kimliği ve görünüm alır.
pub const DEVEL: bool = cfg!(debug_assertions);

/// Uygulama kimliği. Uygulama tek örnek çalıştığı için geliştirme sürümünün
/// kimliği farklıdır; aksi halde `make run` yeni sürümü açmak yerine açık olan
/// günlük sürümü öne getirirdi.
pub const APP_ID: &str = if DEVEL {
    "io.github.alperen_cpu.SshAlperen.Devel"
} else {
    "io.github.alperen_cpu.SshAlperen"
};

/// GResource öneki (`resources/resources.gresource.xml` ile aynı). Kimlikten
/// bağımsız sabittir; libadwaita `style.css`i buradan yükler.
pub const RESOURCE_BASE: &str = "/io/github/alperen_cpu/SshAlperen";

fn main() -> std::process::ExitCode {
    // `ssh` parola soracakken uygulamayı askpass yardımcısı olarak çalıştırır
    // (ADR 0008): GTK ve günlük başlatılmadan cevaplanır.
    if askpass_helper::requested() {
        return askpass_helper::run();
    }
    // Yapay zekâ aracının başlattığı MCP köprüsü (ADR 0029).
    if ai_bridge::requested() {
        return ai_bridge::run();
    }
    run_app().into()
}

fn run_app() -> glib::ExitCode {
    choose_renderer();
    init_logging();
    if let Err(e) = gio::resources_register_include!("sshalperen.gresource") {
        tracing::error!("arayüz kaynakları yüklenemedi: {e}");
        return glib::ExitCode::FAILURE;
    }
    let code = application::run();
    if let Some(program) = application::restart_program() {
        // Güncellenmiş program aynı yolda; bu süreç onunla değiştirilir.
        use std::os::unix::process::CommandExt;
        let error = std::process::Command::new(program).exec();
        tracing::error!("yeniden başlatılamadı: {error}");
    }
    code
}

/// GTK'nın varsayılan Vulkan çizicisi terminalde takılmaya yol açıyor;
/// OpenGL (`gl`) kullanılır (ADR 0013). Kullanıcı `GSK_RENDERER` verdiyse
/// ona dokunulmaz.
fn choose_renderer() {
    if std::env::var_os("GSK_RENDERER").is_none() {
        // SAFETY: GTK başlatılmadan, süreçte başka iş parçacığı yokken
        // çağrılır; ortamı eşzamanlı okuyan kimse yoktur.
        unsafe { std::env::set_var("GSK_RENDERER", "gl") };
    }
}

/// Günlükler stderr'e gider; düzey `SSHALPEREN_LOG` ile seçilir (ör. `debug`).
/// Kural: terminal içeriği, parola ya da anahtar asla günlüğe yazılmaz.
fn init_logging() {
    let filter =
        EnvFilter::try_from_env("SSHALPEREN_LOG").unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
}
