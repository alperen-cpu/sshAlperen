//! Cihazlar arası eşitleme (ADR 0027): kayıtların anlık görüntüsü,
//! değişiklik izleme ve birleştirme. Saf kod; dosya ve şifreleme `store`da.
//!
//! - Anlık görüntü: her kayıt bir anahtar (`host:<numara>`, `meta:<ad>`,
//!   `group:<ad>`, `hidden:<ad>`, `snip:<numara>`, `key:<kimlik>`,
//!   `cred:<host>`) ve içeriğinin JSON metni. Cihaza özgü olanlar (son bağlanma
//!   anı, kasa işareti, eşitleme anahtarı) girmez.
//! - Değişiklik izleme: son eşitlenen durumla karşılaştırılır; farklı kayıt o
//!   anın zamanını, kaybolan kayıt silinme izini alır.
//! - Birleştirme: her anahtar için en son değişen sürüm kazanır; silinme izi
//!   daha yeniyse kayıt silinir. Yerelde değişip kaybeden sürüm çakışmadır.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::library::{HostKey, HostLibrary, HostMeta, SavedHost};
use crate::snippet::{Snippet, SnippetLibrary};
use crate::vault::{Credential, VaultData, VaultKey};

/// Silinme izleri bu kadar saniye tutulur (90 gün).
pub const TOMBSTONE_TTL: u64 = 90 * 24 * 60 * 60;

/// Kayıt anahtarı → içeriğin JSON metni.
pub type Snapshot = BTreeMap<String, String>;

/// Bir kaydın son değişme anı (Unix saniyesi) ve içeriği.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamped {
    pub at: u64,
    pub data: String,
}

/// Bir cihazın paketi: kayıtların tamamı ve silinme izleri.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncState {
    pub version: u32,
    /// Paketi yazan cihaz.
    pub device: String,
    /// Cihazın okunur adı (bilgisayar adı); listede ve çakışmalarda gösterilir.
    pub name: String,
    /// Paketin son yazıldığı an (Unix saniyesi).
    pub written_at: u64,
    pub records: BTreeMap<String, Stamped>,
    /// Silinen kayıt → silinme anı.
    pub deleted: BTreeMap<String, u64>,
}

impl SyncState {
    pub const CURRENT_VERSION: u32 = 1;

    pub fn new(device: &str) -> Self {
        Self {
            version: Self::CURRENT_VERSION,
            device: device.to_string(),
            ..Self::default()
        }
    }

    /// Kayıtlar ve silinme izleri aynı mı (ad ve yazılma anı sayılmaz)?
    pub fn same_content(&self, other: &SyncState) -> bool {
        self.records == other.records && self.deleted == other.deleted
    }

    pub fn snapshot(&self) -> Snapshot {
        self.records
            .iter()
            .map(|(k, v)| (k.clone(), v.data.clone()))
            .collect()
    }
}

/// Yerelde değişip başka cihazın daha yeni sürümüne (ya da silmesine)
/// yenilen kayıt. Kullanıcı Çakışmalar listesinden geri alabilir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub key: String,
    /// Bu cihazdaki (kaybeden) içerik.
    pub data: String,
    /// Kaybeden sürümün anı.
    pub at: u64,
    /// Kazanan cihaz; `None`: silindi.
    pub winner: Option<String>,
}

#[derive(Debug)]
pub struct Merged {
    pub state: SyncState,
    pub conflicts: Vec<Conflict>,
}

// --- Anlık görüntü ---

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("bellek içi değer JSON'a yazılır")
}

/// Eşitlenen bütün kayıtlar.
pub fn snapshot(library: &HostLibrary, snippets: &SnippetLibrary, vault: &VaultData) -> Snapshot {
    let mut out = Snapshot::new();
    for host in &library.saved {
        let mut shared = host.clone();
        shared.meta = host.meta.shared();
        out.insert(format!("host:{}", host.id), json(&shared));
    }
    for (alias, meta) in &library.hosts {
        let shared = meta.shared();
        if !shared.is_empty() {
            out.insert(format!("meta:{alias}"), json(&shared));
        }
    }
    for group in &library.groups {
        out.insert(format!("group:{group}"), String::new());
    }
    for alias in &library.hidden {
        out.insert(format!("hidden:{alias}"), String::new());
    }
    for snippet in &snippets.snippets {
        out.insert(format!("snip:{}", snippet.id), json(snippet));
    }
    for key in &vault.keys {
        out.insert(format!("key:{}", key.id.as_str()), json(key));
    }
    for cred in &vault.credentials {
        out.insert(format!("cred:{}", cred.host), json(cred));
    }
    out
}

/// Anlık görüntüyü yerel belgelere uygular. Cihaza özgü olanlar (son
/// bağlanma anı, kasa işareti, eşitleme anahtarı, kayıt numarası tohumları)
/// yerel belgelerden korunur; kayıtlı hostların sırası korunur, yeniler sona
/// eklenir. Okunamayan kayıt (daha yeni bir sürümden) atlanır.
pub fn apply(
    snapshot: &Snapshot,
    library: &HostLibrary,
    snippets: &SnippetLibrary,
    vault: &VaultData,
) -> (HostLibrary, SnippetLibrary, VaultData) {
    let mut lib = library.clone();
    let mut snips = snippets.clone();
    let mut data = vault.clone();

    let local_saved: HashMap<u64, &SavedHost> = library.saved.iter().map(|h| (h.id, h)).collect();
    let order: HashMap<u64, usize> = library
        .saved
        .iter()
        .enumerate()
        .map(|(i, h)| (h.id, i))
        .collect();
    let mut saved: Vec<SavedHost> = Vec::new();
    let mut metas = BTreeMap::new();
    let mut groups = Vec::new();
    let mut hidden = Vec::new();
    let mut snippet_list: Vec<Snippet> = Vec::new();
    let mut keys: Vec<VaultKey> = Vec::new();
    let mut creds: Vec<Credential> = Vec::new();

    for (key, value) in snapshot {
        let Some((kind, name)) = key.split_once(':') else {
            continue;
        };
        match kind {
            "host" => {
                if let Ok(mut host) = serde_json::from_str::<SavedHost>(value) {
                    let local = local_saved.get(&host.id).map(|h| &h.meta);
                    host.meta = host.meta.with_local(local);
                    saved.push(host);
                }
            }
            "meta" => {
                if let Ok(meta) = serde_json::from_str::<HostMeta>(value) {
                    let local = library.hosts.get(name);
                    metas.insert(name.to_string(), meta.with_local(local));
                }
            }
            "group" => groups.push(name.to_string()),
            "hidden" => hidden.push(name.to_string()),
            "snip" => {
                if let Ok(s) = serde_json::from_str::<Snippet>(value) {
                    snippet_list.push(s);
                }
            }
            "key" => {
                if let Ok(k) = serde_json::from_str::<VaultKey>(value) {
                    keys.push(k);
                }
            }
            "cred" => {
                if let Ok(c) = serde_json::from_str::<Credential>(value) {
                    creds.push(c);
                }
            }
            _ => {}
        }
    }
    // Yalnızca son bağlanma anı olan config hostları (eşitlenmeyen bilgi) kalır.
    for (alias, meta) in &library.hosts {
        if !metas.contains_key(alias) && meta.last_used().is_some() {
            let local_only = HostMeta::default().with_local(Some(meta));
            metas.insert(alias.clone(), local_only);
        }
    }
    saved.sort_by_key(|h| (order.get(&h.id).copied().unwrap_or(usize::MAX), h.id));
    lib.saved = saved;
    lib.hosts = metas;
    // Grupların sırası: yerel sıra korunur, yeniler sona.
    let mut ordered: Vec<String> = library
        .groups
        .iter()
        .filter(|g| groups.contains(g))
        .cloned()
        .collect();
    ordered.extend(groups.into_iter().filter(|g| !library.groups.contains(g)));
    lib.groups = ordered;
    lib.hidden = hidden;
    snips.snippets = snippet_list;
    data.keys = keys;
    data.credentials = creds;
    (lib, snips, data)
}

// --- Değişiklik izleme ---

/// Son eşitlenen durum (`base`) ile bugünkü kayıtlar karşılaştırılır.
/// Dönen: yeni durum ve bu turda yerelde değişen (ya da silinen) anahtarlar.
pub fn track(base: &SyncState, current: &Snapshot, now: u64) -> (SyncState, BTreeSet<String>) {
    let mut state = SyncState::new(&base.device);
    let mut changed = BTreeSet::new();
    for (key, data) in current {
        match base.records.get(key) {
            Some(old) if old.data == *data => {
                state.records.insert(key.clone(), old.clone());
            }
            _ => {
                state.records.insert(
                    key.clone(),
                    Stamped {
                        at: now,
                        data: data.clone(),
                    },
                );
                changed.insert(key.clone());
            }
        }
    }
    for (key, at) in &base.deleted {
        if !current.contains_key(key) {
            state.deleted.insert(key.clone(), *at);
        }
    }
    for key in base.records.keys() {
        if !current.contains_key(key) {
            state.deleted.insert(key.clone(), now);
            changed.insert(key.clone());
        }
    }
    (state, changed)
}

// --- Birleştirme ---

/// `mine` (bu cihazın `track` sonrası durumu) ile öbür cihazların paketleri
/// birleşir. `changed`: bu turda yerelde değişenler (çakışma için).
/// Silinme izleri `TOMBSTONE_TTL`den eskiyse atılır.
pub fn merge(
    mine: &SyncState,
    others: &[SyncState],
    changed: &BTreeSet<String>,
    now: u64,
) -> Merged {
    let all: Vec<&SyncState> = std::iter::once(mine).chain(others.iter()).collect();
    let keys: BTreeSet<&String> = all
        .iter()
        .flat_map(|s| s.records.keys().chain(s.deleted.keys()))
        .collect();
    let mut state = SyncState::new(&mine.device);
    let mut conflicts = Vec::new();
    for key in keys {
        // En yeni sürüm; eşitlikte cihaz adı belirler (her cihaz aynı sonucu bulsun).
        let best = all
            .iter()
            .filter_map(|s| s.records.get(key).map(|r| (r, s.device.as_str())))
            .max_by(|(a, da), (b, db)| a.at.cmp(&b.at).then_with(|| da.cmp(db)));
        let removed = all.iter().filter_map(|s| s.deleted.get(key)).max().copied();
        let local = mine.records.get(key);
        match (best, removed) {
            (Some((record, device)), del) if del.is_none_or(|d| record.at > d) => {
                if let Some(local) = local
                    && changed.contains(key)
                    && local.data != record.data
                {
                    conflicts.push(Conflict {
                        key: key.clone(),
                        data: local.data.clone(),
                        at: local.at,
                        winner: Some(device.to_string()),
                    });
                }
                state.records.insert(key.clone(), record.clone());
            }
            (_, Some(del)) => {
                if let Some(local) = local
                    && changed.contains(key)
                {
                    conflicts.push(Conflict {
                        key: key.clone(),
                        data: local.data.clone(),
                        at: local.at,
                        winner: None,
                    });
                }
                if now.saturating_sub(del) < TOMBSTONE_TTL {
                    state.deleted.insert(key.clone(), del);
                }
            }
            (Some(_), None) | (None, None) => {}
        }
    }
    Merged { state, conflicts }
}

// --- Çakışmalar ---

/// Çakışmanın kullanıcıya gösterilecek türü ve adı. İçerik (parola, anahtar)
/// asla gösterilmez; yalnızca ad.
pub fn describe(conflict: &Conflict, library: &HostLibrary) -> (&'static str, String) {
    let (kind, rest) = conflict.key.split_once(':').unwrap_or(("", &conflict.key));
    let named = |field: &str| {
        serde_json::from_str::<serde_json::Value>(&conflict.data)
            .ok()
            .and_then(|v| v.get(field).and_then(|n| n.as_str()).map(str::to_string))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| rest.to_string())
    };
    match kind {
        "host" => ("Host", named("label")),
        "meta" => ("Host bilgileri", rest.to_string()),
        "group" => ("Grup", rest.to_string()),
        "hidden" => ("Gizlenen host", rest.to_string()),
        "snip" => ("Parçacık", named("name")),
        "key" => ("Kasa anahtarı", named("label")),
        "cred" => {
            let host = HostKey::from_token(rest)
                .and_then(|k| match k {
                    HostKey::Saved(id) => library
                        .saved(id)
                        .and_then(SavedHost::connection)
                        .map(|c| c.label.to_string()),
                    HostKey::Config(alias) => Some(alias.to_string()),
                })
                .unwrap_or_else(|| rest.to_string());
            ("Kasadaki kimlik bilgisi", host)
        }
        _ => ("Kayıt", conflict.key.clone()),
    }
}

/// Yenilen sürümü geri getirir: kayıt yerel belgelere o hâliyle yazılır
/// (silinmişse yeniden oluşur). Sonraki eşitleme turunda yerel değişiklik
/// sayılır ve öbür cihazlara gider.
pub fn restore(
    conflict: &Conflict,
    library: &HostLibrary,
    snippets: &SnippetLibrary,
    vault: &VaultData,
) -> (HostLibrary, SnippetLibrary, VaultData) {
    let mut current = snapshot(library, snippets, vault);
    current.insert(conflict.key.clone(), conflict.data.clone());
    apply(&current, library, snippets, vault)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{HostDraft, HostKey};
    use crate::snippet::SnippetDraft;
    use crate::{GroupName, HostLabel, KeyId, Secret};

    fn conn(label: &str, host: &str) -> crate::library::Connection {
        HostDraft {
            label: label.into(),
            hostname: host.into(),
            ..Default::default()
        }
        .validate()
        .unwrap()
    }

    fn stamped(at: u64, data: &str) -> Stamped {
        Stamped {
            at,
            data: data.into(),
        }
    }

    fn state(device: &str, records: &[(&str, u64, &str)], deleted: &[(&str, u64)]) -> SyncState {
        let mut s = SyncState::new(device);
        for (k, at, d) in records {
            s.records.insert((*k).into(), stamped(*at, d));
        }
        for (k, at) in deleted {
            s.deleted.insert((*k).into(), *at);
        }
        s
    }

    #[test]
    fn snapshot_and_apply_round_trip_keep_local_fields() {
        let mut lib = HostLibrary::default();
        let id = lib.add_saved(conn("web", "10.0.0.1"), HostMeta::default());
        lib.set_group(&HostKey::Saved(id), Some(GroupName::new("Prod").unwrap()));
        lib.mark_used(&HostKey::Saved(id), 500);
        let mut snips = SnippetLibrary::default();
        snips.add(SnippetDraft::new("Disk", "df -h", true).unwrap());
        let mut vault = VaultData::default();
        let key_id = KeyId::new("0a01").unwrap();
        vault.add_key(VaultKey::new(
            key_id.clone(),
            HostLabel::new("anahtar").unwrap(),
            "ssh-ed25519".into(),
            "SHA256:x".into(),
            "ssh-ed25519 AAA".into(),
            Secret::new("ozel"),
            None,
        ));
        vault.set_credential(
            &HostKey::Saved(id),
            Some(Secret::new("pw")),
            Some(key_id),
            None,
        );
        vault.sync_key = Some(Secret::new("cihaz"));

        let snap = snapshot(&lib, &snips, &vault);
        assert!(snap.contains_key(&format!("host:{id}")));
        assert!(snap.contains_key("group:Prod"));
        assert!(snap.contains_key("key:0a01"));
        assert!(
            !snap.values().any(|v| v.contains("cihaz")),
            "eşitleme anahtarı gitmez"
        );
        assert!(
            !snap.values().any(|v| v.contains("500")),
            "son bağlanma anı gitmez"
        );

        // Boş bir cihaza uygulanınca her şey gelir.
        let (l2, s2, v2) = apply(
            &snap,
            &HostLibrary::default(),
            &SnippetLibrary::default(),
            &VaultData::default(),
        );
        assert_eq!(snapshot(&l2, &s2, &v2), snap);
        assert_eq!(v2.sync_key, None);
        // Kendi cihazına uygulanınca son bağlanma anı ve anahtar korunur.
        let (l3, _, v3) = apply(&snap, &lib, &snips, &vault);
        assert_eq!(l3.meta(&HostKey::Saved(id)).last_used(), Some(500));
        assert_eq!(v3.sync_key, Some(Secret::new("cihaz")));
    }

    #[test]
    fn track_stamps_changes_and_deletions() {
        let base = state("a", &[("x", 10, "1"), ("y", 10, "1")], &[("z", 5)]);
        let mut current = Snapshot::new();
        current.insert("x".into(), "1".into());
        current.insert("w".into(), "yeni".into());
        let (s, changed) = track(&base, &current, 100);
        assert_eq!(s.records["x"].at, 10);
        assert_eq!(s.records["w"].at, 100);
        assert_eq!(s.deleted["y"], 100);
        assert_eq!(s.deleted["z"], 5);
        assert_eq!(changed, ["w", "y"].iter().map(|s| s.to_string()).collect());
    }

    #[test]
    fn newest_wins_and_local_loser_is_a_conflict() {
        let mine = state("a", &[("x", 100, "benim"), ("y", 50, "ortak")], &[]);
        let other = state(
            "b",
            &[("x", 200, "onun"), ("y", 50, "ortak"), ("z", 70, "yeni")],
            &[],
        );
        let changed: BTreeSet<String> = ["x".to_string()].into();
        let m = merge(&mine, &[other], &changed, 300);
        assert_eq!(m.state.records["x"].data, "onun");
        assert_eq!(m.state.records["z"].data, "yeni");
        assert_eq!(m.conflicts.len(), 1);
        assert_eq!(m.conflicts[0].data, "benim");
        assert_eq!(m.conflicts[0].winner.as_deref(), Some("b"));
    }

    #[test]
    fn deletion_wins_only_if_newer_and_tombstones_expire() {
        let mine = state("a", &[("x", 100, "1"), ("y", 300, "2")], &[("old", 1)]);
        let other = state("b", &[], &[("x", 200), ("y", 200)]);
        let m = merge(&mine, &[other], &BTreeSet::new(), TOMBSTONE_TTL + 10);
        assert!(!m.state.records.contains_key("x"));
        assert_eq!(m.state.deleted["x"], 200);
        assert_eq!(
            m.state.records["y"].data, "2",
            "silmeden sonra düzenlenen kalır"
        );
        assert!(!m.state.deleted.contains_key("old"), "eski iz atılır");
        assert!(m.conflicts.is_empty());
    }

    #[test]
    fn local_edit_lost_to_deletion_is_kept_as_conflict() {
        let mine = state("a", &[("x", 100, "düzenlendi")], &[]);
        let other = state("b", &[], &[("x", 150)]);
        let changed: BTreeSet<String> = ["x".to_string()].into();
        let m = merge(&mine, &[other], &changed, 200);
        assert!(!m.state.records.contains_key("x"));
        assert_eq!(m.conflicts[0].winner, None);
    }

    #[test]
    fn merge_is_the_same_on_every_device() {
        let a = state("a", &[("x", 100, "a")], &[]);
        let b = state("b", &[("x", 100, "b")], &[]);
        let on_a = merge(&a, std::slice::from_ref(&b), &BTreeSet::new(), 200);
        let on_b = merge(&b, std::slice::from_ref(&a), &BTreeSet::new(), 200);
        assert_eq!(on_a.state.records, on_b.state.records);
    }

    #[test]
    fn conflict_is_described_without_secrets_and_restored() {
        let mut lib = HostLibrary::default();
        let id = lib.add_saved(conn("web", "web.example"), HostMeta::default());
        let snippets = SnippetLibrary::default();
        let vault = VaultData::default();
        let host_data = snapshot(&lib, &snippets, &vault)[&format!("host:{id}")].clone();
        let lost = Conflict {
            key: format!("host:{id}"),
            data: host_data,
            at: 5,
            winner: None,
        };
        assert_eq!(describe(&lost, &lib), ("Host", "web".to_string()));
        let cred = Conflict {
            key: format!("cred:s:{id}"),
            data: "{\"password\":\"gizli\"}".into(),
            at: 5,
            winner: Some("bb".into()),
        };
        let (kind, name) = describe(&cred, &lib);
        assert_eq!((kind, name.as_str()), ("Kasadaki kimlik bilgisi", "web"));

        // Silinmişti; geri alınca yeniden oluşur.
        lib.remove_saved(id);
        let (back, _, _) = restore(&lost, &lib, &snippets, &vault);
        assert!(back.saved(id).is_some());
    }
}
