//! Host kütüphanesi (`hosts.toml`): uygulamanın hostlar hakkında tuttuğu her şey.
//!
//! - `~/.ssh/config` hostlarına eklenen bilgiler (favori, grup, etiketler);
//!   host adına (alias) bağlıdır. Config'e yazılmaz (ADR 0004). Config'ten
//!   geçici olarak kaldırılan hostun kaydı silinmez; host geri gelince
//!   bilgileri de geri gelir.
//! - Uygulamada kayıtlı hostlar (adres, kullanıcı, port; ADR 0005). Parola ya
//!   da anahtar burada **saklanmaz**; onlar şifreli kasadadır (ADR 0007).
//! - Grup listesi: boş gruplar da korunur, böylece önce grup oluşturulup
//!   sonra içine host taşınabilir.
//!
//! Dosyadan okunan her şey `sanitized()` ile temizlenir; geçersiz kayıtlar
//! atılır. Bu yüzden erişim yöntemleri doğrulanmış tipler döner.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::forward::{MAX_FORWARDS, PortForward};
use crate::host::HostEntry;
use crate::os::OsKind;
use crate::reach::ProbeTarget;
use crate::session::{Destination, JumpHosts, SessionSpec};
use crate::validate::{HostAlias, Hostname, IdentityFile, Port, Username, ValidationError};

// --- Görünen adlar ---

/// Görünen adların ortak kuralı: kırpılır; boş olamaz, uzunluk sınırı vardır,
/// kontrol karakteri (ör. terminal kaçış dizisi) içeremez.
fn check_display_name(s: &str, max: usize, forbidden: &[char]) -> Result<String, ValidationError> {
    let s = s.trim();
    if s.is_empty() {
        return Err(ValidationError::Empty);
    }
    if s.chars().count() > max {
        return Err(ValidationError::TooLong { max });
    }
    if let Some(c) = s.chars().find(|c| c.is_control() || forbidden.contains(c)) {
        return Err(ValidationError::InvalidChar(c));
    }
    Ok(s.to_string())
}

/// Yalnızca gösterilen, hiçbir komuta girmeyen ad tipleri. Büyük/küçük harf
/// duyarsız alfabetik sıralanır.
macro_rules! display_name {
    ($(#[$meta:meta])* $name:ident, max = $max:expr, forbidden = $forbidden:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name(String);

        impl $name {
            pub const MAX_LEN: usize = $max;

            pub fn new(s: &str) -> Result<Self, ValidationError> {
                check_display_name(s, $max, $forbidden).map(Self)
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Büyük/küçük harf farkı gözetmeden aynı ad mı?
            /// Büyük/küçük harf farkı gözetmeden aynı mı (bellek ayırmadan;
            /// binlerce hostta her süzmede çağrılır).
            pub fn same_as(&self, other: &Self) -> bool {
                self.0.len() == other.0.len() && self.0 == other.0
                    || self
                        .0
                        .chars()
                        .flat_map(char::to_lowercase)
                        .eq(other.0.chars().flat_map(char::to_lowercase))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl Ord for $name {
            fn cmp(&self, other: &Self) -> Ordering {
                self.0
                    .to_lowercase()
                    .cmp(&other.0.to_lowercase())
                    .then_with(|| self.0.cmp(&other.0))
            }
        }

        impl PartialOrd for $name {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }
    };
}

display_name!(
    /// Grup adı. Bir host en fazla bir gruptadır.
    GroupName,
    max = 64,
    forbidden = &[]
);
display_name!(
    /// Etiket. Bir hostun birden çok etiketi olabilir; girişte virgülle
    /// ayrıldıkları için virgül içeremez.
    TagName,
    max = 32,
    forbidden = &[',']
);
display_name!(
    /// Uygulamada kayıtlı bir hostun görünen adı.
    HostLabel,
    max = 64,
    forbidden = &[]
);

/// Virgülle ayrılmış etiket girişini çözer: boş parçalar atılır, tekrarlar
/// (büyük/küçük harf duyarsız) birleştirilir.
pub fn parse_tags(input: &str) -> Result<Vec<TagName>, ValidationError> {
    let mut tags: Vec<TagName> = Vec::new();
    for part in input.split(',').filter(|p| !p.trim().is_empty()) {
        let tag = TagName::new(part)?;
        if !tags.iter().any(|t| t.same_as(&tag)) {
            tags.push(tag);
        }
    }
    tags.sort();
    Ok(tags)
}

/// Etiketleri girişte gösterilecek biçime çevirir (`parse_tags`in tersi).
pub fn format_tags(tags: &[TagName]) -> String {
    tags.iter()
        .map(TagName::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

// --- Host kimliği ---

/// Uygulamada kayıtlı bir hostun kalıcı numarası.
pub type SavedId = u64;

/// Bir hostu benzersiz belirtir: config'teki adı ya da kayıt numarası.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HostKey {
    Config(HostAlias),
    Saved(SavedId),
}

impl HostKey {
    /// Metin biçimi (eylem hedefi olarak taşınır): `c:<alias>` ya da `s:<numara>`.
    pub fn token(&self) -> String {
        match self {
            HostKey::Config(alias) => format!("c:{alias}"),
            HostKey::Saved(id) => format!("s:{id}"),
        }
    }

    pub fn from_token(s: &str) -> Option<Self> {
        if let Some(alias) = s.strip_prefix("c:") {
            HostAlias::new(alias).ok().map(HostKey::Config)
        } else {
            s.strip_prefix("s:")?.parse().ok().map(HostKey::Saved)
        }
    }
}

// --- Host bilgileri ---

/// Bir hostun favori, grup ve etiket bilgisi (dosyadaki biçim).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostMeta {
    pub favorite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    /// İşletim sistemi (`OsKind::id`): algılanan ya da elle seçilen.
    /// Bilinmeyen değer (ör. daha yeni bir sürümden) yok sayılır.
    #[serde(skip_serializing_if = "Option::is_none")]
    os: Option<String>,
    /// Kasada bu host için parola ya da anahtar var. Gizli bir şey içermez;
    /// bağlanırken kasa kilitliyse kilidi açmayı önermek için.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vault: bool,
    /// Son bağlanılan an (Unix saniyesi). Liste en son bağlanılandan başlar.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_used: Option<u64>,
    /// Port yönlendirme kuralları (ADR 0022), `L 8080:localhost:80` biçiminde.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    forwards: Vec<String>,
}

impl HostMeta {
    /// Geçerli yönlendirme kuralları (geçersiz satır atlanır).
    pub fn forwards(&self) -> Vec<PortForward> {
        self.forwards
            .iter()
            .filter_map(|f| PortForward::parse(f).ok())
            .take(MAX_FORWARDS)
            .collect()
    }

    pub fn set_forwards(&mut self, forwards: &[PortForward]) {
        self.forwards = forwards
            .iter()
            .take(MAX_FORWARDS)
            .map(ToString::to_string)
            .collect();
    }

    pub fn os(&self) -> Option<OsKind> {
        self.os.as_deref().and_then(OsKind::from_id)
    }

    pub fn set_os(&mut self, os: Option<OsKind>) {
        self.os = os.map(|o| o.id().to_string());
    }

    /// Son bağlanılan an (Unix saniyesi); hiç bağlanılmadıysa `None`.
    pub fn last_used(&self) -> Option<u64> {
        self.last_used
    }

    pub fn new(favorite: bool, group: Option<GroupName>, tags: Vec<TagName>) -> Self {
        let mut meta = Self {
            favorite,
            os: None,
            vault: false,
            last_used: None,
            forwards: Vec::new(),
            group: group.map(|g| g.0),
            tags: tags.into_iter().map(|t| t.0).collect(),
        };
        meta.sanitize();
        meta
    }

    pub fn group(&self) -> Option<GroupName> {
        self.group.as_deref().and_then(|g| GroupName::new(g).ok())
    }

    pub fn tags(&self) -> Vec<TagName> {
        self.tags
            .iter()
            .filter_map(|t| TagName::new(t).ok())
            .collect()
    }

    pub fn has_tag(&self, tag: &TagName) -> bool {
        self.tags().iter().any(|t| t.same_as(tag))
    }

    fn set_group(&mut self, group: Option<GroupName>) {
        self.group = group.map(|g| g.0);
    }

    fn set_tags(&mut self, tags: Vec<TagName>) {
        self.tags = tags.into_iter().map(|t| t.0).collect();
        self.sanitize();
    }

    /// Geçersiz grup/etiketleri atar; etiketleri tekrarsız ve sıralı yapar.
    fn sanitize(&mut self) {
        self.group = self.group().map(|g| g.0);
        self.set_os(self.os());
        self.forwards = self.forwards().iter().map(ToString::to_string).collect();
        let mut tags: Vec<TagName> = Vec::new();
        for tag in self.tags() {
            if !tags.iter().any(|t| t.same_as(&tag)) {
                tags.push(tag);
            }
        }
        tags.sort();
        self.tags = tags.into_iter().map(|t| t.0).collect();
    }

    fn is_default(&self) -> bool {
        *self == HostMeta::default()
    }

    /// Eşitlenen kısım (ADR 0027): son bağlanma anı cihaza özgüdür, kasa
    /// işareti kasadan yeniden hesaplanır.
    pub(crate) fn shared(&self) -> HostMeta {
        HostMeta {
            last_used: None,
            vault: false,
            ..self.clone()
        }
    }

    /// Eşitlemeden gelen bilgiye bu cihazın son bağlanma anını ve kasa
    /// işaretini geri koyar.
    pub(crate) fn with_local(mut self, local: Option<&HostMeta>) -> HostMeta {
        if let Some(local) = local {
            self.last_used = local.last_used;
            self.vault = local.vault;
        }
        self
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.is_default()
    }
}

// --- Uygulamada kayıtlı hostlar ---

/// Kayıtlı bir hostun bağlantı bilgileri, doğrulanmış.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub label: HostLabel,
    pub hostname: Hostname,
    pub user: Option<Username>,
    pub port: Option<Port>,
    pub identity: Option<IdentityFile>,
    pub jump: Option<JumpHosts>,
}

impl Connection {
    /// Bu bağlantıyla açılacak oturum (kaydedilmeden önce, önizleme için).
    pub fn session(&self) -> SessionSpec {
        SessionSpec::Ssh {
            destination: Destination::Address {
                user: self.user.clone(),
                host: self.hostname.clone(),
                port: self.port,
            },
            title: Some(self.label.to_string()),
            host: None,
            identity: self.identity.clone(),
            jump: self.jump.clone(),
            forwards: Vec::new(),
        }
    }

    /// `~/.ssh/config` bloğu ("Config satırı olarak kopyala"): kullanıcı
    /// terminalde de `ssh <ad>` diyebilsin. Uygulama config'e yazmaz (ADR 0004);
    /// metni kullanıcı yapıştırır. Değerler doğrulanmış tiplerden gelir
    /// (boşluk/denetim karakteri yok); `Host` adı etiketten türetilir, desen
    /// karakteri (`*?!`) ve boşluk içermez. Kasadaki parola/anahtar yazılmaz.
    pub fn config_block(&self) -> String {
        let mut alias: String = self
            .label
            .as_str()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        alias = alias.trim_matches('-').to_string();
        while alias.contains("--") {
            alias = alias.replace("--", "-");
        }
        if alias.is_empty() {
            alias = self.hostname.as_str().to_string();
        }
        let mut out = format!("Host {alias}\n    HostName {}\n", self.hostname.as_str());
        if let Some(user) = &self.user {
            out.push_str(&format!("    User {}\n", user.as_str()));
        }
        if let Some(port) = self.port {
            out.push_str(&format!("    Port {}\n", port.get()));
        }
        if let Some(identity) = &self.identity {
            out.push_str(&format!("    IdentityFile {}\n", identity.as_str()));
        }
        if let Some(jump) = &self.jump {
            out.push_str(&format!("    ProxyJump {}\n", jump.as_str()));
        }
        out
    }
}

/// Düzenleme formundaki ham metinler.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostDraft {
    pub label: String,
    pub hostname: String,
    pub user: String,
    pub port: String,
    pub identity: String,
    pub jump: String,
}

/// Formdaki alanlar; hata hangi alanın yanında gösterilecek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftField {
    Label,
    Hostname,
    User,
    Port,
    Identity,
    Jump,
}

impl HostDraft {
    /// Formu doğrular. Ad boşsa adres kullanılır; kullanıcı ve port isteğe
    /// bağlıdır (boşsa `~/.ssh/config` ve OpenSSH varsayılanları geçerli olur).
    pub fn validate(&self) -> Result<Connection, Vec<(DraftField, ValidationError)>> {
        let mut errors = Vec::new();
        let hostname = Hostname::new(self.hostname.trim())
            .map_err(|e| errors.push((DraftField::Hostname, e)))
            .ok();
        let user = optional(&self.user, |s| Username::new(s))
            .map_err(|e| errors.push((DraftField::User, e)))
            .ok();
        let port = optional(&self.port, |s| s.parse::<Port>())
            .map_err(|e| errors.push((DraftField::Port, e)))
            .ok();
        let identity = optional(&self.identity, IdentityFile::new)
            .map_err(|e| errors.push((DraftField::Identity, e)))
            .ok();
        let jump = optional(&self.jump, JumpHosts::new)
            .map_err(|e| errors.push((DraftField::Jump, e)))
            .ok();
        let label = match self.label.trim() {
            "" => hostname.as_ref().and_then(|h| {
                HostLabel::new(h.as_str())
                    .map_err(|e| errors.push((DraftField::Label, e)))
                    .ok()
            }),
            s => HostLabel::new(s)
                .map_err(|e| errors.push((DraftField::Label, e)))
                .ok(),
        };
        match (label, hostname, user, port, identity, jump) {
            (Some(label), Some(hostname), Some(user), Some(port), Some(identity), Some(jump))
                if errors.is_empty() =>
            {
                Ok(Connection {
                    label,
                    hostname,
                    user,
                    port,
                    identity,
                    jump,
                })
            }
            _ => Err(errors),
        }
    }
}

fn optional<T>(
    s: &str,
    parse: impl FnOnce(&str) -> Result<T, ValidationError>,
) -> Result<Option<T>, ValidationError> {
    match s.trim() {
        "" => Ok(None),
        s => parse(s).map(Some),
    }
}

/// Uygulamada kayıtlı bir host (dosyadaki biçim).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedHost {
    pub id: SavedId,
    label: String,
    hostname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    /// Anahtar dosyasının yolu (içeriği değil; kasadaki anahtarlar: ADR 0007).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    identity_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    jump: Option<String>,
    /// `~/.ssh/config`ten aktarıldıysa oradaki adı; o host listede gizlenir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    imported_from: Option<String>,
    #[serde(flatten)]
    pub(crate) meta: HostMeta,
}

impl SavedHost {
    fn new(id: SavedId, conn: Connection, meta: HostMeta) -> Self {
        let mut host = Self {
            id,
            label: String::new(),
            hostname: String::new(),
            user: None,
            port: None,
            identity_file: None,
            jump: None,
            imported_from: None,
            meta,
        };
        host.set_connection(conn);
        host
    }

    fn set_connection(&mut self, conn: Connection) {
        self.label = conn.label.0;
        self.hostname = conn.hostname.as_str().to_string();
        self.user = conn.user.map(|u| u.as_str().to_string());
        self.port = conn.port.map(Port::get);
        self.identity_file = conn.identity.map(|i| i.as_str().to_string());
        self.jump = conn.jump.map(|j| j.as_str().to_string());
    }

    /// Favori, grup, etiket ve yönlendirmeler.
    pub fn meta(&self) -> &HostMeta {
        &self.meta
    }

    /// Doğrulanmış bağlantı bilgileri; dosyadaki değer geçersizse `None`
    /// (`sanitized()` böyle kayıtları zaten atar).
    pub fn connection(&self) -> Option<Connection> {
        Some(Connection {
            label: HostLabel::new(&self.label).ok()?,
            hostname: Hostname::new(self.hostname.as_str()).ok()?,
            user: match &self.user {
                Some(u) => Some(Username::new(u.as_str()).ok()?),
                None => None,
            },
            port: match self.port {
                Some(p) => Some(p.to_string().parse().ok()?),
                None => None,
            },
            identity: match &self.identity_file {
                Some(i) => Some(IdentityFile::new(i).ok()?),
                None => None,
            },
            jump: match &self.jump {
                Some(j) => Some(JumpHosts::new(j).ok()?),
                None => None,
            },
        })
    }

    /// Düzenleme formunu doldurmak için.
    pub fn draft(&self) -> HostDraft {
        HostDraft {
            label: self.label.clone(),
            hostname: self.hostname.clone(),
            user: self.user.clone().unwrap_or_default(),
            port: self.port.map(|p| p.to_string()).unwrap_or_default(),
            identity: self.identity_file.clone().unwrap_or_default(),
            jump: self.jump.clone().unwrap_or_default(),
        }
    }
}

// --- Gösterim ---

/// Izgarada gösterilen bir host: config'ten ya da uygulamadan gelir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostItem {
    pub key: HostKey,
    pub label: String,
    /// `user@adres:port` gibi alt satır.
    pub subtitle: String,
    pub destination: Destination,
    pub identity: Option<IdentityFile>,
    pub jump: Option<JumpHosts>,
    pub meta: HostMeta,
    /// Erişilebilirlik denetiminin adresi; proxy arkasındaysa `None` (ADR 0014).
    pub probe: Option<ProbeTarget>,
}

impl HostItem {
    fn from_config(entry: &HostEntry, meta: HostMeta) -> Self {
        Self {
            key: HostKey::Config(entry.alias.clone()),
            label: entry.alias.to_string(),
            subtitle: entry.subtitle(),
            destination: Destination::Alias(entry.alias.clone()),
            identity: None,
            jump: None,
            meta,
            probe: ProbeTarget::for_config(entry),
        }
    }

    fn from_saved(host: &SavedHost) -> Option<Self> {
        let conn = host.connection()?;
        let mut subtitle = conn
            .user
            .as_ref()
            .map(|u| format!("{u}@"))
            .unwrap_or_default();
        subtitle.push_str(conn.hostname.as_str());
        if let Some(port) = conn.port.filter(|p| p.get() != 22) {
            subtitle.push_str(&format!(":{port}"));
        }
        let probe = ProbeTarget::for_saved(&conn.hostname, conn.port, conn.jump.is_some());
        Some(Self {
            key: HostKey::Saved(host.id),
            label: conn.label.to_string(),
            probe,
            subtitle,
            destination: Destination::Address {
                user: conn.user,
                host: conn.hostname,
                port: conn.port,
            },
            identity: conn.identity,
            jump: conn.jump,
            meta: host.meta.clone(),
        })
    }

    /// Bu hosta bağlanacak oturum.
    pub fn session(&self) -> SessionSpec {
        SessionSpec::Ssh {
            destination: self.destination.clone(),
            title: Some(self.label.clone()),
            host: Some(self.key.clone()),
            identity: self.identity.clone(),
            jump: self.jump.clone(),
            forwards: self.meta.forwards(),
        }
    }

    /// Arama: ad, adres, grup ve etiketlerde (büyük/küçük harf duyarsız).
    pub fn matches(&self, query: &str) -> bool {
        self.matches_prepared(&prepare_query(query))
    }

    /// [`HostItem::matches`], sorgu [`prepare_query`] ile bir kez
    /// hazırlanmışsa (binlerce hostta sorgu her host için yeniden
    /// küçültülmesin).
    pub fn matches_prepared(&self, q: &str) -> bool {
        if q.is_empty() {
            return true;
        }
        let hit = |s: &str| s.to_lowercase().contains(q);
        hit(&self.label)
            || hit(&self.subtitle)
            || self.meta.group().is_some_and(|g| hit(g.as_str()))
            || self.meta.tags().iter().any(|t| hit(t.as_str()))
    }
}

/// Arama sorgusu: kırpılmış, küçük harf.
pub fn prepare_query(query: &str) -> String {
    query.trim().to_lowercase()
}

// --- Kütüphane ---

/// `hosts.toml` belgesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostLibrary {
    pub schema_version: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) groups: Vec<String>,
    /// Config hostlarının bilgileri, host adına göre.
    pub(crate) hosts: BTreeMap<String, HostMeta>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) saved: Vec<SavedHost>,
    /// Uygulamaya aktarılmış, listede gösterilmeyen config hostları.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) hidden: Vec<String>,
    /// Yeni kayıt numaraları (ADR 0027); dosyaya yazılmaz.
    #[serde(skip)]
    ids: crate::ids::IdSource,
}

impl Default for HostLibrary {
    fn default() -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            groups: Vec::new(),
            hosts: BTreeMap::new(),
            saved: Vec::new(),
            hidden: Vec::new(),
            ids: crate::ids::IdSource::default(),
        }
    }
}

impl HostLibrary {
    /// 1: config hostları için favori/grup. 2: etiketler, grup listesi,
    /// kayıtlı hostlar. Sürüm 1 dosyası olduğu gibi okunur.
    pub const CURRENT_VERSION: u32 = 2;

    // Host bilgileri

    pub fn meta(&self, key: &HostKey) -> HostMeta {
        match key {
            HostKey::Config(alias) => self.hosts.get(alias.as_str()).cloned().unwrap_or_default(),
            HostKey::Saved(id) => self.saved(*id).map(|h| h.meta.clone()).unwrap_or_default(),
        }
    }

    pub fn is_favorite(&self, key: &HostKey) -> bool {
        self.meta(key).favorite
    }

    pub fn set_favorite(&mut self, key: &HostKey, favorite: bool) {
        self.edit_meta(key, |m| m.favorite = favorite);
    }

    /// Hostu bir gruba taşır (`None`: gruptan çıkarır). Grup listede yoksa eklenir.
    pub fn set_group(&mut self, key: &HostKey, group: Option<GroupName>) {
        if let Some(g) = &group {
            self.add_group(g);
        }
        self.edit_meta(key, |m| m.set_group(group));
    }

    pub fn set_tags(&mut self, key: &HostKey, tags: Vec<TagName>) {
        self.edit_meta(key, |m| m.set_tags(tags));
    }

    /// Hosta etiket ekler (zaten varsa değişmez).
    pub fn add_tag(&mut self, key: &HostKey, tag: &TagName) {
        let mut tags = self.meta(key).tags();
        if !tags.iter().any(|t| t.same_as(tag)) {
            tags.push(tag.clone());
            self.set_tags(key, tags);
        }
    }

    pub fn set_os(&mut self, key: &HostKey, os: Option<OsKind>) {
        self.edit_meta(key, |m| m.set_os(os));
    }

    /// Hosta bağlanıldı (`at`: Unix saniyesi). Liste en son bağlanılandan başlar.
    pub fn mark_used(&mut self, key: &HostKey, at: u64) {
        self.edit_meta(key, |m| m.last_used = Some(at));
    }

    /// "Kasada kimlik var" işaretlerini kasayla eşitler (kasa açıkken).
    pub fn sync_vault_flags(&mut self, has_credential: impl Fn(&HostKey) -> bool) {
        let keys: Vec<HostKey> = self
            .hosts
            .keys()
            .filter_map(|a| HostAlias::new(a).ok().map(HostKey::Config))
            .chain(self.saved.iter().map(|h| HostKey::Saved(h.id)))
            .collect();
        for key in keys {
            let flag = has_credential(&key);
            if self.meta(&key).vault != flag {
                self.edit_meta(&key, |m| m.vault = flag);
            }
        }
    }

    /// Tüm bilgiyi birden değiştirir (düzenleme formu). Son bağlanma anı
    /// formda yoktur, korunur.
    pub fn set_meta(&mut self, key: &HostKey, meta: HostMeta) {
        if let Some(g) = meta.group() {
            self.add_group(&g);
        }
        self.edit_meta(key, |m| {
            let last_used = m.last_used;
            *m = meta;
            m.last_used = last_used;
        });
    }

    fn edit_meta(&mut self, key: &HostKey, f: impl FnOnce(&mut HostMeta)) {
        match key {
            HostKey::Config(alias) => {
                let meta = self.hosts.entry(alias.to_string()).or_default();
                f(meta);
                meta.sanitize();
                // Dosya yalnızca bir şey ifade eden kayıtları tutsun.
                if meta.is_default() {
                    self.hosts.remove(alias.as_str());
                }
            }
            HostKey::Saved(id) => {
                if let Some(host) = self.saved.iter_mut().find(|h| h.id == *id) {
                    f(&mut host.meta);
                    host.meta.sanitize();
                }
            }
        }
    }

    /// Birden çok hostun bilgisini birlikte değiştirir (toplu işlem):
    /// kayıtlı hostlar bir kez dizinlenir (binlerce hostta host başına
    /// arama yapılmasın).
    fn edit_many(&mut self, keys: &[HostKey], f: impl Fn(&mut HostMeta)) {
        let index: HashMap<u64, usize> = self
            .saved
            .iter()
            .enumerate()
            .map(|(i, h)| (h.id, i))
            .rev()
            .collect();
        for key in keys {
            match key {
                HostKey::Saved(id) => {
                    if let Some(&i) = index.get(id) {
                        let meta = &mut self.saved[i].meta;
                        f(meta);
                        meta.sanitize();
                    }
                }
                HostKey::Config(_) => self.edit_meta(key, &f),
            }
        }
    }

    /// Toplu favori: [`HostLibrary::set_favorite`], birden çok host için.
    pub fn set_favorite_many(&mut self, keys: &[HostKey], favorite: bool) {
        self.edit_many(keys, |m| m.favorite = favorite);
    }

    /// Toplu gruba taşıma: [`HostLibrary::set_group`], birden çok host için.
    pub fn set_group_many(&mut self, keys: &[HostKey], group: Option<GroupName>) {
        if let Some(g) = &group {
            self.add_group(g);
        }
        self.edit_many(keys, |m| m.set_group(group.clone()));
    }

    /// Toplu etiket: [`HostLibrary::add_tag`], birden çok host için.
    pub fn add_tag_many(&mut self, keys: &[HostKey], tag: &TagName) {
        self.edit_many(keys, |m| {
            let mut tags = m.tags();
            if !tags.iter().any(|t| t.same_as(tag)) {
                tags.push(tag.clone());
                m.set_tags(tags);
            }
        });
    }

    // Gruplar

    /// Tüm gruplar (boş olanlar dahil), sıralı.
    pub fn groups(&self) -> Vec<GroupName> {
        let mut groups: Vec<GroupName> = self
            .groups
            .iter()
            .filter_map(|g| GroupName::new(g).ok())
            .collect();
        groups.sort();
        groups
    }

    fn find_group(&self, name: &GroupName) -> Option<GroupName> {
        self.groups().into_iter().find(|g| g.same_as(name))
    }

    /// Grup ekler. Aynı adda (büyük/küçük harf duyarsız) grup varsa `false`.
    pub fn add_group(&mut self, name: &GroupName) -> bool {
        if self.find_group(name).is_some() {
            return false;
        }
        self.groups.push(name.0.clone());
        true
    }

    /// Grubu yeniden adlandırır. Yeni ad başka bir grubunkiyle aynıysa iki
    /// grup birleşir. Grup yoksa `false`.
    pub fn rename_group(&mut self, old: &GroupName, new: &GroupName) -> bool {
        let Some(old) = self.find_group(old) else {
            return false;
        };
        let target = self
            .find_group(new)
            .filter(|g| !g.same_as(&old))
            .unwrap_or_else(|| new.clone());
        self.groups.retain(|g| g != old.as_str());
        if self.find_group(&target).is_none() {
            self.groups.push(target.0.clone());
        }
        self.for_each_meta(|m| {
            if m.group().is_some_and(|g| g.same_as(&old)) {
                m.set_group(Some(target.clone()));
            }
        });
        true
    }

    /// Grubu siler; içindeki hostlar grupsuz kalır (hostlar silinmez).
    pub fn delete_group(&mut self, name: &GroupName) {
        self.groups
            .retain(|g| !GroupName::new(g).is_ok_and(|g| g.same_as(name)));
        self.for_each_meta(|m| {
            if m.group().is_some_and(|g| g.same_as(name)) {
                m.set_group(None);
            }
        });
    }

    // Etiketler

    /// Kullanılan tüm etiketler, sıralı ve tekrarsız.
    pub fn tags(&self) -> Vec<TagName> {
        let mut tags: Vec<TagName> = self
            .hosts
            .values()
            .chain(self.saved.iter().map(|h| &h.meta))
            .flat_map(HostMeta::tags)
            .collect();
        tags.sort();
        tags.dedup_by(|a, b| a.same_as(b));
        tags
    }

    /// Etiketi tüm hostlarda yeniden adlandırır.
    pub fn rename_tag(&mut self, old: &TagName, new: &TagName) {
        self.for_each_meta(|m| {
            if m.has_tag(old) {
                let mut tags: Vec<TagName> =
                    m.tags().into_iter().filter(|t| !t.same_as(old)).collect();
                tags.push(new.clone());
                m.set_tags(tags);
            }
        });
    }

    /// Etiketi tüm hostlardan kaldırır.
    pub fn delete_tag(&mut self, tag: &TagName) {
        self.for_each_meta(|m| {
            if m.has_tag(tag) {
                let tags = m.tags().into_iter().filter(|t| !t.same_as(tag)).collect();
                m.set_tags(tags);
            }
        });
    }

    fn for_each_meta(&mut self, mut f: impl FnMut(&mut HostMeta)) {
        for meta in self.hosts.values_mut() {
            f(meta);
        }
        for host in &mut self.saved {
            f(&mut host.meta);
        }
        self.hosts.retain(|_, m| !m.is_default());
    }

    // Kayıtlı hostlar

    pub fn saved(&self, id: SavedId) -> Option<&SavedHost> {
        self.saved.iter().find(|h| h.id == id)
    }

    /// Kayıtlı hostlar, eklenme sırasıyla.
    pub fn saved_hosts(&self) -> &[SavedHost] {
        &self.saved
    }

    /// Aynı ad, adres (büyük/küçük harf duyarsız), kullanıcı ve portla kayıtlı
    /// host var mı (içe aktarmada ikinci kez eklenmesin).
    pub fn has_saved(&self, conn: &Connection) -> bool {
        self.saved
            .iter()
            .filter_map(SavedHost::connection)
            .any(|c| {
                c.label.as_str() == conn.label.as_str()
                    && c.hostname
                        .as_str()
                        .eq_ignore_ascii_case(conn.hostname.as_str())
                    && c.user == conn.user
                    && c.port == conn.port
            })
    }

    /// Yeni kayıt numaralarının tohumu (uygulama yüklerken verir; ADR 0027).
    pub fn set_id_seed(&mut self, seed: u64) {
        self.ids = crate::ids::IdSource::new(seed);
    }

    /// Yeni host kaydeder ve numarasını döner. Numara cihazlar arasında
    /// çakışmaz (tohumsuzsa en büyük + 1).
    pub fn add_saved(&mut self, conn: Connection, meta: HostMeta) -> SavedId {
        let used: Vec<SavedId> = self.saved.iter().map(|h| h.id).collect();
        let id = self.ids.next(crate::ids::HOST_IDS, &used);
        if let Some(g) = meta.group() {
            self.add_group(&g);
        }
        self.saved.push(SavedHost::new(id, conn, meta));
        id
    }

    /// Bağlantı bilgilerini değiştirir. Host yoksa `false`.
    pub fn update_saved(&mut self, id: SavedId, conn: Connection) -> bool {
        match self.saved.iter_mut().find(|h| h.id == id) {
            Some(host) => {
                host.set_connection(conn);
                true
            }
            None => false,
        }
    }

    /// Anahtar dosyası yolunu kaldırır (anahtar kasaya alındı). Host yoksa `false`.
    pub fn clear_saved_identity(&mut self, id: SavedId) -> bool {
        match self.saved.iter_mut().find(|h| h.id == id) {
            Some(host) => {
                host.identity_file = None;
                true
            }
            None => false,
        }
    }

    /// Eşitleme öncesinden kalan sıralı numaraları cihazlar arasında
    /// çakışmayacak numaralara taşır (eşitleme ilk açılırken bir kez; ADR
    /// 0027). Dönen çiftler (eski, yeni): kasadaki kimlik bilgileri de
    /// taşınmalıdır. Tohum verilmemişse hiçbir şey yapmaz.
    pub fn reassign_legacy_ids(&mut self) -> Vec<(SavedId, SavedId)> {
        if !self.ids.is_seeded() {
            return Vec::new();
        }
        let mut moved = Vec::new();
        for i in 0..self.saved.len() {
            let old = self.saved[i].id;
            if !crate::ids::HOST_IDS.is_legacy(old) {
                continue;
            }
            let used: Vec<SavedId> = self.saved.iter().map(|h| h.id).collect();
            let new = self.ids.next(crate::ids::HOST_IDS, &used);
            self.saved[i].id = new;
            moved.push((old, new));
        }
        moved
    }

    /// Kayıtlı hostu siler. Config'ten aktarılmışsa oradaki host yeniden görünür.
    pub fn remove_saved(&mut self, id: SavedId) {
        if let Some(alias) = self.saved(id).and_then(|h| h.imported_from.clone()) {
            self.hidden.retain(|a| *a != alias);
        }
        self.saved.retain(|h| h.id != id);
    }

    /// Config hostunu uygulamaya aktarır (ADR 0005 eki): bağlantı bilgileri
    /// kayıtlı hosta kopyalanır, favori/grup/etiketler taşınır, config hostu
    /// listede gizlenir. `~/.ssh/config`e dokunulmaz. Geçersiz `IdentityFile`
    /// ya da `ProxyJump` değeri aktarılmaz. Adres geçersizse `None`.
    pub fn import_config(&mut self, entry: &HostEntry) -> Option<SavedId> {
        let alias = entry.alias.as_str();
        let hostname = Hostname::new(entry.hostname.as_deref().unwrap_or(alias)).ok()?;
        let conn = Connection {
            label: HostLabel::new(alias).ok()?,
            hostname,
            user: entry.user.as_deref().and_then(|u| Username::new(u).ok()),
            port: entry.port.and_then(|p| p.to_string().parse().ok()),
            identity: entry
                .identity_file
                .as_deref()
                .and_then(|i| IdentityFile::new(i).ok()),
            jump: entry
                .proxy_jump
                .as_deref()
                .filter(|j| !j.eq_ignore_ascii_case("none"))
                .and_then(|j| JumpHosts::new(j).ok()),
        };
        let key = HostKey::Config(entry.alias.clone());
        let meta = self.meta(&key);
        self.hosts.remove(alias);
        let id = self.add_saved(conn, meta);
        if let Some(host) = self.saved.iter_mut().find(|h| h.id == id) {
            host.imported_from = Some(alias.to_string());
        }
        if !self.hidden.iter().any(|a| a == alias) {
            self.hidden.push(alias.to_string());
        }
        Some(id)
    }

    // Gösterim

    /// Ekranda gösterilecek tüm hostlar: config hostları ve kayıtlı hostlar.
    /// En son bağlanılan başta; hiç bağlanılmamışlar sonda, ada göre.
    pub fn items(&self, config: &[HostEntry]) -> Vec<HostItem> {
        let mut items: Vec<HostItem> = config
            .iter()
            .filter(|e| !self.hidden.iter().any(|a| a == e.alias.as_str()))
            .map(|e| HostItem::from_config(e, self.meta(&HostKey::Config(e.alias.clone()))))
            .chain(self.saved.iter().filter_map(HostItem::from_saved))
            .collect();
        items.sort_by(|a, b| {
            // `None < Some`: ters sırada bağlanılmamışlar sona düşer.
            b.meta
                .last_used
                .cmp(&a.meta.last_used)
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                .then_with(|| a.key.cmp(&b.key))
        });
        items
    }

    /// Dosyadan okunan veriyi temizler: geçersiz host adları, grup/etiket
    /// adları ve bağlantı bilgileri atılır; boş kayıtlar silinir; kullanılan
    /// her grup listeye eklenir ve listedeki yazılışına çevrilir; tekrarlanan
    /// kayıt numaralarından yalnızca ilki tutulur.
    pub fn sanitized(mut self) -> Self {
        let hosts = std::mem::take(&mut self.hosts);
        self.hosts = hosts
            .into_iter()
            .filter(|(alias, _)| HostAlias::new(alias.as_str()).is_ok())
            .map(|(alias, mut meta)| {
                meta.sanitize();
                (alias, meta)
            })
            .filter(|(_, meta)| !meta.is_default())
            .collect();

        self.hidden.retain(|a| HostAlias::new(a).is_ok());
        self.hidden.sort();
        self.hidden.dedup();

        let mut seen = HashSet::new();
        self.saved.retain_mut(|h| {
            let first = seen.insert(h.id);
            let Some(conn) = h.connection().filter(|_| first) else {
                return false;
            };
            h.set_connection(conn);
            h.meta.sanitize();
            true
        });

        self.normalize_groups();
        self
    }

    /// Düzenlemeden sonra (dosyadan okunmamış, doğrulanmış tiplerle
    /// değiştirilmiş belge): yalnızca bütünlük kuralları, her hostu yeniden
    /// doğrulamadan. Binlerce hostta her değişiklikte tam
    /// [`HostLibrary::sanitized`] çalışmasın.
    pub fn normalized(mut self) -> Self {
        let mut seen = HashSet::new();
        self.saved.retain(|h| seen.insert(h.id));
        self.normalize_groups();
        self
    }

    /// Grup listesi: önce açıkça oluşturulanlar, sonra kullanılanlar;
    /// büyük/küçük harf farkı aynı grup sayılır ve listedeki yazılışa çevrilir.
    fn normalize_groups(&mut self) {
        // Küçük harfli ad → listedeki yazılış (binlerce hostta grup × host
        // karşılaştırması yapılmasın).
        let mut canonical: HashMap<String, GroupName> = HashMap::new();
        let used: Vec<GroupName> = self
            .hosts
            .values()
            .chain(self.saved.iter().map(|h| &h.meta))
            .filter_map(HostMeta::group)
            .collect();
        for g in self
            .groups
            .iter()
            .filter_map(|g| GroupName::new(g).ok())
            .chain(used)
        {
            canonical.entry(g.as_str().to_lowercase()).or_insert(g);
        }
        let mut groups: Vec<GroupName> = canonical.values().cloned().collect();
        groups.sort();
        self.for_each_meta(|m| {
            if let Some(g) = m.group() {
                let fixed = canonical.get(&g.as_str().to_lowercase()).cloned();
                if fixed.as_ref() != Some(&g) {
                    m.set_group(fixed);
                }
            }
        });
        self.groups = groups.into_iter().map(|g| g.0).collect();
    }
}

#[cfg(test)]
mod config_block_tests {
    use super::*;

    #[test]
    fn config_block_from_connection() {
        let conn = Connection {
            label: HostLabel::new("Ev sunucusu (NAS)").unwrap(),
            hostname: Hostname::new("192.168.1.10").unwrap(),
            user: Some(Username::new("root").unwrap()),
            port: Some("2222".parse().unwrap()),
            identity: Some(IdentityFile::new("~/.ssh/id_ed25519").unwrap()),
            jump: None,
        };
        assert_eq!(
            conn.config_block(),
            "Host ev-sunucusu-nas\n    HostName 192.168.1.10\n    User root\n    \
             Port 2222\n    IdentityFile ~/.ssh/id_ed25519\n"
        );
        let bare = Connection {
            label: HostLabel::new("***").unwrap(),
            hostname: Hostname::new("db.internal").unwrap(),
            user: None,
            port: None,
            identity: None,
            jump: None,
        };
        assert_eq!(
            bare.config_block(),
            "Host db.internal\n    HostName db.internal\n"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alias(s: &str) -> HostAlias {
        HostAlias::new(s).unwrap()
    }

    fn key(s: &str) -> HostKey {
        HostKey::Config(alias(s))
    }

    fn group(s: &str) -> GroupName {
        GroupName::new(s).unwrap()
    }

    fn tag(s: &str) -> TagName {
        TagName::new(s).unwrap()
    }

    fn conn(label: &str, host: &str) -> Connection {
        HostDraft {
            label: label.into(),
            hostname: host.into(),
            ..Default::default()
        }
        .validate()
        .unwrap()
    }

    fn entry(s: &str) -> HostEntry {
        HostEntry::new(alias(s))
    }

    #[test]
    fn display_name_validation() {
        assert_eq!(group("  Üretim  ").as_str(), "Üretim");
        assert!(GroupName::new("   ").is_err());
        assert!(GroupName::new("a\u{1b}[31m").is_err());
        assert!(GroupName::new(&"x".repeat(65)).is_err());
        assert!(TagName::new("a,b").is_err());
        assert!(TagName::new(&"x".repeat(33)).is_err());
    }

    #[test]
    fn tag_input_round_trip() {
        let tags = parse_tags(" web, Prod ,,web, db ").unwrap();
        assert_eq!(tags, [tag("db"), tag("Prod"), tag("web")]);
        assert_eq!(format_tags(&tags), "db, Prod, web");
        assert!(parse_tags("ok, a\u{7}").is_err());
        assert_eq!(parse_tags("  ").unwrap(), []);
    }

    #[test]
    fn import_config_host() {
        let mut lib = HostLibrary::default();
        let mut web = entry("web");
        web.hostname = Some("10.0.0.5".into());
        web.user = Some("deploy".into());
        web.port = Some(2222);
        web.identity_file = Some("~/.ssh/id_web".into());
        web.proxy_jump = Some("-oProxyCommand=x".into());
        lib.set_meta(
            &key("web"),
            HostMeta::new(true, Some(group("Prod")), vec![]),
        );
        let id = lib.import_config(&web).unwrap();
        let items = lib.items(&[web.clone(), entry("db")]);
        assert_eq!(items.len(), 2);
        let item = items.iter().find(|i| i.key == HostKey::Saved(id)).unwrap();
        assert_eq!(item.subtitle, "deploy@10.0.0.5:2222");
        assert!(item.meta.favorite);
        assert_eq!(item.identity.as_ref().unwrap().as_str(), "~/.ssh/id_web");
        // Geçersiz ProxyJump aktarılmaz.
        assert!(item.jump.is_none());
        assert!(!lib.meta(&key("web")).favorite);
        // Kayıtlı host silinince config hostu geri gelir.
        lib.remove_saved(id);
        assert_eq!(lib.items(&[web, entry("db")]).len(), 2);
        assert!(lib.hidden.is_empty());
    }

    #[test]
    fn host_key_tokens() {
        for k in [key("web-1"), HostKey::Saved(42)] {
            assert_eq!(HostKey::from_token(&k.token()), Some(k));
        }
        assert_eq!(HostKey::from_token("c:-oProxyCommand=x"), None);
        assert_eq!(HostKey::from_token("s:abc"), None);
        assert_eq!(HostKey::from_token("web"), None);
    }

    #[test]
    fn default_entries_are_removed() {
        let mut lib = HostLibrary::default();
        let web = key("web");
        lib.set_favorite(&web, true);
        lib.set_favorite(&web, false);
        assert_eq!(lib, HostLibrary::default());
    }

    #[test]
    fn empty_groups_are_kept_and_case_insensitive() {
        let mut lib = HostLibrary::default();
        assert!(lib.add_group(&group("Prod")));
        assert!(!lib.add_group(&group("prod")));
        lib.set_group(&key("web"), Some(group("PROD")));
        let lib = lib.sanitized();
        assert_eq!(lib.groups(), [group("Prod")]);
        assert_eq!(lib.meta(&key("web")).group(), Some(group("Prod")));
    }

    #[test]
    fn rename_and_merge_groups() {
        let mut lib = HostLibrary::default();
        lib.set_group(&key("a"), Some(group("db")));
        lib.set_group(&key("b"), Some(group("web")));
        assert!(lib.rename_group(&group("DB"), &group("Veritabanı")));
        assert_eq!(lib.meta(&key("a")).group(), Some(group("Veritabanı")));
        // Var olan bir ada çevirmek iki grubu birleştirir.
        assert!(lib.rename_group(&group("web"), &group("veritabanı")));
        assert_eq!(lib.groups(), [group("Veritabanı")]);
        assert_eq!(lib.meta(&key("b")).group(), Some(group("Veritabanı")));
        assert!(!lib.rename_group(&group("yok"), &group("x")));
    }

    #[test]
    fn delete_group_keeps_hosts() {
        let mut lib = HostLibrary::default();
        let id = lib.add_saved(
            conn("n", "nas"),
            HostMeta::new(false, Some(group("Ev")), vec![]),
        );
        lib.set_group(&key("a"), Some(group("Ev")));
        lib.delete_group(&group("ev"));
        assert!(lib.groups().is_empty());
        assert_eq!(lib.meta(&HostKey::Saved(id)).group(), None);
        assert!(lib.saved(id).is_some());
        // Bilgisi kalmayan config kaydı silinir.
        assert_eq!(lib.hosts.len(), 0);
    }

    #[test]
    fn tags_rename_and_delete() {
        let mut lib = HostLibrary::default();
        lib.set_tags(&key("a"), vec![tag("web"), tag("prod")]);
        lib.set_tags(&key("b"), vec![tag("Web")]);
        assert_eq!(lib.tags(), [tag("prod"), tag("Web")]);
        lib.rename_tag(&tag("web"), &tag("http"));
        assert_eq!(lib.meta(&key("a")).tags(), [tag("http"), tag("prod")]);
        assert_eq!(lib.meta(&key("b")).tags(), [tag("http")]);
        lib.delete_tag(&tag("HTTP"));
        assert_eq!(lib.tags(), [tag("prod")]);
        assert!(!lib.hosts.contains_key("b"));
    }

    #[test]
    fn draft_validation() {
        let ok = HostDraft {
            label: "".into(),
            hostname: " 10.0.0.5 ".into(),
            user: "root".into(),
            port: "2222".into(),
            ..Default::default()
        }
        .validate()
        .unwrap();
        assert_eq!(ok.label.as_str(), "10.0.0.5");
        assert_eq!(ok.port.map(Port::get), Some(2222));

        let bad = HostDraft {
            label: "a\u{1b}".into(),
            hostname: "-oProxyCommand=x".into(),
            user: "a b".into(),
            port: "0".into(),
            identity: "id_rsa".into(),
            jump: "-x".into(),
        }
        .validate()
        .unwrap_err();
        let fields: Vec<DraftField> = bad.iter().map(|(f, _)| *f).collect();
        assert_eq!(
            fields,
            [
                DraftField::Hostname,
                DraftField::User,
                DraftField::Port,
                DraftField::Identity,
                DraftField::Jump,
                DraftField::Label
            ]
        );
    }

    #[test]
    fn saved_hosts_lifecycle() {
        let mut lib = HostLibrary::default();
        let a = lib.add_saved(conn("Sunucu", "srv"), HostMeta::default());
        let b = lib.add_saved(conn("", "nas.lan"), HostMeta::new(true, None, vec![]));
        assert_ne!(a, b);
        assert!(lib.update_saved(a, conn("Yeni ad", "srv2")));
        assert_eq!(lib.saved(a).unwrap().draft().hostname, "srv2");
        assert!(lib.is_favorite(&HostKey::Saved(b)));
        lib.remove_saved(a);
        assert!(lib.saved(a).is_none());
        assert!(!lib.update_saved(a, conn("x", "y")));
    }

    #[test]
    fn items_merge_config_and_saved() {
        let mut lib = HostLibrary::default();
        lib.add_saved(
            HostDraft {
                label: "Ana sunucu".into(),
                hostname: "10.0.0.1".into(),
                user: "root".into(),
                port: "2222".into(),
                identity: "~/.ssh/id_ed25519".into(),
                jump: "bastion".into(),
            }
            .validate()
            .unwrap(),
            HostMeta::new(false, None, vec![tag("prod")]),
        );
        let items = lib.items(&[entry("web"), entry("bastion")]);
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Ana sunucu", "bastion", "web"]);
        assert_eq!(items[0].subtitle, "root@10.0.0.1:2222");
        assert!(items[0].matches("PROD"));
        assert!(!items[1].matches("prod"));
        assert_eq!(
            items[0].session().title(),
            "Ana sunucu",
            "sekme başlığı hostun adıdır"
        );
    }

    #[test]
    fn sanitize_drops_invalid_data() {
        let lib: HostLibrary = toml::from_str(
            r#"
            [hosts."-evil"]
            favorite = true
            [hosts.web]
            group = "  Prod "
            tags = ["b", "a", "A", "x,y", ""]
            [hosts.db]
            group = ""
            [hosts.empty]

            [[saved]]
            id = 1
            label = "ok"
            hostname = "srv"
            [[saved]]
            id = 2
            label = "kötü"
            hostname = "-oProxyCommand=sh"
            [[saved]]
            id = 3
            label = "port"
            hostname = "srv"
            port = 0
            [[saved]]
            id = 1
            label = "tekrar"
            hostname = "srv"
            "#,
        )
        .unwrap();
        let lib = lib.sanitized();
        assert!(!lib.is_favorite(&key("evil")));
        let web = lib.meta(&key("web"));
        assert_eq!(web.group(), Some(group("Prod")));
        assert_eq!(web.tags(), [tag("a"), tag("b")]);
        assert_eq!(lib.hosts.len(), 1);
        assert_eq!(lib.saved.len(), 1);
        assert_eq!(lib.saved(1).unwrap().draft().label, "ok");
        assert_eq!(lib.groups(), [group("Prod")]);
    }

    #[test]
    fn os_is_kept_per_host_and_unknown_ids_dropped() {
        let mut lib: HostLibrary = toml::from_str(
            r#"
            [hosts.a]
            os = "ubuntu"
            [hosts.b]
            os = "plan9"
            favorite = true
            "#,
        )
        .unwrap();
        lib = lib.sanitized();
        assert_eq!(lib.meta(&key("a")).os(), Some(OsKind::Ubuntu));
        assert_eq!(lib.meta(&key("b")).os(), None);
        lib.set_os(&key("c"), Some(OsKind::Debian));
        assert_eq!(lib.meta(&key("c")).os(), Some(OsKind::Debian));
    }

    #[test]
    fn saved_host_keeps_identity_and_jump() {
        let mut lib = HostLibrary::default();
        let conn = HostDraft {
            hostname: "srv".into(),
            identity: "~/.ssh/work".into(),
            jump: "ops@bastion:2222".into(),
            ..Default::default()
        }
        .validate()
        .unwrap();
        let id = lib.add_saved(conn, HostMeta::default());
        let text = toml::to_string_pretty(&lib).unwrap();
        let back: HostLibrary = toml::from_str(&text).unwrap();
        let back = back.sanitized();
        let draft = back.saved(id).unwrap().draft();
        assert_eq!(draft.identity, "~/.ssh/work");
        assert_eq!(draft.jump, "ops@bastion:2222");
        // Dosyada elle bozulmuş yol: kayıt atılır.
        let bad: HostLibrary = toml::from_str(
            "[[saved]]\nid = 1\nlabel = \"x\"\nhostname = \"srv\"\nidentity_file = \"-oProxyCommand=x\"\n",
        )
        .unwrap();
        assert!(bad.sanitized().saved(1).is_none());
    }

    #[test]
    fn version_1_file_is_read() {
        let lib: HostLibrary = toml::from_str(
            r#"
            schema_version = 1
            [hosts.db]
            favorite = true
            [hosts.web]
            group = "Üretim"
            "#,
        )
        .unwrap();
        let lib = lib.sanitized();
        assert!(lib.is_favorite(&key("db")));
        assert_eq!(lib.groups(), [group("Üretim")]);
    }

    #[test]
    fn toml_round_trip() {
        let mut lib = HostLibrary::default();
        lib.set_favorite(&key("web"), true);
        lib.set_group(&key("db"), Some(group("Veritabanı")));
        lib.add_group(&group("Boş"));
        lib.set_tags(&key("db"), vec![tag("pg")]);
        lib.add_saved(
            conn("Ev", "nas.lan"),
            HostMeta::new(true, Some(group("Ev")), vec![tag("nas")]),
        );
        let text = toml::to_string_pretty(&lib).unwrap();
        let back: HostLibrary = toml::from_str(&text).unwrap();
        assert_eq!(back.sanitized(), lib.sanitized());
    }

    #[test]
    fn items_start_with_most_recently_used() {
        let mut lib = HostLibrary::default();
        let saved = lib.add_saved(conn("", "nas.lan"), HostMeta::default());
        lib.mark_used(&key("web"), 100);
        lib.mark_used(&HostKey::Saved(saved), 200);
        let labels = |lib: &HostLibrary| -> Vec<String> {
            lib.items(&[entry("db"), entry("web"), entry("app")])
                .into_iter()
                .map(|i| i.label)
                .collect()
        };
        // Bağlanılanlar yeniden eskiye, kalanlar ada göre.
        assert_eq!(labels(&lib), ["nas.lan", "web", "app", "db"]);
        lib.mark_used(&key("web"), 300);
        assert_eq!(labels(&lib), ["web", "nas.lan", "app", "db"]);
    }

    #[test]
    fn last_used_survives_editing_and_round_trip() {
        let mut lib = HostLibrary::default();
        lib.mark_used(&key("web"), 42);
        lib.set_meta(&key("web"), HostMeta::new(true, None, vec![]));
        assert_eq!(lib.meta(&key("web")).last_used(), Some(42));
        assert!(lib.is_favorite(&key("web")));
        let text = toml::to_string_pretty(&lib).unwrap();
        let back: HostLibrary = toml::from_str(&text).unwrap();
        assert_eq!(back.sanitized().meta(&key("web")).last_used(), Some(42));
    }

    #[test]
    fn add_tag_keeps_existing_and_ignores_duplicates() {
        let mut lib = HostLibrary::default();
        let tag = |s: &str| TagName::new(s).unwrap();
        lib.set_tags(&key("web"), vec![tag("prod")]);
        lib.add_tag(&key("web"), &tag("http"));
        lib.add_tag(&key("web"), &tag("PROD"));
        assert_eq!(lib.meta(&key("web")).tags(), [tag("http"), tag("prod")]);
    }

    #[test]
    fn connection_preview_matches_command() {
        let draft = HostDraft {
            label: "web".into(),
            hostname: "10.0.1.11".into(),
            user: "deploy".into(),
            port: "2222".into(),
            identity: "~/.ssh/id_ed25519".into(),
            jump: "bastion".into(),
        };
        let conn = draft.validate().expect("geçerli taslak");
        assert_eq!(
            conn.session().preview(),
            "ssh -i ~/.ssh/id_ed25519 -o IdentitiesOnly=yes -J bastion -l deploy -p 2222 -- 10.0.1.11"
        );
        let plain = HostDraft {
            label: "a".into(),
            hostname: "example.com".into(),
            ..HostDraft::default()
        };
        let conn = plain.validate().expect("geçerli taslak");
        assert_eq!(conn.session().preview(), "ssh -- example.com");
    }

    #[test]
    fn normalized_matches_sanitized_after_edits() {
        let mut lib = HostLibrary::default();
        let conn = |name: &str| Connection {
            label: HostLabel::new(name).unwrap(),
            hostname: Hostname::new("10.0.0.1").unwrap(),
            user: None,
            port: None,
            identity: None,
            jump: None,
        };
        let a = lib.add_saved(conn("a"), HostMeta::default());
        let b = lib.add_saved(conn("b"), HostMeta::default());
        let keys = [HostKey::Saved(a), HostKey::Saved(b)];
        lib.set_group_many(&keys, Some(GroupName::new("Prod").unwrap()));
        lib.set_group(&HostKey::Saved(b), Some(GroupName::new("prod").unwrap()));
        lib.add_tag_many(&keys, &TagName::new("web").unwrap());
        lib.set_favorite_many(&keys, true);
        let normalized = lib.clone().normalized();
        assert_eq!(normalized, lib.sanitized());
        assert_eq!(normalized.groups(), [GroupName::new("Prod").unwrap()]);
        assert!(normalized.meta(&HostKey::Saved(b)).favorite);
    }

    #[test]
    fn seeded_ids_and_legacy_reassignment() {
        let mut lib = HostLibrary::default();
        let old = lib.add_saved(conn("eski", "10.0.0.1"), HostMeta::default());
        assert_eq!(old, 1);
        // Tohumsuz kütüphanede taşıma yapılmaz.
        assert!(lib.reassign_legacy_ids().is_empty());
        lib.set_id_seed(42);
        let fresh = lib.add_saved(conn("yeni", "10.0.0.2"), HostMeta::default());
        assert!(!crate::ids::HOST_IDS.is_legacy(fresh));
        let moved = lib.reassign_legacy_ids();
        assert_eq!(moved.len(), 1);
        let (from, to) = moved[0];
        assert_eq!(from, old);
        assert!(!crate::ids::HOST_IDS.is_legacy(to) && to != fresh);
        assert!(lib.saved(old).is_none());
        assert_eq!(
            lib.saved(to).unwrap().connection().unwrap().label.as_str(),
            "eski"
        );
        // İkinci kez: taşınacak bir şey kalmadı.
        assert!(lib.reassign_legacy_ids().is_empty());
        // Numara TOML'da yazılıp okunabilir.
        let text = toml::to_string(&lib).unwrap();
        let back: HostLibrary = toml::from_str(&text).unwrap();
        assert!(back.saved(to).is_some());
    }
}
