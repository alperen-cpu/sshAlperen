//! Uygulamanın kendi verileri (`~/.config/sshalperen/`).
//!
//! Tüm dosya erişimi [`secure_fs`] üzerinden yapılır:
//! - dizin `0700`, dosyalar `0600`; başka bir kullanıcıya ait ya da başkalarınca
//!   yazılabilir dosyalar reddedilir;
//! - yazma atomiktir (geçici dosya + `fsync` + `rename`), yarım dosya kalmaz;
//! - okunan dosyalara boyut sınırı uygulanır.
//!
//! Parolalar ve özel anahtarlar yalnızca şifreli kasada ([`vault`]) durur
//! (ADR 0007); diğer dosyalarda gizli bilgi yoktur.

#![forbid(unsafe_code)]

pub mod backup;
mod document;
mod error;
pub mod host_transfer;
pub mod install;
pub mod paths;
pub mod runtime;
pub mod secure_fs;
pub mod session_logs;
pub mod sync_file;
pub mod vault;

pub use document::{LibraryStore, SettingsStore, TomlStore, Versioned};
pub use error::StoreError;
