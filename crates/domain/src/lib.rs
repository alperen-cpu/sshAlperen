//! Uygulamanın saf alan modeli.
//!
//! Bu crate'in kuralları (bkz. `docs/ARCHITECTURE.md`):
//! - Dosya, ağ, süreç ya da GTK erişimi yoktur; her şey birim testle doğrulanabilir.
//! - Dışarıdan gelen her metin (config, arama kutusu) burada doğrulanmış tiplere
//!   dönüşür. Geçersiz bir değer bu tiplerle temsil edilemez.
//! - Çalıştırılacak komut satırları yalnızca [`session::SessionSpec::command`]
//!   ile üretilir; başka hiçbir yerde argv birleştirilmez.

#![forbid(unsafe_code)]

pub mod browse;
pub mod host;
pub mod library;
pub mod os;
pub mod session;
pub mod settings;
pub mod validate;

pub use browse::{GroupSummary, HostFilter, Listing, arrange};
pub use host::HostEntry;
pub use library::{
    Connection, DraftField, GroupName, HostDraft, HostItem, HostKey, HostLabel, HostLibrary,
    HostMeta, SavedHost, SavedId, TagName, format_tags, parse_tags,
};
pub use os::OsKind;
pub use session::{
    CommandLine, ControlSocket, Destination, ExitStatus, InvalidTransition, JumpHosts, Programs,
    SessionEvent, SessionSpec, SessionState,
};
pub use settings::Settings;
pub use validate::{HostAlias, Hostname, IdentityFile, Port, Username, ValidationError};
