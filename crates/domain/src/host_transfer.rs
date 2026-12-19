//! Hostları dışa/içe aktarma (ADR 0025): başka bilgisayara taşımak ya da
//! ekiple paylaşmak için. Yalnızca uygulamada kayıtlı hostlar; parola ve
//! anahtarlar **yazılmaz** (kasada kalır, ADR 0007). Dosya JSON'dur.
//!
//! İçe aktarırken her alan form doğrulamasından geçer (`HostDraft`,
//! `GroupName`, `TagName`, `PortForward`); geçersiz host atlanır, aynı host
//! (ad, adres, kullanıcı, port aynı) ikinci kez eklenmez.

use serde::{Deserialize, Serialize};

use crate::forward::PortForward;
use crate::library::{GroupName, HostDraft, HostLibrary, HostMeta, TagName};

/// Dosyanın türü; başka JSON dosyaları reddedilir.
pub const FORMAT: &str = "sshalperen-hosts";
pub const VERSION: u32 = 1;
/// Bir dosyadaki en çok host.
pub const MAX_HOSTS: usize = 10_000;
/// Önerilen dosya uzantısı.
pub const EXTENSION: &str = "json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostExport {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub hosts: Vec<ExportedHost>,
}

/// Bir host: bağlantı ve düzen bilgisi; gizli bilgi yok.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportedHost {
    pub label: String,
    pub hostname: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Anahtar dosyasının yolu (içeriği değil).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub identity_file: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub jump: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransferError {
    #[error("dosya okunamadı: {0}")]
    Parse(String),
    #[error("sshAlperen host dosyası değil")]
    WrongFormat,
    #[error("dosya daha yeni bir sürümle yazılmış (sürüm {0})")]
    TooNew(u32),
    #[error("dosyada en çok {MAX_HOSTS} host olabilir")]
    TooMany,
}

/// İçe aktarmanın sonucu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub added: usize,
    /// Kütüphanede zaten olan.
    pub existing: usize,
    /// Doğrulamadan geçmeyen.
    pub invalid: usize,
}

impl HostExport {
    /// Kütüphanedeki kayıtlı hostlar (eklenme sırasıyla).
    pub fn from_library(library: &HostLibrary) -> Self {
        let hosts = library
            .saved_hosts()
            .iter()
            .filter_map(|host| {
                let conn = host.connection()?;
                let draft = host.draft();
                let meta = host.meta();
                Some(ExportedHost {
                    label: draft.label,
                    hostname: draft.hostname,
                    user: draft.user,
                    port: conn.port.map(|p| p.get()),
                    identity_file: draft.identity,
                    jump: draft.jump,
                    group: meta.group().map(|g| g.to_string()),
                    tags: meta.tags().iter().map(ToString::to_string).collect(),
                    favorite: meta.favorite,
                    forwards: meta.forwards().iter().map(ToString::to_string).collect(),
                })
            })
            .collect();
        Self {
            format: FORMAT.into(),
            version: VERSION,
            hosts,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    pub fn from_json(text: &str) -> Result<Self, TransferError> {
        let doc: Self =
            serde_json::from_str(text).map_err(|e| TransferError::Parse(e.to_string()))?;
        if doc.format != FORMAT {
            return Err(TransferError::WrongFormat);
        }
        if doc.version > VERSION {
            return Err(TransferError::TooNew(doc.version));
        }
        if doc.hosts.len() > MAX_HOSTS {
            return Err(TransferError::TooMany);
        }
        Ok(doc)
    }

    /// Hostları kütüphaneye ekler.
    pub fn import_into(&self, library: &mut HostLibrary) -> ImportReport {
        let mut report = ImportReport::default();
        for host in &self.hosts {
            let draft = HostDraft {
                label: host.label.clone(),
                hostname: host.hostname.clone(),
                user: host.user.clone(),
                port: host.port.map(|p| p.to_string()).unwrap_or_default(),
                identity: host.identity_file.clone(),
                jump: host.jump.clone(),
            };
            let Ok(conn) = draft.validate() else {
                report.invalid += 1;
                continue;
            };
            if library.has_saved(&conn) {
                report.existing += 1;
                continue;
            }
            let group = host.group.as_deref().and_then(|g| GroupName::new(g).ok());
            let tags = host
                .tags
                .iter()
                .filter_map(|t| TagName::new(t).ok())
                .collect();
            let mut meta = HostMeta::new(host.favorite, group, tags);
            let forwards: Vec<PortForward> = host
                .forwards
                .iter()
                .filter_map(|f| PortForward::parse(f).ok())
                .collect();
            meta.set_forwards(&forwards);
            library.add_saved(conn, meta);
            report.added += 1;
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(label: &str, host: &str, user: &str) -> HostDraft {
        HostDraft {
            label: label.into(),
            hostname: host.into(),
            user: user.into(),
            port: "2222".into(),
            ..HostDraft::default()
        }
    }

    #[test]
    fn round_trip_without_secrets_and_skips_duplicates() {
        let mut lib = HostLibrary::default();
        let mut meta = HostMeta::new(
            true,
            Some(GroupName::new("Üretim").unwrap()),
            vec![TagName::new("prod").unwrap()],
        );
        meta.set_forwards(&[PortForward::parse("L 8080:localhost:80").unwrap()]);
        meta.vault = true;
        lib.add_saved(
            draft("web-1", "10.0.0.5", "deploy").validate().unwrap(),
            meta,
        );
        let json = HostExport::from_library(&lib).to_json();
        assert!(json.contains("\"format\": \"sshalperen-hosts\""));
        assert!(!json.contains("vault"));

        let doc = HostExport::from_json(&json).unwrap();
        let mut other = HostLibrary::default();
        let report = doc.import_into(&mut other);
        assert_eq!(
            report,
            ImportReport {
                added: 1,
                existing: 0,
                invalid: 0
            }
        );
        let back = HostExport::from_library(&other);
        assert_eq!(back.hosts, doc.hosts);
        assert_eq!(other.groups().len(), 1);
        // İkinci kez: aynı host eklenmez.
        assert_eq!(doc.import_into(&mut other).existing, 1);
    }

    #[test]
    fn rejects_foreign_and_invalid_input() {
        assert!(matches!(
            HostExport::from_json("{}"),
            Err(TransferError::Parse(_))
        ));
        assert_eq!(
            HostExport::from_json(r#"{"format":"baska","version":1}"#),
            Err(TransferError::WrongFormat)
        );
        assert_eq!(
            HostExport::from_json(r#"{"format":"sshalperen-hosts","version":9}"#),
            Err(TransferError::TooNew(9))
        );
        let doc = HostExport::from_json(
            r#"{"format":"sshalperen-hosts","version":1,"hosts":[
                {"label":"kötü","hostname":"-oProxyCommand=x"},
                {"label":"iyi","hostname":"db.internal","tags":["ok","kötü etiket?"],
                 "group":"","forwards":["bozuk"]}]}"#,
        )
        .unwrap();
        let mut lib = HostLibrary::default();
        let report = doc.import_into(&mut lib);
        assert_eq!(
            report,
            ImportReport {
                added: 1,
                existing: 0,
                invalid: 1
            }
        );
        assert!(lib.groups().is_empty());
    }
}
