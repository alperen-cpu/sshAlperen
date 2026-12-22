//! Eşitleme klasöründeki şifreli dosyalar (ADR 0027).
//!
//! Kendi kriptomuz yoktur; kasayla aynı ilkeller ([`crate::vault`]):
//! - **Eşitleme anahtarı**: eşitlemeyi ilk açan cihazın ürettiği rastgele 32
//!   bayt. Bu cihazda kasanın içinde durur. Klasörde **zarf** dosyasında ana
//!   paroladan Argon2id ile türetilen anahtarla XChaCha20-Poly1305 ile
//!   şifreli durur; başka cihaz katılırken ana parolayla açar.
//!   Zarf: `SSHALPSK | m_kib | t | p | tuz 16 | nonce 24 | şifreli anahtar`.
//! - **Paket**: her cihazın kendi dosyası (`sshalperen-<cihaz>.sync`),
//!   eşitleme anahtarıyla XChaCha20-Poly1305: `SSHALPSY | nonce 24 | şifreli JSON`.
//!   Başlık ek doğrulanmış veridir. Açık metinde yalnızca biçim adı durur.
//! - **Yerel son durum** (`sync-base.bin`, veri dizininde): son eşitlenen
//!   durum, aynı biçimde eşitleme anahtarıyla şifreli.
//! - **Çakışmalar** (`sync-conflicts.bin`, veri dizininde): yenilen yerel
//!   sürümler, eşitleme anahtarıyla şifreli (`SSHALPSC | nonce 24 | JSON`).

use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use domain::Secret;
use domain::sync::{Conflict, SyncState};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::vault::{KdfParams, VaultError};
use crate::{StoreError, paths, secure_fs};

/// Klasördeki zarf dosyası.
pub const ENVELOPE_NAME: &str = "sshalperen-sync.key";
const PACKAGE_PREFIX: &str = "sshalperen-";
const PACKAGE_SUFFIX: &str = ".sync";
/// Bu cihazın son eşitlenen durumu (veri dizininde).
pub const BASE_NAME: &str = "sync-base.bin";

const ENVELOPE_MAGIC: &[u8; 8] = b"SSHALPSK";
const PACKAGE_MAGIC: &[u8; 8] = b"SSHALPSY";
const CONFLICTS_MAGIC: &[u8; 8] = b"SSHALPSC";
/// Çakışma listesi (veri dizininde).
pub const CONFLICTS_NAME: &str = "sync-conflicts.bin";
/// Saklanan en çok çakışma; fazlası en eskiden atılır.
pub const MAX_CONFLICTS: usize = 200;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;
/// Paket için üst sınır (yüzlerce anahtarla birkaç MB).
pub const MAX_PACKAGE: u64 = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("ana parola yanlış ya da eşitleme anahtarı dosyası değiştirilmiş")]
    WrongPassword,
    #[error("eşitleme klasöründe anahtar dosyası yok")]
    NoEnvelope,
    #[error("eşitleme dosyası açılamadı (başka bir eşitleme anahtarıyla yazılmış ya da bozuk)")]
    WrongKey,
    #[error("eşitleme dosyası bozuk: {0}")]
    Corrupt(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("şifreleme hatası: {0}")]
    Crypto(String),
}

impl From<VaultError> for SyncError {
    fn from(e: VaultError) -> Self {
        match e {
            VaultError::Store(s) => SyncError::Store(s),
            VaultError::WrongPassword | VaultError::WrongCurrentPassword => {
                SyncError::WrongPassword
            }
            other => SyncError::Crypto(other.to_string()),
        }
    }
}

/// Eşitleme anahtarı. Bırakılınca bellekten silinir.
#[derive(Clone)]
pub struct SyncKey(Zeroizing<[u8; KEY_LEN]>);

impl std::fmt::Debug for SyncKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncKey(***)")
    }
}

impl SyncKey {
    pub fn generate() -> Result<Self, SyncError> {
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(key.as_mut()).map_err(|e| SyncError::Crypto(e.to_string()))?;
        Ok(Self(key))
    }

    /// Kasada saklamak için onaltılık metin.
    pub fn to_secret(&self) -> Secret {
        let hex: Zeroizing<String> =
            Zeroizing::new(self.0.iter().map(|b| format!("{b:02x}")).collect());
        Secret::new(hex.as_str())
    }

    pub fn from_secret(secret: &Secret) -> Option<Self> {
        let hex = secret.expose();
        if hex.len() != KEY_LEN * 2 {
            return None;
        }
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
        }
        Some(Self(key))
    }

    fn seal(&self, magic: &[u8; 8], plain: &[u8]) -> Result<Vec<u8>, SyncError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|e| SyncError::Crypto(e.to_string()))?;
        let mut out = Vec::with_capacity(magic.len() + NONCE_LEN + plain.len() + 16);
        out.extend_from_slice(magic);
        out.extend_from_slice(&nonce);
        let sealed = XChaCha20Poly1305::new(self.0.as_ref().into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plain,
                    aad: &out,
                },
            )
            .map_err(|e| SyncError::Crypto(e.to_string()))?;
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    fn open(&self, magic: &[u8; 8], bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, SyncError> {
        let header = magic.len() + NONCE_LEN;
        if bytes.len() < header + 16 || &bytes[..magic.len()] != magic {
            return Err(SyncError::Corrupt("tanınmayan biçim".into()));
        }
        let plain = XChaCha20Poly1305::new(self.0.as_ref().into())
            .decrypt(
                XNonce::from_slice(&bytes[magic.len()..header]),
                Payload {
                    msg: &bytes[header..],
                    aad: &bytes[..header],
                },
            )
            .map_err(|_| SyncError::WrongKey)?;
        Ok(Zeroizing::new(plain))
    }

    /// Paket baytları (klasöre ya da Drive'a yazılır).
    pub fn seal_state(&self, state: &SyncState) -> Result<Vec<u8>, SyncError> {
        let json = Zeroizing::new(
            serde_json::to_vec(state).map_err(|e| SyncError::Crypto(e.to_string()))?,
        );
        self.seal(PACKAGE_MAGIC, &json)
    }

    pub fn open_state(&self, bytes: &[u8]) -> Result<SyncState, SyncError> {
        let plain = self.open(PACKAGE_MAGIC, bytes)?;
        let state: SyncState =
            serde_json::from_slice(&plain).map_err(|e| SyncError::Corrupt(e.to_string()))?;
        if state.version > SyncState::CURRENT_VERSION {
            return Err(SyncError::Corrupt(
                "daha yeni bir sürümle yazılmış; uygulamayı güncelle".into(),
            ));
        }
        Ok(state)
    }
}

/// Yenilen yerel sürümler (Çakışmalar listesi). İçlerinde kasa kayıtları da
/// olabileceğinden eşitleme anahtarıyla şifreli saklanır.
#[derive(Debug, Clone)]
pub struct ConflictLog {
    path: PathBuf,
}

impl ConflictLog {
    pub fn open_default() -> Result<Self, StoreError> {
        Ok(Self::at(paths::data_dir()?.join(CONFLICTS_NAME)))
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Yoksa boş liste. Başka anahtarla yazılmışsa (eşitleme yeniden açıldı)
    /// `WrongKey`.
    pub fn load(&self, key: &SyncKey) -> Result<Vec<Conflict>, SyncError> {
        match secure_fs::read_private_bytes_up_to(&self.path, MAX_PACKAGE)? {
            None => Ok(Vec::new()),
            Some(bytes) => {
                let plain = key.open(CONFLICTS_MAGIC, &bytes)?;
                serde_json::from_slice(&plain).map_err(|e| SyncError::Corrupt(e.to_string()))
            }
        }
    }

    /// Listeyi yazar (en yeni `MAX_CONFLICTS` tanesi); boşsa dosyayı siler.
    pub fn save(&self, key: &SyncKey, conflicts: &[Conflict]) -> Result<(), SyncError> {
        if conflicts.is_empty() {
            return Ok(self.remove()?);
        }
        let kept = &conflicts[conflicts.len().saturating_sub(MAX_CONFLICTS)..];
        let json =
            Zeroizing::new(serde_json::to_vec(kept).map_err(|e| SyncError::Crypto(e.to_string()))?);
        secure_fs::write_private_atomic(&self.path, &key.seal(CONFLICTS_MAGIC, &json)?)?;
        Ok(())
    }

    pub fn remove(&self) -> Result<(), StoreError> {
        secure_fs::remove_private(&self.path)
    }
}

/// Bir cihazın paketi okunamadı: dosya adı ve neden.
#[derive(Debug)]
pub struct Unreadable {
    pub file: String,
    pub error: SyncError,
}

/// Kullanıcının seçtiği eşitleme klasörü.
#[derive(Debug, Clone)]
pub struct SyncFolder {
    dir: PathBuf,
}

impl SyncFolder {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn envelope_path(&self) -> PathBuf {
        self.dir.join(ENVELOPE_NAME)
    }

    /// Klasörde zarf var mı (eşitleme başka bir cihazda açılmış mı)?
    pub fn has_envelope(&self) -> bool {
        self.envelope_path().is_file()
    }

    /// Anahtarı ana parolayla zarfa koyar (ilk cihaz; ana parola değişince
    /// yeniden). Yavaştır (Argon2).
    pub fn write_envelope(&self, key: &SyncKey, password: &Secret) -> Result<(), SyncError> {
        self.write_envelope_bytes(&seal_envelope(key, password)?)
    }

    /// Zarfı ana parolayla açar (katılan cihaz). Yavaştır (Argon2).
    pub fn open_envelope(&self, password: &Secret) -> Result<SyncKey, SyncError> {
        open_envelope(
            &self.read_envelope_bytes()?.ok_or(SyncError::NoEnvelope)?,
            password,
        )
    }

    pub fn read_envelope_bytes(&self) -> Result<Option<Vec<u8>>, SyncError> {
        Ok(secure_fs::read_shared_bytes(&self.envelope_path(), 4096)?)
    }

    pub fn write_envelope_bytes(&self, bytes: &[u8]) -> Result<(), SyncError> {
        secure_fs::write_shared(&self.envelope_path(), bytes)?;
        Ok(())
    }

    /// Bir cihazın paket dosyasının adı.
    pub fn package_name(device: &str) -> String {
        format!("{PACKAGE_PREFIX}{device}{PACKAGE_SUFFIX}")
    }

    /// Dosya adı bir cihaz paketi mi (bulut araçlarının çakışan kopyaları dahil)?
    pub fn is_package(name: &str) -> bool {
        name.starts_with(PACKAGE_PREFIX) && name.ends_with(PACKAGE_SUFFIX)
    }

    /// Bu cihazın paketini yazar.
    pub fn write_state(&self, key: &SyncKey, state: &SyncState) -> Result<(), SyncError> {
        let bytes = key.seal_state(state)?;
        secure_fs::write_shared(&self.dir.join(Self::package_name(&state.device)), &bytes)?;
        Ok(())
    }

    /// Bu cihazın paketini siler (eşitleme kapatılınca). Kayıtları öbür
    /// cihazların paketlerine zaten geçmiştir.
    pub fn remove_state(&self, device: &str) -> Result<(), SyncError> {
        secure_fs::remove_private(&self.dir.join(Self::package_name(device)))?;
        Ok(())
    }

    /// Öbür cihazların paketleri. Okunamayanlar ayrıca döner (eşitlemeyi
    /// durdurmaz; kullanıcıya gösterilir).
    pub fn read_others(
        &self,
        key: &SyncKey,
        device: &str,
    ) -> Result<(Vec<SyncState>, Vec<Unreadable>), SyncError> {
        Ok(open_others(key, device, self.read_package_files()?))
    }

    /// Klasördeki paket dosyaları (ad ve bayt). Kaybolan dosya atlanır.
    pub fn read_package_files(&self) -> Result<Vec<(String, Vec<u8>)>, SyncError> {
        let entries = std::fs::read_dir(&self.dir).map_err(|e| StoreError::io(&self.dir, e))?;
        let mut files = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Bulut araçlarının "çakışan kopya" adları da (ör. `… (1).sync`)
            // aynı önek ve sonekle gelir; okunur, zararı yok.
            if !Self::is_package(&name) {
                continue;
            }
            if let Some(bytes) = secure_fs::read_shared_bytes(&entry.path(), MAX_PACKAGE)? {
                files.push((name, bytes));
            }
        }
        Ok(files)
    }

    /// Bir cihazın paketini hazır baytlarla yazar.
    pub fn write_package_bytes(&self, device: &str, bytes: &[u8]) -> Result<(), SyncError> {
        secure_fs::write_shared(&self.dir.join(Self::package_name(device)), bytes)?;
        Ok(())
    }
}

/// Zarf baytları: eşitleme anahtarı ana paroladan türetilen anahtarla
/// şifreli. Yavaştır (Argon2).
pub fn seal_envelope(key: &SyncKey, password: &Secret) -> Result<Vec<u8>, SyncError> {
    let params = KdfParams::DEFAULT;
    let mut salt = [0u8; SALT_LEN];
    getrandom::fill(&mut salt).map_err(|e| SyncError::Crypto(e.to_string()))?;
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|e| SyncError::Crypto(e.to_string()))?;
    let wrap = params.derive(password, &salt)?;
    let mut out = Vec::new();
    out.extend_from_slice(ENVELOPE_MAGIC);
    out.extend_from_slice(&params.m_kib.to_le_bytes());
    out.extend_from_slice(&params.t.to_le_bytes());
    out.extend_from_slice(&params.p.to_le_bytes());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    let sealed = XChaCha20Poly1305::new(wrap.as_ref().into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: key.0.as_ref(),
                aad: &out,
            },
        )
        .map_err(|e| SyncError::Crypto(e.to_string()))?;
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Zarfı ana parolayla açar. Yavaştır (Argon2).
pub fn open_envelope(bytes: &[u8], password: &Secret) -> Result<SyncKey, SyncError> {
    let header_len = ENVELOPE_MAGIC.len() + 12 + SALT_LEN + NONCE_LEN;
    if bytes.len() != header_len + KEY_LEN + 16 || &bytes[..8] != ENVELOPE_MAGIC {
        return Err(SyncError::Corrupt("tanınmayan anahtar dosyası".into()));
    }
    let u32_at = |i: usize| {
        let mut b = [0u8; 4];
        b.copy_from_slice(&bytes[i..i + 4]);
        u32::from_le_bytes(b)
    };
    let params = KdfParams {
        m_kib: u32_at(8),
        t: u32_at(12),
        p: u32_at(16),
    }
    .check()?;
    let salt = &bytes[20..20 + SALT_LEN];
    let nonce = &bytes[20 + SALT_LEN..header_len];
    let wrap = params.derive(password, salt)?;
    let plain = Zeroizing::new(
        XChaCha20Poly1305::new(wrap.as_ref().into())
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: &bytes[header_len..],
                    aad: &bytes[..header_len],
                },
            )
            .map_err(|_| SyncError::WrongPassword)?,
    );
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    key.copy_from_slice(&plain);
    Ok(SyncKey(key))
}

/// Öbür cihazların paketlerini açar (`files`: ad ve bayt). Okunamayanlar
/// ayrıca döner.
pub fn open_others(
    key: &SyncKey,
    device: &str,
    files: Vec<(String, Vec<u8>)>,
) -> (Vec<SyncState>, Vec<Unreadable>) {
    let own = SyncFolder::package_name(device);
    let mut states = Vec::new();
    let mut bad = Vec::new();
    for (name, bytes) in files {
        if name == own || !SyncFolder::is_package(&name) {
            continue;
        }
        match key.open_state(&bytes) {
            Ok(state) if state.device != device => states.push(state),
            Ok(_) => {}
            Err(error) => bad.push(Unreadable { file: name, error }),
        }
    }
    (states, bad)
}

/// Bu cihazın son eşitlenen durumu (veri dizininde, şifreli).
#[derive(Debug, Clone)]
pub struct LocalBase {
    path: PathBuf,
}

impl LocalBase {
    pub fn open_default() -> Result<Self, StoreError> {
        Ok(Self::at(paths::data_dir()?.join(BASE_NAME)))
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Yoksa `None` (ilk eşitleme).
    pub fn load(&self, key: &SyncKey) -> Result<Option<SyncState>, SyncError> {
        match secure_fs::read_private_bytes_up_to(&self.path, MAX_PACKAGE)? {
            None => Ok(None),
            Some(bytes) => key.open_state(&bytes).map(Some),
        }
    }

    pub fn save(&self, key: &SyncKey, state: &SyncState) -> Result<(), SyncError> {
        secure_fs::write_private_atomic(&self.path, &key.seal_state(state)?)?;
        Ok(())
    }

    /// Eşitleme kapatılınca.
    pub fn remove(&self) -> Result<(), StoreError> {
        secure_fs::remove_private(&self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::sync::Stamped;

    fn state(device: &str) -> SyncState {
        let mut s = SyncState::new(device);
        s.records.insert(
            "host:1".into(),
            Stamped {
                at: 5,
                data: "{\"gizli\":\"sunucu-parolası\"}".into(),
            },
        );
        s
    }

    #[test]
    fn key_round_trips_through_secret() {
        let key = SyncKey::generate().unwrap();
        let back = SyncKey::from_secret(&key.to_secret()).unwrap();
        assert_eq!(*key.0, *back.0);
        assert!(SyncKey::from_secret(&Secret::new("kısa")).is_none());
    }

    #[test]
    fn envelope_opens_only_with_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let folder = SyncFolder::new(dir.path());
        assert!(!folder.has_envelope());
        assert!(matches!(
            folder.open_envelope(&Secret::new("x")),
            Err(SyncError::NoEnvelope)
        ));
        let key = SyncKey::generate().unwrap();
        folder
            .write_envelope(&key, &Secret::new("ana-parola-1"))
            .unwrap();
        assert!(folder.has_envelope());
        let opened = folder.open_envelope(&Secret::new("ana-parola-1")).unwrap();
        assert_eq!(*opened.0, *key.0);
        assert!(matches!(
            folder.open_envelope(&Secret::new("yanlış-parola")),
            Err(SyncError::WrongPassword)
        ));
    }

    #[test]
    fn packages_are_encrypted_and_read_back_by_other_devices() {
        let dir = tempfile::tempdir().unwrap();
        let folder = SyncFolder::new(dir.path());
        let key = SyncKey::generate().unwrap();
        folder.write_state(&key, &state("aaaa")).unwrap();
        folder.write_state(&key, &state("bbbb")).unwrap();
        let raw = std::fs::read(dir.path().join("sshalperen-aaaa.sync")).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"sunucu"), "açık metin yok");

        let (others, bad) = folder.read_others(&key, "aaaa").unwrap();
        assert!(bad.is_empty());
        assert_eq!(others.len(), 1);
        assert_eq!(others[0].device, "bbbb");
        assert_eq!(others[0].records["host:1"].at, 5);

        // Başka anahtarla yazılmış paket okunamaz ama eşitlemeyi durdurmaz.
        let stranger = SyncKey::generate().unwrap();
        folder.write_state(&stranger, &state("cccc")).unwrap();
        let (others, bad) = folder.read_others(&key, "aaaa").unwrap();
        assert_eq!(others.len(), 1);
        assert_eq!(bad.len(), 1);
        assert!(matches!(bad[0].error, SyncError::WrongKey));
    }

    #[test]
    fn local_base_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let base = LocalBase::at(dir.path().join("veri").join(BASE_NAME));
        let key = SyncKey::generate().unwrap();
        assert!(base.load(&key).unwrap().is_none());
        base.save(&key, &state("aaaa")).unwrap();
        assert_eq!(base.load(&key).unwrap().unwrap(), state("aaaa"));
        let other = SyncKey::generate().unwrap();
        assert!(base.load(&other).is_err());
    }

    /// Uygulamadaki tur (`app::model::sync_service`) ile aynı adımlar.
    fn round(
        folder: &SyncFolder,
        base: &LocalBase,
        device: &str,
        key: &SyncKey,
        lib: &domain::HostLibrary,
        now: u64,
    ) -> domain::HostLibrary {
        let snippets = domain::SnippetLibrary::default();
        let vault = domain::VaultData::default();
        let current = domain::sync::snapshot(lib, &snippets, &vault);
        let (mine, changed) = match base.load(key).unwrap() {
            Some(b) => domain::sync::track(&b, &current, now),
            None => (
                domain::sync::track(&SyncState::new(device), &current, 1).0,
                Default::default(),
            ),
        };
        let (others, bad) = folder.read_others(key, device).unwrap();
        assert!(bad.is_empty());
        let merged = domain::sync::merge(&mine, &others, &changed, now);
        let (lib, _, _) = domain::sync::apply(&merged.state.snapshot(), lib, &snippets, &vault);
        folder.write_state(key, &merged.state).unwrap();
        base.save(key, &merged.state).unwrap();
        lib
    }

    fn labels(lib: &domain::HostLibrary) -> Vec<String> {
        let mut v: Vec<String> = lib
            .saved_hosts()
            .iter()
            .filter_map(|h| h.connection().map(|c| c.label.to_string()))
            .collect();
        v.sort();
        v
    }

    fn add(lib: &mut domain::HostLibrary, label: &str) -> u64 {
        let conn = domain::library::HostDraft {
            label: label.into(),
            hostname: format!("{label}.example"),
            ..Default::default()
        }
        .validate()
        .unwrap();
        lib.add_saved(conn, Default::default())
    }

    #[test]
    fn two_devices_converge() {
        let shared = tempfile::tempdir().unwrap();
        let local = tempfile::tempdir().unwrap();
        let folder = SyncFolder::new(shared.path());
        let key = SyncKey::generate().unwrap();
        let (base_a, base_b) = (
            LocalBase::at(local.path().join("a.bin")),
            LocalBase::at(local.path().join("b.bin")),
        );
        let mut a = domain::HostLibrary::default();
        a.set_id_seed(11);
        let web = add(&mut a, "web");
        let mut b = domain::HostLibrary::default();
        b.set_id_seed(22);
        add(&mut b, "db");

        // A ilk açar, B katılır; A bir tur daha: ikisinde de iki host.
        a = round(&folder, &base_a, "aa", &key, &a, 100);
        b = round(&folder, &base_b, "bb", &key, &b, 110);
        a = round(&folder, &base_a, "aa", &key, &a, 120);
        assert_eq!(labels(&a), ["db", "web"]);
        assert_eq!(labels(&b), ["db", "web"]);

        // A siler; B'ye silme ulaşır, B'nin eski kaydı geri getirmez.
        a.remove_saved(web);
        a = round(&folder, &base_a, "aa", &key, &a, 200);
        b = round(&folder, &base_b, "bb", &key, &b, 210);
        a = round(&folder, &base_a, "aa", &key, &a, 220);
        assert_eq!(labels(&a), ["db"]);
        assert_eq!(labels(&b), ["db"]);
    }

    #[test]
    fn conflicts_are_sealed_and_capped() {
        let dir = tempfile::tempdir().unwrap();
        let log = ConflictLog::at(dir.path().join("c.bin"));
        let key = SyncKey::generate().unwrap();
        assert!(log.load(&key).unwrap().is_empty());
        let many: Vec<Conflict> = (0..MAX_CONFLICTS as u64 + 5)
            .map(|i| Conflict {
                key: format!("cred:s:{i}"),
                data: "sunucu-parolası".into(),
                at: i,
                winner: None,
            })
            .collect();
        log.save(&key, &many).unwrap();
        let raw = std::fs::read(dir.path().join("c.bin")).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"sunucu-"));
        let back = log.load(&key).unwrap();
        assert_eq!(back.len(), MAX_CONFLICTS);
        assert_eq!(back[0].at, 5);
        assert!(matches!(
            log.load(&SyncKey::generate().unwrap()),
            Err(SyncError::WrongKey)
        ));
        log.save(&key, &[]).unwrap();
        assert!(!dir.path().join("c.bin").exists());
    }
}
