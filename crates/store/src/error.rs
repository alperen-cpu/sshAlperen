use std::io;
use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("HOME ortam değişkeni tanımlı değil")]
    NoHome,
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path}: güvensiz izinler ({reason})")]
    InsecurePermissions { path: PathBuf, reason: String },
    #[error("{path}: dosya çok büyük ({size} bayt, sınır {limit})")]
    TooLarge {
        path: PathBuf,
        size: u64,
        limit: u64,
    },
    #[error("{path}: okunamadı: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("ayarlar yazılamadı: {0}")]
    Serialize(String),
    #[error(
        "{path}: şema sürümü {found}, bu sürüm en fazla {supported} destekliyor; dosya değiştirilmeyecek"
    )]
    UnsupportedVersion {
        path: PathBuf,
        found: u32,
        supported: u32,
    },
}

impl StoreError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        StoreError::Io {
            path: path.into(),
            source,
        }
    }
}
