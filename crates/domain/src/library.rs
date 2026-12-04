//! Hostlara uygulamanın eklediği bilgiler: favori ve grup.
//!
//! `~/.ssh/config`e yazılmaz (ADR 0004); kayıtlar host adına (alias) bağlıdır.
//! Config'ten geçici olarak kaldırılan hostların kaydı silinmez; host geri
//! gelince favori/grup bilgisi de geri gelir.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::validate::{HostAlias, ValidationError};

/// Grup adı: baştaki/sondaki boşluk kırpılır; boş olamaz, en fazla 64
/// karakterdir, kontrol karakteri içeremez. Yalnızca gösterilir, hiçbir
/// komuta girmez.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GroupName(String);

impl GroupName {
    pub const MAX_LEN: usize = 64;

    pub fn new(s: &str) -> Result<Self, ValidationError> {
        let s = s.trim();
        if s.is_empty() {
            return Err(ValidationError::Empty);
        }
        if s.chars().count() > Self::MAX_LEN {
            return Err(ValidationError::TooLong { max: Self::MAX_LEN });
        }
        if let Some(c) = s.chars().find(|c| c.is_control()) {
            return Err(ValidationError::InvalidChar(c));
        }
        Ok(Self(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GroupName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Gruplar büyük/küçük harf duyarsız alfabetik sıralanır.
impl Ord for GroupName {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .to_lowercase()
            .cmp(&other.0.to_lowercase())
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for GroupName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Bir host'un ızgarada göründüğü bölüm. Sıralama ekrandaki sıradır:
/// Favoriler, gruplar (alfabetik), Diğer.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Favorites,
    Group(GroupName),
    Ungrouped,
}

impl Section {
    pub fn title(&self) -> String {
        match self {
            Section::Favorites => "Favoriler".into(),
            Section::Group(g) => g.to_string(),
            Section::Ungrouped => "Diğer".into(),
        }
    }
}

/// Tek bir host'un kaydı (dosyadaki biçim).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostMeta {
    pub favorite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
}

impl HostMeta {
    pub fn group(&self) -> Option<GroupName> {
        self.group.as_deref().and_then(|g| GroupName::new(g).ok())
    }

    fn is_default(&self) -> bool {
        *self == HostMeta::default()
    }
}

/// Tüm hostların kayıtları (`hosts.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostLibrary {
    pub schema_version: u32,
    hosts: BTreeMap<String, HostMeta>,
}

impl Default for HostLibrary {
    fn default() -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            hosts: BTreeMap::new(),
        }
    }
}

impl HostLibrary {
    pub const CURRENT_VERSION: u32 = 1;

    pub fn meta(&self, alias: &HostAlias) -> HostMeta {
        self.hosts.get(alias.as_str()).cloned().unwrap_or_default()
    }

    pub fn is_favorite(&self, alias: &HostAlias) -> bool {
        self.meta(alias).favorite
    }

    pub fn set_favorite(&mut self, alias: &HostAlias, favorite: bool) {
        self.edit(alias, |m| m.favorite = favorite);
    }

    pub fn set_group(&mut self, alias: &HostAlias, group: Option<GroupName>) {
        self.edit(alias, |m| m.group = group.map(|g| g.0));
    }

    /// Kullanılan tüm gruplar, sıralı ve tekrarsız.
    pub fn groups(&self) -> Vec<GroupName> {
        let mut groups: Vec<GroupName> = self.hosts.values().filter_map(HostMeta::group).collect();
        groups.sort();
        groups.dedup();
        groups
    }

    /// Host'un ızgaradaki bölümü: favoriyse Favoriler, değilse grubu, yoksa Diğer.
    pub fn section(&self, alias: &HostAlias) -> Section {
        let meta = self.meta(alias);
        if meta.favorite {
            Section::Favorites
        } else {
            meta.group().map_or(Section::Ungrouped, Section::Group)
        }
    }

    /// Dosyadan okunan veriyi temizler: geçersiz host adları ve grup adları
    /// atılır, grup adları kırpılır, boş kayıtlar silinir.
    pub fn sanitized(mut self) -> Self {
        let hosts = std::mem::take(&mut self.hosts);
        self.hosts = hosts
            .into_iter()
            .filter(|(alias, _)| HostAlias::new(alias.as_str()).is_ok())
            .map(|(alias, mut meta)| {
                meta.group = meta.group().map(|g| g.0);
                (alias, meta)
            })
            .filter(|(_, meta)| !meta.is_default())
            .collect();
        self
    }

    fn edit(&mut self, alias: &HostAlias, f: impl FnOnce(&mut HostMeta)) {
        let meta = self.hosts.entry(alias.to_string()).or_default();
        f(meta);
        // Dosya, yalnızca bir şey ifade eden kayıtları tutsun.
        if meta.is_default() {
            self.hosts.remove(alias.as_str());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alias(s: &str) -> HostAlias {
        HostAlias::new(s).unwrap()
    }

    fn group(s: &str) -> GroupName {
        GroupName::new(s).unwrap()
    }

    #[test]
    fn group_name_validation() {
        assert_eq!(group("  Üretim  ").as_str(), "Üretim");
        assert!(GroupName::new("   ").is_err());
        assert!(GroupName::new("a\u{1b}[31m").is_err());
        assert!(GroupName::new(&"x".repeat(65)).is_err());
    }

    #[test]
    fn sections_follow_favorite_then_group() {
        let mut lib = HostLibrary::default();
        let web = alias("web");
        assert_eq!(lib.section(&web), Section::Ungrouped);
        lib.set_group(&web, Some(group("Prod")));
        assert_eq!(lib.section(&web), Section::Group(group("Prod")));
        lib.set_favorite(&web, true);
        assert_eq!(lib.section(&web), Section::Favorites);
        lib.set_favorite(&web, false);
        assert_eq!(lib.section(&web), Section::Group(group("Prod")));
    }

    #[test]
    fn section_order_is_favorites_groups_other() {
        let mut v = vec![
            Section::Ungrouped,
            Section::Group(group("zeta")),
            Section::Favorites,
            Section::Group(group("Alfa")),
        ];
        v.sort();
        assert_eq!(
            v,
            [
                Section::Favorites,
                Section::Group(group("Alfa")),
                Section::Group(group("zeta")),
                Section::Ungrouped
            ]
        );
    }

    #[test]
    fn default_entries_are_removed() {
        let mut lib = HostLibrary::default();
        let web = alias("web");
        lib.set_favorite(&web, true);
        lib.set_favorite(&web, false);
        assert_eq!(lib, HostLibrary::default());
    }

    #[test]
    fn groups_are_sorted_and_unique() {
        let mut lib = HostLibrary::default();
        lib.set_group(&alias("a"), Some(group("db")));
        lib.set_group(&alias("b"), Some(group("Web")));
        lib.set_group(&alias("c"), Some(group("db")));
        assert_eq!(lib.groups(), [group("db"), group("Web")]);
    }

    #[test]
    fn sanitize_drops_invalid_data() {
        let lib: HostLibrary = toml::from_str(
            r#"
            [hosts."-evil"]
            favorite = true
            [hosts.web]
            group = "  Prod "
            [hosts.db]
            group = ""
            [hosts.empty]
            "#,
        )
        .unwrap();
        let lib = lib.sanitized();
        assert!(!lib.is_favorite(&alias("evil")));
        assert_eq!(lib.meta(&alias("web")).group(), Some(group("Prod")));
        assert_eq!(lib.hosts.len(), 1);
    }

    #[test]
    fn toml_round_trip() {
        let mut lib = HostLibrary::default();
        lib.set_favorite(&alias("web"), true);
        lib.set_group(&alias("db"), Some(group("Veritabanı")));
        let text = toml::to_string_pretty(&lib).unwrap();
        let back: HostLibrary = toml::from_str(&text).unwrap();
        assert_eq!(back.sanitized(), lib);
    }
}
