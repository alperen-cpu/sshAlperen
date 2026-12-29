//! Uygulamanın saf alan modeli.
//!
//! Bu crate'in kuralları (bkz. `docs/ARCHITECTURE.md`):
//! - Dosya, ağ, süreç ya da GTK erişimi yoktur; her şey birim testle doğrulanabilir.
//! - Dışarıdan gelen her metin (config, arama kutusu) burada doğrulanmış tiplere
//!   dönüşür. Geçersiz bir değer bu tiplerle temsil edilemez.
//! - Çalıştırılacak komut satırları yalnızca [`session::SessionSpec::command`]
//!   ile üretilir; başka hiçbir yerde argv birleştirilmez.

#![forbid(unsafe_code)]

pub mod ai;
pub mod ai_files;
pub mod ai_root;
pub mod askpass;
pub mod authorized_keys;
pub mod browse;
pub mod danger;
pub mod forward;
pub mod gdrive;
pub mod host;
pub mod host_transfer;
pub mod ids;
pub mod key_adoption;
pub mod keygen;
pub mod layout;
pub mod library;
pub mod mcp;
pub mod name_filter;
pub mod os;
pub mod paste;
pub mod permissions;
pub mod reach;
pub mod restore;
pub mod session;
pub mod session_log;
pub mod settings;
pub mod sftp;
pub mod snippet;
pub mod snippet_presets;
pub mod sync;
pub mod terminal_links;
pub mod terminal_search;
pub mod update;
pub mod validate;
pub mod vault;

pub use browse::{GroupSummary, HostFilter, Listing, arrange};
pub use host::HostEntry;
pub use library::{
    Connection, DraftField, GroupName, HostDraft, HostItem, HostKey, HostLabel, HostLibrary,
    HostMeta, SavedHost, SavedId, TagName, format_tags, parse_tags,
};
pub use os::OsKind;
pub use reach::{ProbeTarget, Reachability};
pub use restore::{OpenSessions, PaneRef};
pub use session::{
    CommandLine, Control, Destination, ExitStatus, InvalidTransition, JumpHosts, Programs,
    ResolvedTarget, RuntimePath, SessionEvent, SessionSpec, SessionState,
};
pub use settings::Settings;
pub use snippet::{Snippet, SnippetDraft, SnippetLibrary};
pub use validate::{HostAlias, Hostname, IdentityFile, Port, Username, ValidationError};
pub use vault::{Credential, KeyId, Secret, VaultData, VaultKey};
