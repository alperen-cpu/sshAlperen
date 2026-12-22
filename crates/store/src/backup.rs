//! Genel yedek (ADR 0018 eki): hostlar, parçacıklar ve kasa tek dosyada.
//!
//! İçerik eşitlemenin anlık görüntüsüdür (`domain::sync::Snapshot`); geri
//! yüklerken `domain::sync::apply` ile uygulanır, böylece cihaza özgü olanlar
//! (son bağlanma, eşitleme anahtarı, numara tohumları) korunur.
//!
//! Şifreleme kasanınkiyle aynıdır ve kasanın o anki anahtarıyla yapılır
//! (`UnlockedVault::seal_with_password_key`): yedek alırken parola sorulmaz,
//! dosya alındığı andaki ana parolayla açılır.
//! Biçim: `SSHALPB1 | m_kib | t | p | tuz 16 | nonce 24 | şifreli JSON`.
//!
//! Eşitleme açıksa yedekler eşitleme klasöründeki `sshalperen-yedekler`
//! klasörüne alınır; en yeni `KEEP` tanesi tutulur.

use std::path::{Path, PathBuf};

use domain::Secret;
use domain::sync::Snapshot;
use serde::{Deserialize, Serialize};

use crate::secure_fs;
use crate::vault::{UnlockedVault, VaultError, open_sealed};

const MAGIC: &[u8; 8] = b"SSHALPB1";
/// Eşitleme klasöründeki yedek klasörü.
pub const FOLDER_NAME: &str = "sshalperen-yedekler";
const PREFIX: &str = "sshalperen-yedek-";
const SUFFIX: &str = ".bak";
/// Klasörde tutulan yedek sayısı.
pub const KEEP: usize = 10;
/// Okuma sınırı (yüzlerce anahtarla birkaç MB).
pub const MAX_SIZE: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    pub version: u32,
    /// Alındığı an (Unix saniyesi).
    pub created_at: u64,
    /// Alındığı bilgisayarın adı.
    pub computer: String,
    pub snapshot: Snapshot,
}

impl Bundle {
    pub const CURRENT_VERSION: u32 = 1;
}

/// Yedeği kasanın anahtarıyla şifreler.
pub fn seal(vault: &UnlockedVault, bundle: &Bundle) -> Result<Vec<u8>, VaultError> {
    let json = zeroize::Zeroizing::new(
        serde_json::to_vec(bundle).map_err(|e| VaultError::Crypto(e.to_string()))?,
    );
    vault.seal_with_password_key(MAGIC, &json)
}

/// Dosya genel yedek biçiminde mi?
pub fn is_bundle(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Yedeği ana parolayla açar. Yavaştır (Argon2).
pub fn open(bytes: &[u8], password: &Secret) -> Result<Bundle, VaultError> {
    let plain = open_sealed(MAGIC, bytes, password)?;
    let bundle: Bundle =
        serde_json::from_slice(&plain).map_err(|e| VaultError::Corrupt(e.to_string()))?;
    if bundle.version > Bundle::CURRENT_VERSION {
        return Err(VaultError::Corrupt(
            "yedek daha yeni bir sürümle alınmış; uygulamayı güncelle".into(),
        ));
    }
    Ok(bundle)
}

/// Klasördeki bir yedek dosyası.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub path: PathBuf,
    /// Dosya adındaki an, `YYYYMMDD-HHMMSS` (gösterim için).
    pub stamp: String,
}

/// Yedek dosyasının adı; `stamp` yalnızca rakam ve `-` olmalı.
pub fn file_name(stamp: &str) -> Option<String> {
    (!stamp.is_empty()
        && stamp.len() <= 32
        && stamp.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
    .then(|| format!("{PREFIX}{stamp}{SUFFIX}"))
}

pub fn stamp_of(name: &str) -> Option<String> {
    let stamp = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    file_name(stamp).map(|_| stamp.to_string())
}

/// Eşitleme klasörüne yazar ve en yeni `KEEP` tanesi dışındakileri siler.
pub fn write_to_folder(
    sync_folder: &Path,
    stamp: &str,
    bytes: &[u8],
) -> Result<PathBuf, VaultError> {
    let dir = sync_folder.join(FOLDER_NAME);
    std::fs::create_dir_all(&dir).map_err(|e| crate::StoreError::io(&dir, e))?;
    let name = file_name(stamp).ok_or_else(|| VaultError::Corrupt("geçersiz yedek adı".into()))?;
    let path = dir.join(name);
    secure_fs::write_shared(&path, bytes)?;
    for old in list(sync_folder).into_iter().skip(KEEP) {
        let _ = secure_fs::remove_private(&old.path);
    }
    Ok(path)
}

/// Eşitleme klasöründeki yedekler, en yeni önce.
pub fn list(sync_folder: &Path) -> Vec<Stored> {
    let dir = sync_folder.join(FOLDER_NAME);
    let mut out: Vec<Stored> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            stamp_of(&name).map(|stamp| Stored {
                path: e.path(),
                stamp,
            })
        })
        .collect();
    out.sort_by(|a, b| b.stamp.cmp(&a.stamp));
    out
}

/// Bir yedek dosyasını okur (izin denetimi yok: bulut klasörü; bütünlüğü
/// şifreleme doğrular).
pub fn read(path: &Path) -> Result<Vec<u8>, VaultError> {
    secure_fs::read_shared_bytes(path, MAX_SIZE)?
        .ok_or_else(|| VaultError::Corrupt("yedek dosyası yok".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{KdfParams, VaultFile};

    fn fast_vault(dir: &Path) -> UnlockedVault {
        VaultFile::at(dir.join("vault.bin"))
            .with_params(KdfParams {
                m_kib: 8 * 1024,
                t: 1,
                p: 1,
            })
            .create(&Secret::new("ana-parola-123"))
            .unwrap()
    }

    #[test]
    fn bundle_opens_only_with_the_master_password() {
        let dir = tempfile::tempdir().unwrap();
        let vault = fast_vault(dir.path());
        let bundle = Bundle {
            version: Bundle::CURRENT_VERSION,
            created_at: 7,
            computer: "laptop".into(),
            snapshot: [(
                "cred:s:1".to_string(),
                "{\"parola\":\"gizli-deger\"}".to_string(),
            )]
            .into_iter()
            .collect(),
        };
        let bytes = seal(&vault, &bundle).unwrap();
        assert!(is_bundle(&bytes));
        assert!(!bytes.windows(11).any(|w| w == b"gizli-deger"));
        assert_eq!(
            open(&bytes, &Secret::new("ana-parola-123")).unwrap(),
            bundle
        );
        assert!(matches!(
            open(&bytes, &Secret::new("yanlis-parola")),
            Err(VaultError::WrongPassword)
        ));
    }

    #[test]
    fn folder_keeps_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..(KEEP + 3) {
            write_to_folder(dir.path(), &format!("20261222-1400{i:02}"), b"x").unwrap();
        }
        let stored = list(dir.path());
        assert_eq!(stored.len(), KEEP);
        assert_eq!(stored[0].stamp, format!("20261222-1400{:02}", KEEP + 2));
        assert!(file_name("../x").is_none());
    }
}
