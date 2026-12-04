//! sshAlperen giriş noktası.
//!
//! Katmanlar (bkz. `docs/ARCHITECTURE.md`):
//! `domain` (saf model) ← `ssh-config`, `store` (adaptörler) ← bu crate (arayüz).
//! Bu crate iş kuralı içermez: kararlar `domain`de, IO adaptörlerde verilir.

mod actions;
mod application;
mod context;
mod ui;

use std::io::IsTerminal;

use gtk::{gio, glib};
use tracing_subscriber::EnvFilter;

/// Uygulama kimliği. Resource öneki ve ayar yolları bundan türer.
pub const APP_ID: &str = "io.github.alperen_cpu.SshAlperen";

fn main() -> glib::ExitCode {
    init_logging();
    if let Err(e) = gio::resources_register_include!("sshalperen.gresource") {
        tracing::error!("arayüz kaynakları yüklenemedi: {e}");
        return glib::ExitCode::FAILURE;
    }
    application::run()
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
