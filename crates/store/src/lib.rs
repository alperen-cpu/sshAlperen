//! Uygulamanın kendi verileri (`~/.config/sshalperen/`).
//!
//! Tüm dosya erişimi [`secure_fs`] üzerinden yapılır:
//! - dizin `0700`, dosyalar `0600`; başka bir kullanıcıya ait ya da başkalarınca
//!   yazılabilir dosyalar reddedilir;
//! - yazma atomiktir (geçici dosya + `fsync` + `rename`), yarım dosya kalmaz;
//! - okunan dosyalara boyut sınırı uygulanır.
//!
//! Bu crate parola ya da özel anahtar saklamaz (bkz. `docs/adr/0003`).

#![forbid(unsafe_code)]

mod error;
pub mod paths;
pub mod secure_fs;
mod settings;

pub use error::StoreError;
pub use settings::SettingsStore;
