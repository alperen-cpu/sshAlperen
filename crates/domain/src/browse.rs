//! Host ızgarasının ne göstereceği: kenar çubuğu süzgeci + arama → raflar.
//! Arayüz yalnızca sonucu çizer.

use std::collections::BTreeMap;

use crate::library::{GroupName, HostItem, Section, TagName};

/// Kenar çubuğunda seçilen görünüm.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum HostFilter {
    #[default]
    All,
    Favorites,
    Group(GroupName),
    Ungrouped,
    Tag(TagName),
}

impl HostFilter {
    pub fn title(&self) -> String {
        match self {
            HostFilter::All => "Tüm hostlar".into(),
            HostFilter::Favorites => "Favoriler".into(),
            HostFilter::Group(g) => g.to_string(),
            HostFilter::Ungrouped => "Grupsuz".into(),
            HostFilter::Tag(t) => format!("#{t}"),
        }
    }

    pub fn matches(&self, item: &HostItem) -> bool {
        match self {
            HostFilter::All => true,
            HostFilter::Favorites => item.meta.favorite,
            HostFilter::Group(g) => item.meta.group().is_some_and(|x| x.same_as(g)),
            HostFilter::Ungrouped => item.meta.group().is_none(),
            HostFilter::Tag(t) => item.meta.has_tag(t),
        }
    }

    pub fn count(&self, items: &[HostItem]) -> usize {
        items.iter().filter(|i| self.matches(i)).count()
    }
}

/// Ekrandaki bir raf: başlık (yoksa başlıksız) ve içindeki hostlar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub title: Option<String>,
    pub items: Vec<HostItem>,
}

/// Görünecek rafları üretir. "Tüm hostlar" görünümünde hostlar bölümlere
/// (Favoriler, gruplar, Grupsuz) ayrılır; diğer görünümlerde tek raf vardır.
/// Boş raf üretilmez.
pub fn arrange(items: &[HostItem], filter: &HostFilter, query: &str) -> Vec<Shelf> {
    let visible = items
        .iter()
        .filter(|i| filter.matches(i) && i.matches(query))
        .cloned();
    if *filter != HostFilter::All {
        let items: Vec<HostItem> = visible.collect();
        return if items.is_empty() {
            Vec::new()
        } else {
            vec![Shelf { title: None, items }]
        };
    }
    let mut sections: BTreeMap<Section, Vec<HostItem>> = BTreeMap::new();
    for item in visible {
        sections.entry(item.meta.section()).or_default().push(item);
    }
    sections
        .into_iter()
        .map(|(section, items)| Shelf {
            title: Some(section.title()),
            items,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{HostKey, HostLibrary, HostMeta};
    use crate::{HostAlias, HostEntry};

    fn items() -> Vec<HostItem> {
        let mut lib = HostLibrary::default();
        let key = |s: &str| HostKey::Config(HostAlias::new(s).unwrap());
        lib.set_meta(&key("db"), HostMeta::new(true, None, vec![]));
        lib.set_meta(
            &key("web"),
            HostMeta::new(
                false,
                Some(GroupName::new("Prod").unwrap()),
                vec![TagName::new("http").unwrap()],
            ),
        );
        let entries: Vec<HostEntry> = ["db", "web", "nas"]
            .iter()
            .map(|s| HostEntry::new(HostAlias::new(*s).unwrap()))
            .collect();
        lib.items(&entries)
    }

    fn labels(shelves: &[Shelf]) -> Vec<(Option<String>, Vec<String>)> {
        shelves
            .iter()
            .map(|s| {
                (
                    s.title.clone(),
                    s.items.iter().map(|i| i.label.clone()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn all_view_is_split_into_sections() {
        let shelves = arrange(&items(), &HostFilter::All, "");
        assert_eq!(
            labels(&shelves),
            [
                (Some("Favoriler".into()), vec!["db".into()]),
                (Some("Prod".into()), vec!["web".into()]),
                (Some("Grupsuz".into()), vec!["nas".into()]),
            ]
        );
    }

    #[test]
    fn filtered_view_is_a_single_shelf() {
        let items = items();
        let tag = HostFilter::Tag(TagName::new("HTTP").unwrap());
        assert_eq!(
            labels(&arrange(&items, &tag, "")),
            [(None, vec!["web".into()])]
        );
        // Favori olan db grupsuzdur; Grupsuz görünümünde de çıkar.
        assert_eq!(
            labels(&arrange(&items, &HostFilter::Ungrouped, "")),
            [(None, vec!["db".into(), "nas".into()])]
        );
        assert!(arrange(&items, &HostFilter::Favorites, "web").is_empty());
        assert_eq!(HostFilter::Favorites.count(&items), 1);
        assert_eq!(
            HostFilter::Group(GroupName::new("prod").unwrap()).count(&items),
            1
        );
    }

    #[test]
    fn search_applies_inside_sections() {
        let shelves = arrange(&items(), &HostFilter::All, "prod");
        assert_eq!(
            labels(&shelves),
            [(Some("Prod".into()), vec!["web".into()])]
        );
    }
}
