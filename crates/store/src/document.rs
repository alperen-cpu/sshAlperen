//! Sürümlü TOML belgelerinin kalıcılığı (`settings.toml`, `hosts.toml`, …).
//!
//! Tüm belgeler aynı kuralları izler:
//! - dosya yoksa varsayılan döner, dosya kendiliğinden oluşturulmaz;
//! - okunan her değer `sanitized()` edilir;
//! - bozuk, güvensiz izinli ya da daha yeni bir sürümün yazdığı dosya
//!   **asla üzerine yazılmaz**;
//! - yazma atomiktir ve `0600` izinlidir (`secure_fs`).
//!
//! Yeni bir belge türü: `domain`de modeli, burada `Versioned` uygulaması.

use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use domain::{HostLibrary, OpenSessions, Settings, SnippetLibrary};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{StoreError, paths, secure_fs};

/// Kalıcı bir belge türü.
pub trait Versioned: Serialize + DeserializeOwned + Default + Clone {
    /// Yapılandırma dizinindeki dosya adı.
    const FILE_NAME: &'static str;
    /// Bu sürümün yazdığı ve okuyabildiği en yüksek şema sürümü.
    const CURRENT_VERSION: u32;
    fn schema_version(&self) -> u32;
    fn set_schema_version(&mut self, version: u32);
    /// Değerleri geçerli aralıklara çeker; dosyadan okunan her belge bundan geçer.
    fn sanitized(self) -> Self;
    /// Uygulama içindeki bir düzenlemeden sonra: varsayılanı tam
    /// [`Versioned::sanitized`]; büyük belgeler daha hafifini verebilir.
    fn normalized(self) -> Self {
        self.sanitized()
    }
    /// Yeni kayıt numaralarının cihaza özgü rastgele tohumu (ADR 0027);
    /// numaralı kaydı olmayan belgelerde bir şey yapmaz.
    fn set_id_seed(&mut self, _seed: u64) {}
}

impl Versioned for Settings {
    const FILE_NAME: &'static str = "settings.toml";
    const CURRENT_VERSION: u32 = Settings::CURRENT_VERSION;
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
    fn set_schema_version(&mut self, version: u32) {
        self.schema_version = version;
    }
    fn sanitized(self) -> Self {
        Settings::sanitized(self)
    }
}

impl Versioned for HostLibrary {
    const FILE_NAME: &'static str = "hosts.toml";
    const CURRENT_VERSION: u32 = HostLibrary::CURRENT_VERSION;
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
    fn set_schema_version(&mut self, version: u32) {
        self.schema_version = version;
    }
    fn sanitized(self) -> Self {
        HostLibrary::sanitized(self)
    }
    fn normalized(self) -> Self {
        HostLibrary::normalized(self)
    }
    fn set_id_seed(&mut self, seed: u64) {
        HostLibrary::set_id_seed(self, seed);
    }
}

impl Versioned for SnippetLibrary {
    const FILE_NAME: &'static str = "snippets.toml";
    const CURRENT_VERSION: u32 = SnippetLibrary::CURRENT_VERSION;
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
    fn set_schema_version(&mut self, version: u32) {
        self.schema_version = version;
    }
    fn sanitized(self) -> Self {
        SnippetLibrary::sanitized(self)
    }
    fn set_id_seed(&mut self, seed: u64) {
        SnippetLibrary::set_id_seed(self, seed);
    }
}

impl Versioned for OpenSessions {
    const FILE_NAME: &'static str = "sessions.toml";
    const CURRENT_VERSION: u32 = OpenSessions::CURRENT_VERSION;
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
    fn set_schema_version(&mut self, version: u32) {
        self.schema_version = version;
    }
    fn sanitized(self) -> Self {
        OpenSessions::sanitized(self)
    }
}

pub type SettingsStore = TomlStore<Settings>;
pub type LibraryStore = TomlStore<HostLibrary>;

#[derive(Debug, Clone)]
pub struct TomlStore<T> {
    path: PathBuf,
    _doc: PhantomData<fn() -> T>,
}

impl<T: Versioned> TomlStore<T> {
    /// Standart konumdaki depo: `~/.config/sshalperen/<FILE_NAME>`.
    pub fn open_default() -> Result<Self, StoreError> {
        Ok(Self::at(paths::config_dir()?.join(T::FILE_NAME)))
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            _doc: PhantomData,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Belgeyi okur. Dosya yoksa varsayılan döner. Hatalı dosyada hata döner;
    /// çağıran varsayılanla devam edip kullanıcıyı uyarır.
    pub fn load(&self) -> Result<T, StoreError> {
        let Some(text) = secure_fs::read_private(&self.path)? else {
            return Ok(T::default());
        };
        let doc = self.parse(&text)?;
        self.check_version(doc.schema_version())?;
        Ok(doc.sanitized())
    }

    /// Belgeyi atomik olarak yazar. Mevcut dosya okunamıyorsa (bozuk, güvensiz
    /// izinli ya da daha yeni bir sürümün yazdığı) yazmayı **reddeder**:
    /// kullanıcının dosyası hiçbir koşulda sessizce ezilmez.
    pub fn save(&self, doc: &T) -> Result<(), StoreError> {
        if let Some(text) = secure_fs::read_private(&self.path)? {
            let existing = self.parse(&text)?;
            self.check_version(existing.schema_version())?;
        }
        let mut doc = doc.clone();
        doc.set_schema_version(T::CURRENT_VERSION);
        let text =
            toml::to_string_pretty(&doc).map_err(|e| StoreError::Serialize(e.to_string()))?;
        secure_fs::write_private_atomic(&self.path, text.as_bytes())
    }

    fn parse(&self, text: &str) -> Result<T, StoreError> {
        toml::from_str(text).map_err(|e| StoreError::Parse {
            path: self.path.clone(),
            message: e.to_string(),
        })
    }

    fn check_version(&self, found: u32) -> Result<(), StoreError> {
        if found > T::CURRENT_VERSION {
            return Err(StoreError::UnsupportedVersion {
                path: self.path.clone(),
                found,
                supported: T::CURRENT_VERSION,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn store() -> (tempfile::TempDir, SettingsStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(dir.path().join("app").join(Settings::FILE_NAME));
        (dir, store)
    }

    fn write_raw(store: &SettingsStore, text: &str) {
        secure_fs::write_private_atomic(store.path(), text.as_bytes()).unwrap();
    }

    #[test]
    fn missing_file_gives_defaults_without_creating_it() {
        let (_dir, store) = store();
        assert_eq!(store.load().unwrap(), Settings::default());
        assert!(!store.path().exists());
    }

    #[test]
    fn round_trip() {
        let (_dir, store) = store();
        let mut s = Settings::default();
        s.terminal.font = Some("Monospace 12".into());
        store.save(&s).unwrap();
        assert_eq!(store.load().unwrap(), s);
        assert_eq!(
            fs::metadata(store.path()).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn invalid_file_is_an_error_and_left_untouched() {
        let (_dir, store) = store();
        write_raw(&store, "this is = = not toml");
        assert!(matches!(store.load(), Err(StoreError::Parse { .. })));
        assert!(matches!(
            store.save(&Settings::default()),
            Err(StoreError::Parse { .. })
        ));
        assert_eq!(
            fs::read_to_string(store.path()).unwrap(),
            "this is = = not toml"
        );
    }

    #[test]
    fn newer_schema_is_never_overwritten() {
        let (_dir, store) = store();
        write_raw(&store, "schema_version = 99\n");
        assert!(matches!(
            store.load(),
            Err(StoreError::UnsupportedVersion { found: 99, .. })
        ));
        assert!(matches!(
            store.save(&Settings::default()),
            Err(StoreError::UnsupportedVersion { .. })
        ));
        assert_eq!(
            fs::read_to_string(store.path()).unwrap(),
            "schema_version = 99\n"
        );
    }

    #[test]
    fn insecure_existing_file_blocks_save() {
        let (_dir, store) = store();
        write_raw(&store, "schema_version = 1\n");
        fs::set_permissions(store.path(), fs::Permissions::from_mode(0o666)).unwrap();
        assert!(matches!(
            store.save(&Settings::default()),
            Err(StoreError::InsecurePermissions { .. })
        ));
    }

    #[test]
    fn loaded_values_are_sanitized() {
        let (_dir, store) = store();
        write_raw(&store, "[terminal]\nscrollback_lines = 4000000000\n");
        assert_eq!(store.load().unwrap().terminal.scrollback_lines, 100_000);
    }

    #[test]
    fn library_round_trip_uses_its_own_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = LibraryStore::at(dir.path().join(<HostLibrary as Versioned>::FILE_NAME));
        let web = domain::HostKey::Config(domain::HostAlias::new("web").unwrap());
        let mut lib = HostLibrary::default();
        lib.set_favorite(&web, true);
        store.save(&lib).unwrap();
        assert_eq!(store.load().unwrap(), lib);
        assert!(store.path().ends_with("hosts.toml"));
    }
}
