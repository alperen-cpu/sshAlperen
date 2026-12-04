//! Arayüzün paylaştığı durum: birden fazla ekranın kullandığı GObject
//! modelleri ve servisler. Widget içermez; `ui` buna bağlıdır, tersi değil.

mod host_object;
mod hosts_service;
mod session_request;
mod settings_service;

pub use host_object::HostObject;
pub use hosts_service::HostsService;
pub use session_request::SessionRequest;
pub use settings_service::SettingsService;
