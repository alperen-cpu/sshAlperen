//! Host ekranının ne göstereceği: seçili görünüm + arama → gruplar ve hostlar.
//! Arayüz yalnızca sonucu çizer.
//!
//! Düzen (Termius gibi):
//! - Tüm hostlar: üstte gruplar (içindeki host sayısıyla), altta **tüm**
//!   hostlar; gruptaki hostlar hem burada hem grubun içinde görünür.
//! - Arama yapılırken gruplara bakılmaz; eşleşen tüm hostlar düz listelenir.
//! - Grup, favoriler, etiket görünümleri: yalnızca o hostlar.
//! - Son kullanılanlar: en son bağlanılan `RECENT_LIMIT` host, yeniden eskiye.

use crate::library::{GroupName, HostItem, TagName};

/// "Son kullanılanlar" görünümündeki en fazla host.
pub const RECENT_LIMIT: usize = 10;

/// Seçili görünüm.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum HostFilter {
    #[default]
    All,
    Favorites,
    Recent,
    Group(GroupName),
    Tag(TagName),
}

impl HostFilter {
    pub fn title(&self) -> String {
        match self {
            HostFilter::All => "Tüm hostlar".into(),
            HostFilter::Favorites => "Favoriler".into(),
            HostFilter::Recent => "Son kullanılanlar".into(),
            HostFilter::Group(g) => g.to_string(),
            HostFilter::Tag(t) => t.to_string(),
        }
    }

    pub fn matches(&self, item: &HostItem) -> bool {
        match self {
            HostFilter::All => true,
            HostFilter::Favorites => item.meta.favorite,
            HostFilter::Recent => item.meta.last_used().is_some(),
            HostFilter::Group(g) => item.meta.group().is_some_and(|x| x.same_as(g)),
            HostFilter::Tag(t) => item.meta.has_tag(t),
        }
    }

    pub fn count(&self, items: &[HostItem]) -> usize {
        let n = items.iter().filter(|i| self.matches(i)).count();
        match self {
            HostFilter::Recent => n.min(RECENT_LIMIT),
            _ => n,
        }
    }
}

/// Ekranda bir grup kutucuğu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSummary {
    pub name: GroupName,
    pub hosts: usize,
}

/// Ekranda görünecekler.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub groups: Vec<GroupSummary>,
    pub hosts: Vec<HostItem>,
}

impl Listing {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.hosts.is_empty()
    }
}

/// Görünüm ve aramaya göre listeyi üretir. `groups`: tüm gruplar (boşlar dahil).
pub fn arrange(
    items: &[HostItem],
    groups: &[GroupName],
    filter: &HostFilter,
    query: &str,
) -> Listing {
    let query = crate::library::prepare_query(query);
    let searching = !query.is_empty();
    let matching = |pred: &dyn Fn(&HostItem) -> bool| -> Vec<HostItem> {
        items
            .iter()
            .filter(|i| pred(i) && i.matches_prepared(&query))
            .cloned()
            .collect()
    };
    match filter {
        HostFilter::All if !searching => Listing {
            groups: {
                // Tek geçişte sayılır (grup × host karşılaştırması yerine).
                let mut counts: std::collections::HashMap<String, usize> =
                    std::collections::HashMap::new();
                for item in items {
                    if let Some(g) = item.meta.group() {
                        *counts.entry(g.as_str().to_lowercase()).or_default() += 1;
                    }
                }
                groups
                    .iter()
                    .map(|g| GroupSummary {
                        name: g.clone(),
                        hosts: counts
                            .get(&g.as_str().to_lowercase())
                            .copied()
                            .unwrap_or(0),
                    })
                    .collect()
            },
            hosts: matching(&|_| true),
        },
        HostFilter::Recent => {
            // Arama, en son kullanılan hostlar arasında yapılır.
            let mut recent: Vec<HostItem> = items
                .iter()
                .filter(|i| i.meta.last_used().is_some())
                .cloned()
                .collect();
            recent.sort_by_key(|a| std::cmp::Reverse(a.meta.last_used()));
            recent.truncate(RECENT_LIMIT);
            recent.retain(|i| i.matches_prepared(&query));
            Listing {
                groups: Vec::new(),
                hosts: recent,
            }
        }
        filter => Listing {
            groups: Vec::new(),
            hosts: matching(&|i| filter.matches(i)),
        },
    }
}

/// Son bağlantının ne kadar önce olduğu, listede gösterilecek kısa metin
/// (`then`, `now`: Unix saniyesi). Saat geri gitmişse "az önce" der.
pub fn last_used_text(then: u64, now: u64) -> String {
    const MIN: u64 = 60;
    const HOUR: u64 = 60 * MIN;
    const DAY: u64 = 24 * HOUR;
    let age = now.saturating_sub(then);
    match age {
        a if a < MIN => "az önce".into(),
        a if a < HOUR => format!("{} dk önce", a / MIN),
        a if a < DAY => format!("{} sa önce", a / HOUR),
        a if a < 2 * DAY => "dün".into(),
        a if a < 7 * DAY => format!("{} gün önce", a / DAY),
        a if a < 30 * DAY => format!("{} hafta önce", a / (7 * DAY)),
        a if a < 365 * DAY => format!("{} ay önce", a / (30 * DAY)),
        a => format!("{} yıl önce", a / (365 * DAY)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{HostKey, HostLibrary, HostMeta};
    use crate::{HostAlias, HostEntry};

    fn group(s: &str) -> GroupName {
        GroupName::new(s).unwrap()
    }

    fn library() -> (HostLibrary, Vec<HostItem>) {
        let mut lib = HostLibrary::default();
        let key = |s: &str| HostKey::Config(HostAlias::new(s).unwrap());
        lib.set_meta(&key("db"), HostMeta::new(true, None, vec![]));
        lib.set_meta(
            &key("web"),
            HostMeta::new(
                false,
                Some(group("Prod")),
                vec![TagName::new("http").unwrap()],
            ),
        );
        lib.add_group(&group("Boş"));
        let entries: Vec<HostEntry> = ["db", "web", "nas"]
            .iter()
            .map(|s| HostEntry::new(HostAlias::new(*s).unwrap()))
            .collect();
        let items = lib.items(&entries);
        (lib, items)
    }

    fn labels(listing: &Listing) -> Vec<&str> {
        listing.hosts.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn all_view_shows_groups_then_all_hosts() {
        let (lib, items) = library();
        let listing = arrange(&items, &lib.groups(), &HostFilter::All, "");
        assert_eq!(
            listing.groups,
            [
                GroupSummary {
                    name: group("Boş"),
                    hosts: 0
                },
                GroupSummary {
                    name: group("Prod"),
                    hosts: 1
                },
            ]
        );
        assert_eq!(labels(&listing), ["db", "nas", "web"]);
    }

    #[test]
    fn search_ignores_groups() {
        let (lib, items) = library();
        let listing = arrange(&items, &lib.groups(), &HostFilter::All, "we");
        assert!(listing.groups.is_empty());
        assert_eq!(labels(&listing), ["web"]);
        // Grup adıyla arama, gruptaki hostları bulur.
        let listing = arrange(&items, &lib.groups(), &HostFilter::All, "prod");
        assert_eq!(labels(&listing), ["web"]);
    }

    #[test]
    fn filtered_views() {
        let (lib, items) = library();
        let groups = lib.groups();
        let tag = HostFilter::Tag(TagName::new("HTTP").unwrap());
        assert_eq!(labels(&arrange(&items, &groups, &tag, "")), ["web"]);
        let prod = HostFilter::Group(group("prod"));
        assert_eq!(labels(&arrange(&items, &groups, &prod, "")), ["web"]);
        assert!(arrange(&items, &groups, &prod, "db").is_empty());
        assert_eq!(
            labels(&arrange(&items, &groups, &HostFilter::Favorites, "")),
            ["db"]
        );
        assert_eq!(HostFilter::Favorites.count(&items), 1);
    }

    #[test]
    fn recent_view_is_newest_first_and_limited() {
        let mut lib = HostLibrary::default();
        let names: Vec<String> = (0..15).map(|i| format!("h{i:02}")).collect();
        for (i, name) in names.iter().enumerate() {
            let key = HostKey::Config(HostAlias::new(name).unwrap());
            lib.mark_used(&key, 100 + i as u64);
        }
        let mut entries: Vec<HostEntry> = names
            .iter()
            .map(|s| HostEntry::new(HostAlias::new(s).unwrap()))
            .collect();
        entries.push(HostEntry::new(HostAlias::new("never").unwrap()));
        let items = lib.items(&entries);
        let listing = arrange(&items, &[], &HostFilter::Recent, "");
        assert_eq!(listing.hosts.len(), RECENT_LIMIT);
        assert_eq!(listing.hosts[0].label, "h14");
        assert_eq!(listing.hosts[9].label, "h05");
        assert_eq!(HostFilter::Recent.count(&items), RECENT_LIMIT);
        let listing = arrange(&items, &[], &HostFilter::Recent, "h13");
        assert_eq!(labels(&listing), ["h13"]);
        assert!(arrange(&items, &[], &HostFilter::Recent, "h01").is_empty());
    }

    #[test]
    fn last_used_text_steps() {
        let now = 1_000_000_000;
        assert_eq!(last_used_text(now, now), "az önce");
        assert_eq!(last_used_text(now + 50, now), "az önce");
        assert_eq!(last_used_text(now - 5 * 60, now), "5 dk önce");
        assert_eq!(last_used_text(now - 3 * 3600, now), "3 sa önce");
        assert_eq!(last_used_text(now - 30 * 3600, now), "dün");
        assert_eq!(last_used_text(now - 4 * 86_400, now), "4 gün önce");
        assert_eq!(last_used_text(now - 15 * 86_400, now), "2 hafta önce");
        assert_eq!(last_used_text(now - 90 * 86_400, now), "3 ay önce");
        assert_eq!(last_used_text(now - 800 * 86_400, now), "2 yıl önce");
    }
}
