//! Şifreli kasa dosyası (`~/.config/sshalperen/vault.bin`, ADR 0007).
//!
//! Kendi kriptomuz yoktur; denetlenmiş RustCrypto ilkelleri standart
//! biçimde birleştirilir:
//! - ana paroladan anahtar: **Argon2id** (varsayılan 64 MiB, 3 tur), her
//!   kasaya rastgele 16 bayt tuz;
//! - içerik: **XChaCha20-Poly1305**, her kayıtta yeni rastgele 24 bayt nonce;
//!   başlık (sürüm, KDF ayarları, tuz, nonce) ek doğrulanmış veridir, yani
//!   değiştirilirse çözme başarısız olur.
//!
//! Dosya: `SSHALPV1 | m_kib u32 | t u32 | p u32 | tuz 16 | nonce 24 | şifreli TOML`.
//! Türetilen anahtar kilit açıkken yalnızca bellekte durur ve bırakılırken
//! silinir; ana parola hiçbir zaman saklanmaz.

use std::fmt;
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use domain::{Secret, VaultData};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::{StoreError, paths, secure_fs};

pub const FILE_NAME: &str = "vault.bin";
const MAGIC: &[u8; 8] = b"SSHALPV1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = MAGIC.len() + 12 + SALT_LEN + NONCE_LEN;
/// Kasa dosyası için üst sınır: her anahtar birkaç KB; binlerce anahtar sığar
/// (genel 1 MB sınırı 300 civarı RSA anahtarda aşılıyordu).
pub const MAX_VAULT_SIZE: u64 = 64 * 1024 * 1024;
/// Ana parola için en az uzunluk (karakter).
pub const MIN_PASSWORD_CHARS: usize = 8;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("ana parola yanlış ya da kasa dosyası değiştirilmiş")]
    WrongPassword,
    #[error("şu anki ana parola yanlış")]
    WrongCurrentPassword,
    #[error("kasa dosyası bozuk: {0}")]
    Corrupt(String),
    #[error("kasa zaten var")]
    AlreadyExists,
    #[error("ana parola en az {MIN_PASSWORD_CHARS} karakter olmalı")]
    WeakPassword,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("kasa şifrelenemedi: {0}")]
    Crypto(String),
}

/// Argon2id ayarları. Dosyadan okunan değerler sınırlanır: kötü niyetli bir
/// dosya aşırı bellek ya da süre istetemez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfParams {
    pub const DEFAULT: Self = Self {
        m_kib: 64 * 1024,
        t: 3,
        p: 1,
    };

    pub(crate) fn check(self) -> Result<Self, VaultError> {
        let ok = (8 * 1024..=1024 * 1024).contains(&self.m_kib)
            && (1..=10).contains(&self.t)
            && (1..=4).contains(&self.p);
        ok.then_some(self)
            .ok_or_else(|| VaultError::Corrupt("geçersiz anahtar türetme ayarları".into()))
    }

    pub(crate) fn derive(
        self,
        password: &Secret,
        salt: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, VaultError> {
        let params = Params::new(self.m_kib, self.t, self.p, Some(32))
            .map_err(|e| VaultError::Crypto(e.to_string()))?;
        let mut key = Zeroizing::new([0u8; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.expose().as_bytes(), salt, key.as_mut())
            .map_err(|e| VaultError::Crypto(e.to_string()))?;
        Ok(key)
    }
}

/// Kasa dosyasının konumu.
#[derive(Debug, Clone)]
pub struct VaultFile {
    path: PathBuf,
    params: KdfParams,
}

impl VaultFile {
    pub fn open_default() -> Result<Self, StoreError> {
        Ok(Self::at(paths::config_dir()?.join(FILE_NAME)))
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            params: KdfParams::DEFAULT,
        }
    }

    /// Testler için daha hafif ayarlar.
    pub fn with_params(mut self, params: KdfParams) -> Self {
        self.params = params;
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// Yeni, boş kasa oluşturur ve kilidi açık döner. Yavaştır (Argon2):
    /// arayüz iş parçacığında çağrılmamalı.
    pub fn create(&self, password: &Secret) -> Result<UnlockedVault, VaultError> {
        if self.exists() {
            return Err(VaultError::AlreadyExists);
        }
        let vault = UnlockedVault::new(&self.path, self.params, password, VaultData::default())?;
        vault.save()?;
        Ok(vault)
    }

    /// Kasa dosyasını olduğu gibi (şifreli) `dest`e kopyalar (ADR 0018). Kilit
    /// açmak gerekmez, içerik çözülmez; yedek, alındığı andaki ana parolayla
    /// açılır. Kopyalanan dosyanın kasa biçiminde olduğu denetlenir.
    pub fn backup_to(&self, dest: &Path) -> Result<(), VaultError> {
        let bytes = secure_fs::read_private_bytes_up_to(&self.path, MAX_VAULT_SIZE)?
            .ok_or_else(|| VaultError::Corrupt("kasa dosyası yok".into()))?;
        if bytes.len() < HEADER_LEN + 16 || &bytes[..MAGIC.len()] != MAGIC {
            return Err(VaultError::Corrupt("tanınmayan biçim".into()));
        }
        let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if same(&self.path, dest) {
            return Err(VaultError::Corrupt(
                "yedek kasanın kendisinin yerine yazılamaz".into(),
            ));
        }
        secure_fs::export_private(dest, &bytes)?;
        Ok(())
    }

    /// Yedekten geri yükler (ADR 0018 eki): `src` önce `password` ile açılarak
    /// doğrulanır (yanlış parola ya da bozuk dosya hiçbir şeyi değiştirmez).
    /// Mevcut kasa varsa aynı dizinde `vault.bin.onceki` olarak saklanır, sonra
    /// yedeğin baytları atomik olarak kasanın yerine yazılır. Kilidi açık döner.
    /// Yavaştır (Argon2).
    pub fn restore_from(&self, src: &Path, password: &Secret) -> Result<UnlockedVault, VaultError> {
        let mut vault = VaultFile::at(src).unlock(password)?;
        let bytes = secure_fs::read_private_bytes_up_to(src, MAX_VAULT_SIZE)?
            .ok_or_else(|| VaultError::Corrupt("yedek dosyası yok".into()))?;
        if let Some(current) = secure_fs::read_private_bytes_up_to(&self.path, MAX_VAULT_SIZE)? {
            secure_fs::write_private_atomic(&self.previous_path(), &current)?;
        }
        secure_fs::write_private_atomic(&self.path, &bytes)?;
        vault.path = self.path.clone();
        Ok(vault)
    }

    /// Geri yüklemeden önceki kasanın saklandığı yer.
    pub fn previous_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_os_string();
        name.push(".onceki");
        PathBuf::from(name)
    }

    /// Kasayı açar. Yavaştır (Argon2): arayüz iş parçacığında çağrılmamalı.
    pub fn unlock(&self, password: &Secret) -> Result<UnlockedVault, VaultError> {
        let bytes = secure_fs::read_private_bytes_up_to(&self.path, MAX_VAULT_SIZE)?
            .ok_or_else(|| VaultError::Corrupt("kasa dosyası yok".into()))?;
        if bytes.len() < HEADER_LEN + 16 || &bytes[..MAGIC.len()] != MAGIC {
            return Err(VaultError::Corrupt("tanınmayan biçim".into()));
        }
        let header = &bytes[..HEADER_LEN];
        let u32_at = |i: usize| {
            let mut b = [0u8; 4];
            b.copy_from_slice(&header[i..i + 4]);
            u32::from_le_bytes(b)
        };
        let params = KdfParams {
            m_kib: u32_at(8),
            t: u32_at(12),
            p: u32_at(16),
        }
        .check()?;
        let salt: [u8; SALT_LEN] = header[20..20 + SALT_LEN]
            .try_into()
            .map_err(|_| VaultError::Corrupt("tuz".into()))?;
        let nonce = XNonce::from_slice(&header[20 + SALT_LEN..HEADER_LEN]);
        let key = params.derive(password, &salt)?;
        let cipher = XChaCha20Poly1305::new(key.as_ref().into());
        let plain = Zeroizing::new(
            cipher
                .decrypt(
                    nonce,
                    Payload {
                        msg: &bytes[HEADER_LEN..],
                        aad: header,
                    },
                )
                .map_err(|_| VaultError::WrongPassword)?,
        );
        let text = std::str::from_utf8(&plain)
            .map_err(|_| VaultError::Corrupt("içerik UTF-8 değil".into()))?;
        let data: VaultData =
            toml::from_str(text).map_err(|e| VaultError::Corrupt(e.message().to_string()))?;
        if data.schema_version > VaultData::CURRENT_VERSION {
            return Err(VaultError::Corrupt(
                "kasa daha yeni bir sürümle yazılmış".into(),
            ));
        }
        Ok(UnlockedVault {
            path: self.path.clone(),
            params,
            salt,
            key,
            data: data.sanitized(),
        })
    }
}

/// `seal_with_password_key` ile şifrelenmiş içeriği ana parolayla açar.
/// Yavaştır (Argon2).
pub fn open_sealed(
    magic: &[u8; 8],
    bytes: &[u8],
    password: &Secret,
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    if bytes.len() < HEADER_LEN + 16 || &bytes[..magic.len()] != magic {
        return Err(VaultError::Corrupt("tanınmayan biçim".into()));
    }
    let header = &bytes[..HEADER_LEN];
    let u32_at = |i: usize| {
        let mut b = [0u8; 4];
        b.copy_from_slice(&header[i..i + 4]);
        u32::from_le_bytes(b)
    };
    let params = KdfParams {
        m_kib: u32_at(8),
        t: u32_at(12),
        p: u32_at(16),
    }
    .check()?;
    let key = params.derive(password, &header[20..20 + SALT_LEN])?;
    let plain = XChaCha20Poly1305::new(key.as_ref().into())
        .decrypt(
            XNonce::from_slice(&header[20 + SALT_LEN..HEADER_LEN]),
            Payload {
                msg: &bytes[HEADER_LEN..],
                aad: header,
            },
        )
        .map_err(|_| VaultError::WrongPassword)?;
    Ok(Zeroizing::new(plain))
}

/// Dosya eski biçimde (yalnızca kasa) bir yedek mi?
pub fn is_vault_file(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Kilidi açık kasa. Bırakılınca türetilmiş anahtar ve içerik bellekten silinir.
pub struct UnlockedVault {
    path: PathBuf,
    params: KdfParams,
    salt: [u8; SALT_LEN],
    key: Zeroizing<[u8; 32]>,
    pub data: VaultData,
}

impl fmt::Debug for UnlockedVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockedVault")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl UnlockedVault {
    fn new(
        path: &Path,
        params: KdfParams,
        password: &Secret,
        data: VaultData,
    ) -> Result<Self, VaultError> {
        if password.expose().chars().count() < MIN_PASSWORD_CHARS {
            return Err(VaultError::WeakPassword);
        }
        let mut salt = [0u8; SALT_LEN];
        getrandom::fill(&mut salt).map_err(|e| VaultError::Crypto(e.to_string()))?;
        let key = params.derive(password, &salt)?;
        Ok(Self {
            path: path.to_path_buf(),
            params,
            salt,
            key,
            data,
        })
    }

    /// İçeriği yeni bir nonce ile şifreleyip atomik olarak yazar. Hızlıdır
    /// (anahtar zaten türetilmiş).
    pub fn save(&self) -> Result<(), VaultError> {
        let mut data = self.data.clone();
        data.schema_version = VaultData::CURRENT_VERSION;
        let text =
            Zeroizing::new(toml::to_string(&data).map_err(|e| VaultError::Crypto(e.to_string()))?);
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|e| VaultError::Crypto(e.to_string()))?;
        let mut out = Vec::with_capacity(HEADER_LEN + text.len() + 16);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.params.m_kib.to_le_bytes());
        out.extend_from_slice(&self.params.t.to_le_bytes());
        out.extend_from_slice(&self.params.p.to_le_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&nonce);
        let cipher = XChaCha20Poly1305::new(self.key.as_ref().into());
        let sealed = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: text.as_bytes(),
                    aad: &out,
                },
            )
            .map_err(|e| VaultError::Crypto(e.to_string()))?;
        out.extend_from_slice(&sealed);
        secure_fs::write_private_atomic(&self.path, &out)?;
        Ok(())
    }

    /// Kasanın anahtarıyla ve başlığıyla (Argon2 ayarları, tuz) başka bir
    /// içeriği şifreler: genel yedek (ADR 0018 eki). Ana parola sorulmaz;
    /// dosya o anki ana parolayla açılır (`open_sealed`).
    pub fn seal_with_password_key(
        &self,
        magic: &[u8; 8],
        plain: &[u8],
    ) -> Result<Vec<u8>, VaultError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|e| VaultError::Crypto(e.to_string()))?;
        let mut out = Vec::with_capacity(HEADER_LEN + plain.len() + 16);
        out.extend_from_slice(magic);
        out.extend_from_slice(&self.params.m_kib.to_le_bytes());
        out.extend_from_slice(&self.params.t.to_le_bytes());
        out.extend_from_slice(&self.params.p.to_le_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&nonce);
        let sealed = XChaCha20Poly1305::new(self.key.as_ref().into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plain,
                    aad: &out,
                },
            )
            .map_err(|e| VaultError::Crypto(e.to_string()))?;
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Ana parolayı değiştirir: yeni tuz, yeni anahtar; dosya yeniden yazılır.
    /// Yavaştır (Argon2).
    pub fn change_password(
        &mut self,
        current: &Secret,
        new_password: &Secret,
    ) -> Result<(), VaultError> {
        // Şu anki parola, diskteki kasa onunla açılarak doğrulanır (aynı
        // Argon2id + AEAD denetimi; karşılaştırma kodu yazılmaz). Açık bırakılmış
        // uygulamadan parolayı bilmeyen biri kasayı ele geçiremesin.
        match VaultFile::at(&self.path).unlock(current) {
            Ok(_) => {}
            Err(VaultError::WrongPassword) => return Err(VaultError::WrongCurrentPassword),
            Err(e) => return Err(e),
        }
        let fresh = Self::new(&self.path, self.params, new_password, self.data.clone())?;
        fresh.save()?;
        *self = fresh;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::HostKey;

    const FAST: KdfParams = KdfParams {
        m_kib: 8 * 1024,
        t: 1,
        p: 1,
    };

    fn file(dir: &tempfile::TempDir) -> VaultFile {
        VaultFile::at(dir.path().join("cfg").join(FILE_NAME)).with_params(FAST)
    }

    /// Yüzlerce anahtarlı kasa genel 1 MB sınırını aşar; yine de açılmalı.
    #[test]
    fn vault_larger_than_one_megabyte_opens() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        let pw = Secret::new("doğru-parola");
        let mut v = f.create(&pw).unwrap();
        let big = "A".repeat(4000);
        for i in 0..400 {
            v.data.add_key(domain::VaultKey::new(
                domain::KeyId::new(&format!("{i:04x}")).unwrap(),
                domain::HostLabel::new(&format!("k{i}")).unwrap(),
                "ssh-rsa".into(),
                format!("SHA256:{i}"),
                String::new(),
                Secret::new(big.as_str()),
                None,
            ));
        }
        v.save().unwrap();
        assert!(std::fs::metadata(f.path()).unwrap().len() > crate::secure_fs::MAX_FILE_SIZE);
        assert_eq!(f.unlock(&pw).unwrap().data.keys().len(), 400);
    }

    #[test]
    fn round_trip_and_wrong_password() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        assert!(!f.exists());
        let pw = Secret::new("doğru-parola");
        let mut v = f.create(&pw).unwrap();
        let host = HostKey::Saved(1);
        v.data
            .set_credential(&host, Some(Secret::new("sunucu-parolası")), None, None);
        v.save().unwrap();

        let raw = std::fs::read(f.path()).unwrap();
        assert!(
            !raw.windows(6).any(|w| w == b"sunucu"),
            "parola düz metin olarak görünmemeli"
        );

        let v = f.unlock(&pw).unwrap();
        let c = v.data.credential(&host).unwrap();
        assert_eq!(c.password.as_ref().unwrap().expose(), "sunucu-parolası");
        assert!(matches!(
            f.unlock(&Secret::new("yanlış-parola")),
            Err(VaultError::WrongPassword)
        ));
        assert!(matches!(f.create(&pw), Err(VaultError::AlreadyExists)));
    }

    #[test]
    fn backup_is_an_identical_encrypted_copy() {
        let dir = tempfile::tempdir().unwrap();
        let vf = file(&dir);
        let dest = dir.path().join("yedek.bin");
        assert!(vf.backup_to(&dest).is_err(), "kasa yokken yedek olmaz");
        vf.create(&Secret::new("dogru-parola-1")).unwrap();
        vf.backup_to(&dest).unwrap();
        assert_eq!(
            std::fs::read(&dest).unwrap(),
            std::fs::read(vf.path()).unwrap()
        );
        let copy = VaultFile::at(&dest);
        assert!(copy.unlock(&Secret::new("dogru-parola-1")).is_ok());
        assert!(vf.backup_to(vf.path()).is_err(), "kendi üstüne yazılmaz");
    }

    #[test]
    fn restore_replaces_vault_and_keeps_previous() {
        let dir = tempfile::tempdir().unwrap();
        let vf = file(&dir);
        let mut old = vf.create(&Secret::new("eski-parola")).unwrap();
        old.data
            .set_credential(&HostKey::Saved(1), Some(Secret::new("eski")), None, None);
        old.save().unwrap();
        let other = VaultFile::at(dir.path().join("yedek.bin")).with_params(FAST);
        let mut backup = other.create(&Secret::new("yedek-parola")).unwrap();
        backup
            .data
            .set_credential(&HostKey::Saved(2), Some(Secret::new("yedek")), None, None);
        backup.save().unwrap();

        // Yanlış parola: hiçbir şey değişmez.
        assert!(
            vf.restore_from(other.path(), &Secret::new("yanlis-parola"))
                .is_err()
        );
        assert!(vf.unlock(&Secret::new("eski-parola")).is_ok());
        assert!(!vf.previous_path().exists());

        let restored = vf
            .restore_from(other.path(), &Secret::new("yedek-parola"))
            .unwrap();
        assert_eq!(restored.path, vf.path());
        assert!(restored.data.credential(&HostKey::Saved(2)).is_some());
        assert!(vf.unlock(&Secret::new("yedek-parola")).is_ok());
        let previous = VaultFile::at(vf.previous_path());
        assert!(previous.unlock(&Secret::new("eski-parola")).is_ok());
    }

    #[test]
    fn tampering_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        let pw = Secret::new("doğru-parola");
        f.create(&pw).unwrap();
        let mut raw = std::fs::read(f.path()).unwrap();
        // Başlıktaki tuzu değiştir: doğrulanmış veri olduğu için açılmamalı.
        raw[25] ^= 1;
        secure_fs::write_private_atomic(f.path(), &raw).unwrap();
        assert!(f.unlock(&pw).is_err());
    }

    #[test]
    fn hostile_kdf_params_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        let pw = Secret::new("doğru-parola");
        f.create(&pw).unwrap();
        let mut raw = std::fs::read(f.path()).unwrap();
        raw[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        secure_fs::write_private_atomic(f.path(), &raw).unwrap();
        assert!(matches!(f.unlock(&pw), Err(VaultError::Corrupt(_))));
    }

    #[test]
    fn change_password_and_weak_password() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        assert!(matches!(
            f.create(&Secret::new("kısa")),
            Err(VaultError::WeakPassword)
        ));
        let mut v = f.create(&Secret::new("eski-parola")).unwrap();
        assert!(matches!(
            v.change_password(&Secret::new("yanlis-parola"), &Secret::new("yeni-parola")),
            Err(VaultError::WrongCurrentPassword)
        ));
        assert!(f.unlock(&Secret::new("eski-parola")).is_ok());
        v.change_password(&Secret::new("eski-parola"), &Secret::new("yeni-parola"))
            .unwrap();
        assert!(f.unlock(&Secret::new("eski-parola")).is_err());
        assert!(f.unlock(&Secret::new("yeni-parola")).is_ok());
    }
}
