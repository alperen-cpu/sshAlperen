//! Arayüzün paylaştığı durum: birden fazla ekranın kullandığı GObject
//! modelleri ve servisler. Widget içermez; `ui` buna bağlıdır, tersi değil.

pub mod ai_exec;
pub mod ai_service;
pub mod ai_transfer;
pub mod askpass;
pub mod connection_share;
pub mod files;
pub mod gdrive;
mod host_object;
mod hosts_service;
pub mod key_install;
mod keyring;
mod library_service;
pub mod local_edit;
pub mod os_probe;
mod persisted;
mod reach_service;
pub mod remote;
mod session_request;
mod sessions_service;
mod settings_service;
pub mod sftp;
mod signals;
mod snippet_service;
pub mod ssh_keys;
pub mod sync_service;
pub mod updates;
mod vault_service;

pub use ai_service::AiService;
pub use host_object::HostObject;
pub use hosts_service::HostsService;
pub use library_service::LibraryService;
pub use reach_service::ReachService;
pub use session_request::SessionRequest;
pub use sessions_service::SessionsService;
pub use settings_service::SettingsService;
pub use snippet_service::SnippetService;
pub use sync_service::SyncService;
pub use vault_service::VaultService;

/// GLib'in varsayılan ana bağlamını kullanan testler aynı anda koşamaz
/// (`timeout_add_local` bağlamı sahiplenir); bu kilitle sırayla koşarlar.
#[cfg(test)]
pub(crate) static MAIN_CONTEXT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
