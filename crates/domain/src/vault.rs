//! Kasanın içeriği (ADR 0007): host parolaları ve SSH anahtarları.
//!
//! Bu modül yalnızca veri modelidir; şifreleme ve dosya `store::vault`
//! içindedir. Gizli değerler [`Secret`] tipindedir: bellekten silinerek
//! bırakılır, `Debug` çıktısında görünmez, günlüğe yazılamaz.

use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::library::{HostKey, HostLabel};
use crate::validate::ValidationError;

/// Parola, anahtar parolası ya da özel anahtar metni.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    /// Gizli değerin kendisi. Yalnızca kullanılacağı yerde (ssh'ye
    /// verilirken, şifrelenirken) okunmalı.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Kasadaki bir anahtarın kimliği (uygulama rastgele üretir).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct KeyId(String);

impl KeyId {
    pub fn new(s: &str) -> Result<Self, ValidationError> {
        if s.is_empty() {
            return Err(ValidationError::Empty);
        }
        if s.len() > 64 {
            return Err(ValidationError::TooLong { max: 64 });
        }
        if let Some(c) = s.chars().find(|c| !(c.is_ascii_hexdigit() || *c == '-')) {
            return Err(ValidationError::InvalidChar(c));
        }
        Ok(Self(s.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for KeyId {
    type Error = ValidationError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        KeyId::new(&s)
    }
}

impl From<KeyId> for String {
    fn from(k: KeyId) -> String {
        k.0
    }
}

/// Kasadaki bir SSH anahtarı. Özel anahtar OpenSSH biçiminde saklanır;
/// genel anahtar ve parmak izi gösterim içindir (içe aktarırken hesaplanır).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultKey {
    pub id: KeyId,
    label: String,
    /// `ssh-ed25519`, `ssh-rsa`…
    pub algorithm: String,
    /// `SHA256:…`
    pub fingerprint: String,
    /// `authorized_keys` satırı.
    pub public_key: String,
    pub private_key: Secret,
    /// Özel anahtar parolayla şifreliyse ve kullanıcı kaydetmek istediyse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<Secret>,
}

impl VaultKey {
    pub fn new(
        id: KeyId,
        label: HostLabel,
        algorithm: String,
        fingerprint: String,
        public_key: String,
        private_key: Secret,
        passphrase: Option<Secret>,
    ) -> Self {
        Self {
            id,
            label: label.to_string(),
            algorithm,
            fingerprint,
            public_key,
            private_key,
            passphrase,
        }
    }

    pub fn label(&self) -> HostLabel {
        HostLabel::new(&self.label)
            .or_else(|_| HostLabel::new(&self.fingerprint))
            .unwrap_or_else(|_| HostLabel::new("Anahtar").expect("sabit ad geçerli"))
    }
}

/// Bir hostun kasadaki kimlik bilgileri.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    /// `HostKey::token` (`s:3`, `c:alias`).
    pub(crate) host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Secret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyId>,
    /// Diskteki anahtar dosyasının (hostun `IdentityFile`ı) parolası.
    /// Anahtarlıktaki anahtarın parolası anahtarın kendisinde durur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_passphrase: Option<Secret>,
}

impl Credential {
    pub fn host(&self) -> Option<HostKey> {
        HostKey::from_token(&self.host)
    }

    fn is_empty(&self) -> bool {
        self.password.as_ref().is_none_or(Secret::is_empty)
            && self.key.is_none()
            && self.key_passphrase.as_ref().is_none_or(Secret::is_empty)
    }
}

/// Kasanın tüm içeriği (şifrelenmeden önceki hâli; yalnızca bellekte).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultData {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub(crate) keys: Vec<VaultKey>,
    #[serde(default)]
    pub(crate) credentials: Vec<Credential>,
    /// Eşitleme anahtarı (ADR 0027): paketler bununla şifrelenir. Bu
    /// cihaza özgü kayıt; kendisi eşitlenmez (klasördeki zarfta durur).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_key: Option<Secret>,
    /// Google Drive oturumunun yenileme belirteci (ADR 0028). Bu cihaza
    /// özgü; eşitlenmez, yedeğe girmez.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive_token: Option<Secret>,
}

impl VaultData {
    pub const CURRENT_VERSION: u32 = 1;

    /// Ada göre sıralı anahtarlar.
    pub fn keys(&self) -> Vec<&VaultKey> {
        let mut keys: Vec<&VaultKey> = self.keys.iter().collect();
        keys.sort_by_key(|k| k.label());
        keys
    }

    pub fn key(&self, id: &KeyId) -> Option<&VaultKey> {
        self.keys.iter().find(|k| &k.id == id)
    }

    pub fn add_key(&mut self, key: VaultKey) {
        self.keys.retain(|k| k.id != key.id);
        self.keys.push(key);
    }

    pub fn rename_key(&mut self, id: &KeyId, label: &HostLabel) {
        if let Some(k) = self.keys.iter_mut().find(|k| &k.id == id) {
            k.label = label.to_string();
        }
    }

    /// Şifreli anahtarın parolasını kaydeder (`None`: her bağlantıda sorulur).
    pub fn set_key_passphrase(&mut self, id: &KeyId, passphrase: Option<Secret>) {
        if let Some(k) = self.keys.iter_mut().find(|k| &k.id == id) {
            k.passphrase = passphrase.filter(|p| !p.is_empty());
        }
    }

    /// Genel anahtarı günceller (parolalı anahtarda parola girilince öğrenilir).
    pub fn set_key_public(&mut self, id: &KeyId, public_key: String) {
        if let Some(k) = self.keys.iter_mut().find(|k| &k.id == id) {
            k.public_key = public_key;
        }
    }

    /// Anahtarı siler; onu kullanan hostlardan da kaldırır.
    pub fn remove_key(&mut self, id: &KeyId) {
        self.keys.retain(|k| &k.id != id);
        for c in &mut self.credentials {
            if c.key.as_ref() == Some(id) {
                c.key = None;
            }
        }
        self.credentials.retain(|c| !c.is_empty());
    }

    /// Bu anahtarı kullanan hostlar (anahtar panelinde çip olarak).
    /// Çözülemeyen kayıtlar atlanır.
    pub fn key_users(&self, id: &KeyId) -> Vec<HostKey> {
        self.credentials
            .iter()
            .filter(|c| c.key.as_ref() == Some(id))
            .filter_map(|c| HostKey::from_token(&c.host))
            .collect()
    }

    /// Bu anahtarı kullanan host sayısı (silme onayında gösterilir).
    pub fn key_usage(&self, id: &KeyId) -> usize {
        self.credentials
            .iter()
            .filter(|c| c.key.as_ref() == Some(id))
            .count()
    }

    pub fn credential(&self, host: &HostKey) -> Option<&Credential> {
        let token = host.token();
        self.credentials.iter().find(|c| c.host == token)
    }

    /// Hostun kimlik bilgilerini yazar; hepsi boşsa kaydı siler. Kasada
    /// olmayan bir anahtar seçilemez. `key_passphrase`: hostun anahtar
    /// dosyasının parolası (anahtarlıktan anahtar seçiliyse anlamsız, atılır).
    pub fn set_credential(
        &mut self,
        host: &HostKey,
        password: Option<Secret>,
        key: Option<KeyId>,
        key_passphrase: Option<Secret>,
    ) {
        let token = host.token();
        let key = key.filter(|id| self.key(id).is_some());
        let key_passphrase = key_passphrase.filter(|p| key.is_none() && !p.is_empty());
        self.credentials.retain(|c| c.host != token);
        let credential = Credential {
            host: token,
            password: password.filter(|p| !p.is_empty()),
            key,
            key_passphrase,
        };
        if !credential.is_empty() {
            self.credentials.push(credential);
        }
    }

    /// Hostun anahtar dosyasının parolasını yazar; parola ve diğer bilgiler
    /// korunur. Host anahtarlıktan anahtar kullanıyorsa o anahtarın
    /// parolası yazılır (parolası anahtarın kendisinde durur).
    pub fn set_host_key_passphrase(&mut self, host: &HostKey, passphrase: Secret) {
        let (password, key) = match self.credential(host) {
            Some(c) => (c.password.clone(), c.key.clone()),
            None => (None, None),
        };
        match key {
            Some(id) if self.key(&id).is_some() => self.set_key_passphrase(&id, Some(passphrase)),
            _ => self.set_credential(host, password, None, Some(passphrase)),
        }
    }

    pub fn remove_credential(&mut self, host: &HostKey) {
        let token = host.token();
        self.credentials.retain(|c| c.host != token);
    }

    /// Host yeni bir kimliğe taşındı (config hostu uygulamaya aktarıldı).
    pub fn move_credential(&mut self, from: &HostKey, to: &HostKey) {
        let (from, to) = (from.token(), to.token());
        self.credentials.retain(|c| c.host != to);
        for c in &mut self.credentials {
            if c.host == from {
                c.host = to.clone();
            }
        }
    }

    /// Dosyadan okunan içeriği tutarlı hâle getirir: tanınmayan host
    /// kimlikleri, olmayan anahtara bağlantılar ve boş kayıtlar atılır.
    pub fn sanitized(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.keys.retain(|k| seen.insert(k.id.clone()));
        let ids: Vec<KeyId> = self.keys.iter().map(|k| k.id.clone()).collect();
        for c in &mut self.credentials {
            if c.key.as_ref().is_some_and(|id| !ids.contains(id)) {
                c.key = None;
            }
        }
        let mut hosts = std::collections::HashSet::new();
        self.credentials
            .retain(|c| c.host().is_some() && !c.is_empty() && hosts.insert(c.host.clone()));
        self.schema_version = Self::CURRENT_VERSION;
        self
    }
}

/// Ana parolanın kabaca gücü, 0–4 (arayüzdeki çubuk için). Yalnızca
/// uzunluk ve karakter çeşitliliğine bakar; kural değildir, en az uzunluk
/// `store::vault` içinde denetlenir. 8 karakterden kısa: 0.
pub fn password_strength(password: &str) -> u8 {
    let len = password.chars().count();
    if len < 8 {
        return 0;
    }
    let classes = [
        password.chars().any(|c| c.is_lowercase()),
        password.chars().any(|c| c.is_uppercase()),
        password.chars().any(|c| c.is_numeric()),
        password.chars().any(|c| !c.is_alphanumeric()),
    ]
    .iter()
    .filter(|b| **b)
    .count();
    let mut score = 1;
    if len >= 12 {
        score += 1;
    }
    if len >= 16 {
        score += 1;
    }
    if classes >= 3 {
        score += 1;
    }
    score.min(4)
}

#[cfg(test)]
mod tests {

    #[test]
    fn password_strength_grows_with_length_and_variety() {
        assert_eq!(password_strength("kısa"), 0);
        assert_eq!(password_strength("abcdefgh"), 1);
        assert_eq!(password_strength("abcdefghijkl"), 2);
        assert_eq!(password_strength("abcdefghijklmnop"), 3);
        assert_eq!(password_strength("Abcdefghijklmno1"), 4);
        assert_eq!(password_strength("Abcdefg1"), 2);
    }
    use super::*;

    fn key(id: &str, label: &str) -> VaultKey {
        VaultKey::new(
            KeyId::new(id).unwrap(),
            HostLabel::new(label).unwrap(),
            "ssh-ed25519".into(),
            "SHA256:x".into(),
            "ssh-ed25519 AAAA".into(),
            Secret::new("-----BEGIN OPENSSH PRIVATE KEY-----"),
            None,
        )
    }

    #[test]
    fn key_passphrase_set_and_cleared() {
        let mut v = VaultData::default();
        v.add_key(key("a", "a"));
        let id = KeyId::new("a").unwrap();
        v.set_key_passphrase(&id, Some(Secret::new("pw")));
        assert_eq!(
            v.key(&id).unwrap().passphrase.as_ref().unwrap().expose(),
            "pw"
        );
        v.set_key_passphrase(&id, Some(Secret::new("")));
        assert!(v.key(&id).unwrap().passphrase.is_none());
        v.set_key_public(&id, "ssh-ed25519 BBBB".into());
        assert_eq!(v.key(&id).unwrap().public_key, "ssh-ed25519 BBBB");
    }

    #[test]
    fn host_key_passphrase_keeps_password() {
        let mut v = VaultData::default();
        let host = HostKey::Saved(3);
        v.set_credential(&host, Some(Secret::new("pw")), None, None);
        v.set_host_key_passphrase(&host, Secret::new("pp"));
        let c = v.credential(&host).unwrap();
        assert_eq!(c.password.as_ref().unwrap().expose(), "pw");
        assert_eq!(c.key_passphrase.as_ref().unwrap().expose(), "pp");

        // Anahtarlıktan anahtar kullanan hostta anahtarın parolası yazılır.
        v.add_key(key("a", "a"));
        let id = KeyId::new("a").unwrap();
        let other = HostKey::Saved(4);
        v.set_credential(&other, None, Some(id.clone()), None);
        v.set_host_key_passphrase(&other, Secret::new("kp"));
        assert_eq!(
            v.key(&id).unwrap().passphrase.as_ref().unwrap().expose(),
            "kp"
        );
        assert!(v.credential(&other).unwrap().key_passphrase.is_none());
    }

    #[test]
    fn secret_is_not_printed() {
        let s = Secret::new("hunter2");
        assert_eq!(format!("{s:?}"), "Secret(***)");
        let c = Credential {
            host: "s:1".into(),
            password: Some(s),
            key: None,
            key_passphrase: None,
        };
        assert!(!format!("{c:?}").contains("hunter2"));
    }

    #[test]
    fn key_id_validation() {
        assert!(KeyId::new("0a1b-2C").is_ok());
        assert!(KeyId::new("../x").is_err());
        assert!(KeyId::new("").is_err());
    }

    #[test]
    fn credentials_follow_keys_and_hosts() {
        let mut v = VaultData::default();
        v.add_key(key("aa", "İş"));
        v.add_key(key("bb", "ev"));
        assert_eq!(
            v.keys().iter().map(|k| k.id.as_str()).collect::<Vec<_>>(),
            ["bb", "aa"]
        );
        let host = HostKey::Saved(1);
        v.set_credential(&host, Some(Secret::new("p")), KeyId::new("aa").ok(), None);
        assert_eq!(v.key_usage(&KeyId::new("aa").unwrap()), 1);
        assert_eq!(
            v.key_users(&KeyId::new("aa").unwrap()),
            std::slice::from_ref(&host)
        );
        // Olmayan anahtar seçilemez.
        let other = HostKey::Saved(2);
        v.set_credential(&other, None, KeyId::new("cc").ok(), None);
        assert!(v.credential(&other).is_none());
        // Anahtar silinince parola kalır.
        v.remove_key(&KeyId::new("aa").unwrap());
        let c = v.credential(&host).unwrap();
        assert!(c.key.is_none());
        assert_eq!(c.password.as_ref().unwrap().expose(), "p");
        // Boş parola kaydı siler.
        v.set_credential(&host, Some(Secret::new("")), None, None);
        assert!(v.credential(&host).is_none());
        // Dosya anahtarının parolası tek başına da saklanır; anahtarlıktan
        // anahtar seçiliyse atılır.
        v.set_credential(&host, None, None, Some(Secret::new("pp")));
        assert!(v.credential(&host).unwrap().key_passphrase.is_some());
        v.add_key(key("aa", "İş"));
        v.set_credential(&host, None, KeyId::new("aa").ok(), Some(Secret::new("pp")));
        assert!(v.credential(&host).unwrap().key_passphrase.is_none());
        v.set_credential(&host, None, None, None);
        assert!(v.credential(&host).is_none());
    }

    #[test]
    fn move_credential_on_import() {
        let mut v = VaultData::default();
        let from = HostKey::from_token("c:web").unwrap();
        let to = HostKey::Saved(7);
        v.set_credential(&from, Some(Secret::new("p")), None, None);
        v.move_credential(&from, &to);
        assert!(v.credential(&from).is_none());
        assert!(v.credential(&to).is_some());
    }

    #[test]
    fn sanitize_drops_broken_entries() {
        let text = r#"
            schema_version = 1
            [[credentials]]
            host = "x:bogus"
            password = "p"
            [[credentials]]
            host = "s:1"
            key = "ff"
            [[credentials]]
            host = "s:2"
            password = "q"
        "#;
        let v: VaultData = toml::from_str::<VaultData>(text).unwrap().sanitized();
        assert!(v.credential(&HostKey::Saved(1)).is_none());
        assert!(v.credential(&HostKey::Saved(2)).is_some());
    }
}
