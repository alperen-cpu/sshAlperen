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

/// Bir sekmedeki bölme ağacı (ADR 0016 eki). Yapraklar sekmenin bölme
/// listesindeki sıradır. Dosyadaki biçim: `0`, `h(0,1)` (yan yana),
/// `v(h(0,1),2)` (alt alta). Bölme oranı saklanmaz (bölmeler ortalanır).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Layout {
    Pane(usize),
    Split {
        /// `true`: yan yana (dikey çizgi), `false`: alt alta.
        side_by_side: bool,
        start: Box<Layout>,
        end: Box<Layout>,
    },
}

impl Layout {
    pub fn encode(&self) -> String {
        match self {
            Layout::Pane(i) => i.to_string(),
            Layout::Split {
                side_by_side,
                start,
                end,
            } => format!(
                "{}({},{})",
                if *side_by_side { 'h' } else { 'v' },
                start.encode(),
                end.encode()
            ),
        }
    }

    /// `panes` bölmeli sekme için; her yaprak `0..panes` içinde tam bir kez
    /// geçmeli, yoksa `None` (bölme listesi değiştiyse düzen kullanılmaz).
    pub fn decode(s: &str, panes: usize) -> Option<Self> {
        if s.len() > 256 {
            return None;
        }
        let mut rest = s.as_bytes();
        let layout = parse(&mut rest, 0)?;
        if !rest.is_empty() {
            return None;
        }
        let mut seen = vec![false; panes];
        layout
            .leaves(&mut |i| match seen.get_mut(i) {
                Some(slot) if !*slot => {
                    *slot = true;
                    true
                }
                _ => false,
            })
            .then_some(())?;
        seen.iter().all(|s| *s).then_some(layout)
    }

    /// Yapraklar soldan sağa; `f` `false` dönerse durur ve `false`.
    pub fn leaves(&self, f: &mut impl FnMut(usize) -> bool) -> bool {
        match self {
            Layout::Pane(i) => f(*i),
            Layout::Split { start, end, .. } => start.leaves(f) && end.leaves(f),
        }
    }
}

fn parse(s: &mut &[u8], depth: usize) -> Option<Layout> {
    if depth > MAX_PANES {
        return None;
    }
    match s.first()? {
        b'0'..=b'9' => {
            let len = s.iter().take_while(|b| b.is_ascii_digit()).count();
            let index = std::str::from_utf8(&s[..len]).ok()?.parse().ok()?;
            *s = &s[len..];
            Some(Layout::Pane(index))
        }
        kind @ (b'h' | b'v') => {
            let side_by_side = *kind == b'h';
            *s = s.strip_prefix(&[*kind, b'('][..])?;
            let start = parse(s, depth + 1)?;
            *s = s.strip_prefix(b",")?;
            let end = parse(s, depth + 1)?;
            *s = s.strip_prefix(b")")?;
            Some(Layout::Split {
                side_by_side,
                start: Box::new(start),
                end: Box::new(end),
            })
        }
        _ => None,
    }
}

/// Kapanıştaki sekmeler; her sekme bölmelerinin listesi (soldan/üstten) ve
/// varsa bölme düzeni (`layouts`, sekmelerle aynı sırada; eski dosyada yok).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenSessions {
    pub schema_version: u32,
    tabs: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    layouts: Vec<String>,
    /// Kullanıcının bölmelere verdiği adlar (sekmelerle ve bölmelerle aynı
    /// sırada; `""` ad yok). Eski dosyada yok.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    names: Vec<Vec<String>>,
}

impl Default for OpenSessions {
    fn default() -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            tabs: Vec::new(),
            layouts: Vec::new(),
            names: Vec::new(),
        }
    }
}

impl OpenSessions {
    pub const CURRENT_VERSION: u32 = 1;

    pub fn from_tabs(tabs: &[Vec<PaneRef>]) -> Self {
        let tabs: Vec<(Vec<PaneRef>, Option<Layout>)> =
            tabs.iter().map(|t| (t.clone(), None)).collect();
        Self::from_tabs_with_layouts(&tabs)
    }

    pub fn from_tabs_with_layouts(tabs: &[(Vec<PaneRef>, Option<Layout>)]) -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            tabs: tabs
                .iter()
                .map(|(panes, _)| panes.iter().map(PaneRef::encode).collect())
                .collect(),
            layouts: tabs
                .iter()
                .map(|(_, l)| l.as_ref().map(Layout::encode).unwrap_or_default())
                .collect(),
            names: Vec::new(),
        }
        .sanitized()
    }

    /// Bölme adlarını ekler (`from_tabs_with_layouts`teki sırayla).
    pub fn with_names(mut self, names: &[Vec<Option<String>>]) -> Self {
        self.names = names
            .iter()
            .map(|tab| tab.iter().map(|n| n.clone().unwrap_or_default()).collect())
            .collect();
        self.sanitized()
    }

    /// `tabs_with_layouts`teki `tab`. sekmenin bölme adları (bölme sayısı kadar).
    pub fn names_of(&self, tab: usize) -> Vec<Option<String>> {
        let panes = self.tabs.get(tab).map_or(0, Vec::len);
        let names = self.names.get(tab);
        (0..panes)
            .map(|i| {
                names
                    .and_then(|n| n.get(i))
                    .and_then(|n| crate::validate::tab_label(n))
            })
            .collect()
    }

    pub fn tabs(&self) -> Vec<Vec<PaneRef>> {
        self.tabs_with_layouts()
            .into_iter()
            .map(|(t, _)| t)
            .collect()
    }

    /// Sekmeler ve geçerliyse düzenleri.
    pub fn tabs_with_layouts(&self) -> Vec<(Vec<PaneRef>, Option<Layout>)> {
        self.tabs
            .iter()
            .enumerate()
            .map(|(i, panes)| {
                let panes: Vec<PaneRef> = panes.iter().filter_map(|p| PaneRef::decode(p)).collect();
                let layout = self
                    .layouts
                    .get(i)
                    .and_then(|l| Layout::decode(l, panes.len()));
                (panes, layout)
            })
            .filter(|(panes, _)| !panes.is_empty())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Geçersiz bölmeler ve boş sekmeler atılır, sınırlar uygulanır. Bölmesi
    /// atılan sekmenin düzeni de atılır.
    pub fn sanitized(mut self) -> Self {
        let mut layouts = std::mem::take(&mut self.layouts).into_iter();
        let mut names = std::mem::take(&mut self.names).into_iter();
        let pairs: Vec<(Vec<String>, String, Vec<String>)> = std::mem::take(&mut self.tabs)
            .into_iter()
            .map(|panes| {
                let layout = layouts.next().unwrap_or_default();
                let tab_names = names.next().unwrap_or_default();
                let before = panes.len();
                let kept: Vec<String> = panes
                    .into_iter()
                    .filter_map(|p| PaneRef::decode(&p).map(|r| r.encode()))
                    .take(MAX_PANES)
                    .collect();
                let layout =
                    if kept.len() == before && Layout::decode(&layout, kept.len()).is_some() {
                        layout
                    } else {
                        String::new()
                    };
                // Bölme atıldıysa adlar kaymasın diye o sekmenin adları atılır.
                let tab_names: Vec<String> = if kept.len() == before {
                    (0..kept.len())
                        .map(|i| {
                            tab_names
                                .get(i)
                                .and_then(|n| crate::validate::tab_label(n))
                                .unwrap_or_default()
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                (kept, layout, tab_names)
            })
            .filter(|(panes, _, _)| !panes.is_empty())
            .take(MAX_TABS)
            .collect();
        let any_layout = pairs.iter().any(|(_, l, _)| !l.is_empty());
        let any_name = pairs
            .iter()
            .any(|(_, _, n)| n.iter().any(|x| !x.is_empty()));
        for (panes, layout, tab_names) in pairs {
            self.tabs.push(panes);
            if any_layout {
                self.layouts.push(layout);
            }
            if any_name {
                self.names.push(tab_names);
            }
        }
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
    fn layouts_round_trip_and_reject_bad_input() {
        let layout = Layout::Split {
            side_by_side: false,
            start: Box::new(Layout::Split {
                side_by_side: true,
                start: Box::new(Layout::Pane(0)),
                end: Box::new(Layout::Pane(1)),
            }),
            end: Box::new(Layout::Pane(2)),
        };
        assert_eq!(layout.encode(), "v(h(0,1),2)");
        assert_eq!(Layout::decode("v(h(0,1),2)", 3), Some(layout.clone()));
        for bad in [
            "v(h(0,1),2)x",
            "h(0,0)",
            "h(0,1)",
            "h(0,",
            "x",
            "",
            "h(0,3)",
        ] {
            assert_eq!(Layout::decode(bad, 3), None, "{bad}");
        }
        assert_eq!(Layout::decode("0", 1), Some(Layout::Pane(0)));

        let tabs = vec![
            (vec![PaneRef::Local; 3], Some(layout.clone())),
            (vec![PaneRef::Local], None),
        ];
        let doc = OpenSessions::from_tabs_with_layouts(&tabs);
        let text = toml::to_string(&doc).expect("yazılır");
        let back: OpenSessions = toml::from_str(&text).expect("okunur");
        assert_eq!(back.sanitized().tabs_with_layouts(), tabs);
    }

    #[test]
    fn layout_is_dropped_when_panes_are() {
        let text = r#"
            tabs = [["local", "bozuk", "local"]]
            layouts = ["h(0,h(1,2))"]
        "#;
        let doc: OpenSessions = toml::from_str(text).expect("okunur");
        assert_eq!(
            doc.sanitized().tabs_with_layouts(),
            vec![(vec![PaneRef::Local, PaneRef::Local], None)]
        );
    }

    #[test]
    fn limits_apply() {
        let tabs = vec![vec![PaneRef::Local; MAX_PANES + 3]; MAX_TABS + 5];
        let doc = OpenSessions::from_tabs(&tabs);
        assert_eq!(doc.tabs().len(), MAX_TABS);
        assert!(doc.tabs().iter().all(|t| t.len() == MAX_PANES));
        assert!(OpenSessions::from_tabs(&[]).is_empty());
    }

    #[test]
    fn pane_names_round_trip_and_survive_only_intact_tabs() {
        let doc =
            OpenSessions::from_tabs(&[vec![PaneRef::Local, addr("a@h")], vec![PaneRef::Local]])
                .with_names(&[vec![Some("canlı db".into()), None], vec![Some("  ".into())]]);
        let text = toml::to_string(&doc).expect("yazılır");
        let back: OpenSessions = toml::from_str::<OpenSessions>(&text)
            .expect("okunur")
            .sanitized();
        assert_eq!(back.names_of(0), vec![Some("canlı db".into()), None]);
        assert_eq!(back.names_of(1), vec![None]);
        // Bölmesi atılan sekmenin adları atılır (kaymasın).
        let text = r#"
            schema_version = 1
            tabs = [["local", "bozuk", "local"]]
            names = [["a", "b", "c"]]
        "#;
        let doc = toml::from_str::<OpenSessions>(text)
            .expect("okunur")
            .sanitized();
        assert_eq!(doc.names_of(0), vec![None, None]);
        // Ad alanı olmayan eski dosya.
        let old = toml::from_str::<OpenSessions>("schema_version = 1\ntabs = [[\"local\"]]\n")
            .expect("okunur")
            .sanitized();
        assert_eq!(old.names_of(0), vec![None]);
    }
}
