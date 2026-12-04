//! `settings.toml` kalıcılığı.

use std::path::{Path, PathBuf};

use domain::Settings;

use crate::{StoreError, paths, secure_fs};

#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub const FILE_NAME: &str = "settings.toml";

    /// Standart konumdaki (`~/.config/sshalperen/settings.toml`) depo.
    pub fn open_default() -> Result<Self, StoreError> {
        Ok(Self::at(paths::config_dir()?.join(Self::FILE_NAME)))
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Ayarları okur. Dosya yoksa varsayılanlar döner; dosya hiçbir zaman
    /// kendiliğinden oluşturulmaz. Hatalı dosya **üzerine yazılmaz**: hata
    /// döner, çağıran varsayılanlarla devam edip kullanıcıyı uyarır.
    pub fn load(&self) -> Result<Settings, StoreError> {
        let Some(text) = secure_fs::read_private(&self.path)? else {
            return Ok(Settings::default());
        };
        let settings: Settings = toml::from_str(&text).map_err(|e| StoreError::Parse {
            path: self.path.clone(),
            message: e.to_string(),
        })?;
        self.check_version(settings.schema_version)?;
        Ok(settings.sanitized())
    }

    /// Ayarları atomik olarak yazar. Mevcut dosya okunamıyorsa (bozuk, güvensiz
    /// izinli ya da daha yeni bir sürümün yazdığı) yazmayı **reddeder**:
    /// kullanıcının dosyası hiçbir koşulda sessizce ezilmez.
    pub fn save(&self, settings: &Settings) -> Result<(), StoreError> {
        if let Some(text) = secure_fs::read_private(&self.path)? {
            let existing: Settings = toml::from_str(&text).map_err(|e| StoreError::Parse {
                path: self.path.clone(),
                message: e.to_string(),
            })?;
            self.check_version(existing.schema_version)?;
        }
        let mut settings = settings.clone();
        settings.schema_version = Settings::CURRENT_VERSION;
        let text =
            toml::to_string_pretty(&settings).map_err(|e| StoreError::Serialize(e.to_string()))?;
        secure_fs::write_private_atomic(&self.path, text.as_bytes())
    }

    fn check_version(&self, found: u32) -> Result<(), StoreError> {
        if found > Settings::CURRENT_VERSION {
            return Err(StoreError::UnsupportedVersion {
                path: self.path.clone(),
                found,
                supported: Settings::CURRENT_VERSION,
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
        let store = SettingsStore::at(dir.path().join("app").join(SettingsStore::FILE_NAME));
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
}
