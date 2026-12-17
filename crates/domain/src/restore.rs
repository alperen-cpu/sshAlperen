//! Kapanışta açık olan oturumlar (ADR 0016): bir sonraki açılışta "Geri
//! aç" ile aynı sekmeler ve bölmeler yeniden açılır. Kalıcılık `store`un
//! işidir (`sessions.toml`).
//!
//! Yalnızca **nereye** bağlanıldığı saklanır: yerel kabuk, host kimliği ya da
//! elle yazılan adres. Terminal içeriği, komut geçmişi, parola saklanmaz.
//! Geri açma kendiliğinden olmaz; kullanıcı ister.

use serde::{Deserialize, Serialize};

use crate::library::HostKey;
use crate::session::{Destination, SessionSpec};
use crate::validate::HostAlias;

/// Saklanan en çok sekme ve sekme başına bölme.
pub const MAX_TABS: usize = 30;
pub const MAX_PANES: usize = 8;

/// Bir bölmede ne açıktı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneRef {
    Local,
    /// Kayıtlı ya da config hostu (kart).
    Host(HostKey),
    /// Hızlı bağlanma: config'teki ad.
    Alias(HostAlias),
    /// Hızlı bağlanma: elle yazılan adres.
    Address(Destination),
}

impl PaneRef {
    /// Oturumdan; kaydedilemeyecek bir şey yoktur.
    pub fn of(spec: &SessionSpec) -> Self {
        match spec {
            SessionSpec::LocalShell => PaneRef::Local,
            SessionSpec::Ssh {
                host: Some(key), ..
            } => PaneRef::Host(key.clone()),
            SessionSpec::Ssh {
                destination: Destination::Alias(alias),
                ..
            } => PaneRef::Alias(alias.clone()),
            SessionSpec::Ssh { destination, .. } => PaneRef::Address(destination.clone()),
        }
    }

    /// Dosyadaki biçim: `local`, `host:<kimlik>`, `alias:<ad>`, `addr:<adres>`.
    pub fn encode(&self) -> String {
        match self {
            PaneRef::Local => "local".to_string(),
            PaneRef::Host(key) => format!("host:{}", key.token()),
            PaneRef::Alias(alias) => format!("alias:{alias}"),
            PaneRef::Address(Destination::Alias(alias)) => format!("alias:{alias}"),
            PaneRef::Address(Destination::Address { user, host, port }) => {
                let mut s = "addr:".to_string();
                if let Some(u) = user {
                    s.push_str(&format!("{u}@"));
                }
                // IPv6 adreste port ayrımı köşeli parantezle (`parse_address`).
                let h = host.as_str();
                match (h.contains(':'), port) {
                    (true, Some(p)) => s.push_str(&format!("[{h}]:{p}")),
                    (false, Some(p)) => s.push_str(&format!("{h}:{p}")),
                    (_, None) => s.push_str(h),
                }
                s
            }
        }
    }

    /// Dosyadan okunan metin; geçersizse `None` (her değer yeniden doğrulanır).
    pub fn decode(s: &str) -> Option<Self> {
        if s == "local" {
            return Some(PaneRef::Local);
        }
        if let Some(token) = s.strip_prefix("host:") {
            return HostKey::from_token(token).map(PaneRef::Host);
        }
        if let Some(alias) = s.strip_prefix("alias:") {
            return HostAlias::new(alias).ok().map(PaneRef::Alias);
        }
        let addr = s.strip_prefix("addr:")?;
        Destination::parse_address(addr).ok().map(PaneRef::Address)
    }
}

/// Kapanıştaki sekmeler; her sekme bölmelerinin listesi (soldan/üstten).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenSessions {
    pub schema_version: u32,
    tabs: Vec<Vec<String>>,
}

impl Default for OpenSessions {
    fn default() -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            tabs: Vec::new(),
        }
    }
}

impl OpenSessions {
    pub const CURRENT_VERSION: u32 = 1;

    pub fn from_tabs(tabs: &[Vec<PaneRef>]) -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            tabs: tabs
                .iter()
                .map(|panes| panes.iter().map(PaneRef::encode).collect())
                .collect(),
        }
        .sanitized()
    }

    pub fn tabs(&self) -> Vec<Vec<PaneRef>> {
        self.tabs
            .iter()
            .map(|panes| panes.iter().filter_map(|p| PaneRef::decode(p)).collect())
            .filter(|panes: &Vec<PaneRef>| !panes.is_empty())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Geçersiz bölmeler ve boş sekmeler atılır, sınırlar uygulanır.
    pub fn sanitized(mut self) -> Self {
        self.tabs = self
            .tabs
            .into_iter()
            .map(|panes| {
                panes
                    .into_iter()
                    .filter_map(|p| PaneRef::decode(&p).map(|r| r.encode()))
                    .take(MAX_PANES)
                    .collect::<Vec<_>>()
            })
            .filter(|panes| !panes.is_empty())
            .take(MAX_TABS)
            .collect();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> PaneRef {
        PaneRef::Address(Destination::parse_address(s).expect("geçerli"))
    }

    #[test]
    fn pane_refs_round_trip() {
        let refs = [
            PaneRef::Local,
            PaneRef::Host(HostKey::Saved(7)),
            PaneRef::Host(HostKey::Config(HostAlias::new("web").expect("geçerli"))),
            PaneRef::Alias(HostAlias::new("db").expect("geçerli")),
            addr("root@10.0.0.1:2222"),
            addr("[fe80::1]:2200"),
            addr("fe80::2"),
        ];
        for r in refs {
            assert_eq!(
                PaneRef::decode(&r.encode()),
                Some(r.clone()),
                "{}",
                r.encode()
            );
        }
    }

    #[test]
    fn invalid_entries_are_dropped() {
        let text = r#"
            schema_version = 1
            tabs = [["local", "host:c:-oProxyCommand=x", "addr:-x@host"], ["bozuk"], []]
        "#;
        let doc: OpenSessions = toml::from_str(text).expect("okunur");
        let doc = doc.sanitized();
        assert_eq!(doc.tabs(), vec![vec![PaneRef::Local]]);
    }

    #[test]
    fn limits_apply() {
        let tabs = vec![vec![PaneRef::Local; MAX_PANES + 3]; MAX_TABS + 5];
        let doc = OpenSessions::from_tabs(&tabs);
        assert_eq!(doc.tabs().len(), MAX_TABS);
        assert!(doc.tabs().iter().all(|t| t.len() == MAX_PANES));
        assert!(OpenSessions::from_tabs(&[]).is_empty());
    }
}
