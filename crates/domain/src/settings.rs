//! Kullanıcı ayarlarının modeli. Kalıcılık `store` crate'inin işidir.
//!
//! Uyumluluk kuralları:
//! - Her alanın varsayılanı vardır (`#[serde(default)]`), eksik alan hata değildir.
//! - Bilinmeyen alanlar yok sayılır; daha yeni bir sürümün yazdığı dosya okunabilir.
//! - `schema_version` bilinen sürümden büyükse `store` dosyayı **yazmaz**.

use serde::{Deserialize, Serialize};

use crate::library::HostKey;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub appearance: Appearance,
    pub terminal: TerminalSettings,
    pub updates: UpdateSettings,
    pub hosts: HostSettings,
    pub vault: VaultSettings,
    pub session_log: SessionLogSettings,
    pub sync: SyncSettings,
    pub ai: AiSettings,
}

impl Settings {
    /// 2: oturum kayıtları varsayılan açık oldu (ADR 0024 eki).
    pub const CURRENT_VERSION: u32 = 2;

    /// Değerleri güvenli aralıklara çeker. Dosyadan okunan her ayar bundan geçer.
    pub fn sanitized(mut self) -> Self {
        // Sürüm 1'de kayıt varsayılan kapalıydı ve dosyaya `false` yazılıyordu;
        // geçişte açılır. Sonra kapatılırsa (sürüm 2) kapalı kalır.
        if self.schema_version < 2 {
            self.session_log.enabled = true;
            self.schema_version = 2;
        }
        self.terminal.scrollback_lines = self
            .terminal
            .scrollback_lines
            .min(TerminalSettings::MAX_SCROLLBACK);
        self.terminal.font = self
            .terminal
            .font
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty() && f.len() <= 200 && !f.chars().any(char::is_control));
        self.vault.auto_lock_minutes = VaultSettings::nearest_choice(self.vault.auto_lock_minutes);
        self.session_log.keep_days = SessionLogSettings::nearest_choice(self.session_log.keep_days);
        self.sync = self.sync.sanitized();
        self.ai = self.ai.sanitized();
        self
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            appearance: Appearance::default(),
            terminal: TerminalSettings::default(),
            updates: UpdateSettings::default(),
            hosts: HostSettings::default(),
            vault: VaultSettings::default(),
            session_log: SessionLogSettings::default(),
            sync: SyncSettings::default(),
            ai: AiSettings::default(),
        }
    }
}

/// Yapay zekâ erişimi (ADR 0029). Cihaza özgüdür, eşitlenmez.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    /// Köprü soketi açık mı. Varsayılan kapalı.
    pub enabled: bool,
    /// İzinli hostlar (`HostKey::token`); sıralı ve tekrarsız.
    hosts: Vec<String>,
    /// Root'a geçmenin istenebildiği hostlar; izinli değilse anlamsızdır.
    root_hosts: Vec<String>,
}

fn tidy(tokens: &mut Vec<String>) {
    tokens.retain(|t| HostKey::from_token(t).is_some());
    tokens.sort();
    tokens.dedup();
}

fn set_member(tokens: &mut Vec<String>, host: &HostKey, member: bool) {
    let token = host.token();
    match (tokens.binary_search(&token), member) {
        (Err(i), true) => tokens.insert(i, token),
        (Ok(i), false) => {
            tokens.remove(i);
        }
        _ => {}
    }
}

impl AiSettings {
    pub fn sanitized(mut self) -> Self {
        tidy(&mut self.hosts);
        tidy(&mut self.root_hosts);
        self
    }

    pub fn is_allowed(&self, host: &HostKey) -> bool {
        self.hosts.binary_search(&host.token()).is_ok()
    }

    pub fn set_allowed(&mut self, host: &HostKey, allowed: bool) {
        set_member(&mut self.hosts, host, allowed);
        if !allowed {
            set_member(&mut self.root_hosts, host, false);
        }
    }

    pub fn is_root_allowed(&self, host: &HostKey) -> bool {
        self.is_allowed(host) && self.root_hosts.binary_search(&host.token()).is_ok()
    }

    pub fn set_root_allowed(&mut self, host: &HostKey, allowed: bool) {
        let allowed = allowed && self.is_allowed(host);
        set_member(&mut self.root_hosts, host, allowed);
    }
}

/// Cihazlar arası eşitleme (ADR 0027). Bu ayarlar cihaza özgüdür, eşitlenmez.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncSettings {
    /// Eşitleme klasörü (mutlak yol); `None`: eşitleme kapalı.
    pub folder: Option<String>,
    /// Klasörün GIO adresi (ör. `google-drive://…`): ağ klasörü bağlı
    /// değilse (açılışta GNOME Drive'ı bağlamaz) bununla bağlanır.
    pub folder_uri: Option<String>,
    /// Bu cihazın kimliği (paket dosyasının adında); eşitleme açılırken üretilir.
    pub device: Option<String>,
    /// Son başarılı eşitlemenin anı (Unix saniyesi).
    pub last_sync: Option<u64>,
    /// Kullanıcı "Sorma" dedi: kasa açılınca eşitleme önerilmez.
    pub never_offer: bool,
    /// Eşitleme klasörüne son genel yedeğin alındığı an (günde bir).
    pub last_backup: Option<u64>,
    /// Google Drive ile eşitleniyorsa hesabın adı (ADR 0028). O zaman
    /// `folder` boştur; oturum belirteci kasada durur.
    pub drive_account: Option<String>,
}

impl SyncSettings {
    /// Cihaz kimliğinin en büyük uzunluğu.
    pub const MAX_DEVICE_LEN: usize = 32;

    /// Eşitleme açık mı (klasör ya da Drive, ve cihaz kimliği geçerli)?
    pub fn is_enabled(&self) -> bool {
        (self.folder.is_some() || self.drive_account.is_some()) && self.device.is_some()
    }

    /// Google Drive ile mi eşitleniyor?
    pub fn uses_drive(&self) -> bool {
        self.drive_account.is_some() && self.device.is_some()
    }

    /// Cihaz kimliği yalnızca küçük harf onaltılık rakamlardır (dosya adında
    /// kullanılır); klasör mutlak, denetim karaktersiz bir yol olmalıdır.
    /// Biri geçersizse eşitleme kapalı sayılır.
    pub fn sanitized(mut self) -> Self {
        self.folder = self
            .folder
            .filter(|f| f.starts_with('/') && f.len() <= 4096 && !f.chars().any(char::is_control));
        self.device = self.device.filter(|d| Self::is_device_id(d));
        self.folder_uri = self
            .folder_uri
            .filter(|u| u.contains("://") && u.len() <= 4096 && !u.chars().any(char::is_control));
        self.drive_account = self.drive_account.filter(|a| crate::gdrive::is_account(a));
        // İkisi birden olmaz: Drive varsa klasör yok sayılır.
        if self.drive_account.is_some() {
            self.folder = None;
            self.folder_uri = None;
        }
        if (self.folder.is_none() && self.drive_account.is_none()) || self.device.is_none() {
            self.folder = None;
            self.drive_account = None;
            self.device = None;
        }
        self
    }

    pub fn is_device_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= Self::MAX_DEVICE_LEN
            && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }
}

/// Otomatik oturum kayıtları (ADR 0024).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionLogSettings {
    /// Her ssh oturumunun ekran dökümü dosyaya yazılır. Varsayılan açık;
    /// Tercihler'den kapatılabilir.
    pub enabled: bool,
    /// Bu kadar günden eski kayıtlar açılışta silinir.
    pub keep_days: u32,
}

impl SessionLogSettings {
    /// Tercihlerdeki seçenekler (gün).
    pub const CHOICES: [u32; 4] = [7, 30, 90, 365];

    /// En yakın seçenek (dosyadaki değer elle değiştirilmiş olabilir).
    pub fn nearest_choice(days: u32) -> u32 {
        Self::CHOICES
            .into_iter()
            .min_by_key(|c| c.abs_diff(days))
            .unwrap_or(30)
    }
}

impl Default for SessionLogSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            keep_days: 30,
        }
    }
}

/// Şifreli kasa (ADR 0007, ADR 0017).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultSettings {
    /// Uygulamada bu kadar dakika klavye/fare işlemi olmazsa kasa kilitlenir;
    /// `0`: kapalı. Yalnızca `AUTO_LOCK_CHOICES` değerleri kullanılır.
    pub auto_lock_minutes: u32,
}

impl VaultSettings {
    /// Tercihlerde sunulan süreler (dakika); `0` kapalı.
    pub const AUTO_LOCK_CHOICES: [u32; 5] = [0, 5, 15, 30, 60];

    /// Dosyadan gelen değeri sunulan en yakın süreye çeker (eşitlikte kısa olan).
    pub fn nearest_choice(minutes: u32) -> u32 {
        Self::AUTO_LOCK_CHOICES
            .into_iter()
            .min_by_key(|c| c.abs_diff(minutes))
            .unwrap_or(0)
    }

    /// Otomatik kilit süresi; kapalıysa `None`.
    pub fn auto_lock(&self) -> Option<std::time::Duration> {
        (self.auto_lock_minutes > 0)
            .then(|| std::time::Duration::from_secs(u64::from(self.auto_lock_minutes) * 60))
    }
}

/// Hostlar ekranı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostSettings {
    /// Kartlarda erişilebilirlik noktası: SSH portuna yalnızca TCP bağlantısı
    /// denenir (ADR 0014).
    pub reachability: bool,
    /// Aynı hedefe açılan sekmeler ve SFTP tek bağlantıyı paylaşır
    /// (`ControlMaster`, ADR 0023). Varsayılan kapalı.
    pub share_connections: bool,
}

impl Default for HostSettings {
    fn default() -> Self {
        Self {
            reachability: true,
            share_connections: false,
        }
    }
}

/// Yeni sürüm denetimi (ADR 0012).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Açılışta ve günde bir GitHub'a son sürüm sorulur.
    pub check: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self { check: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub color_scheme: ColorScheme,
    /// Hostlar ekranının görünümü.
    pub host_view: HostView,
}

/// Hostların ızgara (kutucuk) ya da liste (satır) olarak gösterilmesi.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostView {
    #[default]
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalSettings {
    /// Pango yazı tipi tanımı, ör. `"JetBrains Mono 11"`. Yoksa sistem eş aralıklı yazı tipi.
    pub font: Option<String>,
    pub scrollback_lines: u32,
    /// Birden çok satırlı metin yapıştırılmadan önce sorulur
    /// (`domain::paste`); her satır komut olarak çalışabilir.
    pub confirm_multiline_paste: bool,
}

impl TerminalSettings {
    pub const MAX_SCROLLBACK: u32 = 100_000;
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            font: None,
            scrollback_lines: 10_000,
            confirm_multiline_paste: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_unknown_fields_are_tolerated() {
        let s: Settings =
            toml::from_str("[terminal]\nscrollback_lines = 500\nfuture_key = 1\n").unwrap();
        assert_eq!(s.terminal.scrollback_lines, 500);
        assert_eq!(s.schema_version, Settings::CURRENT_VERSION);
        assert_eq!(s.appearance.color_scheme, ColorScheme::System);
        // Eski sürümlerin `[sessions] detect_os` ayarı artık yok sayılır.
        let old: Settings = toml::from_str("[sessions]\ndetect_os = false\n").unwrap();
        assert_eq!(old, Settings::default());
    }

    #[test]
    fn auto_lock_is_off_by_default_and_snaps_to_choices() {
        assert_eq!(Settings::default().vault.auto_lock(), None);
        let s: Settings = toml::from_str("[vault]\nauto_lock_minutes = 14\n").unwrap();
        assert_eq!(s.sanitized().vault.auto_lock_minutes, 15);
        let s: Settings = toml::from_str("[vault]\nauto_lock_minutes = 4000000000\n").unwrap();
        let s = s.sanitized();
        assert_eq!(s.vault.auto_lock_minutes, 60);
        assert_eq!(
            s.vault.auto_lock(),
            Some(std::time::Duration::from_secs(3600))
        );
        let s: Settings = toml::from_str("[vault]\nauto_lock_minutes = 2\n").unwrap();
        assert_eq!(s.sanitized().vault.auto_lock(), None);
    }

    #[test]
    fn session_log_is_on_by_default_and_snaps_to_choices() {
        assert!(Settings::default().session_log.enabled);
        let s: Settings =
            toml::from_str("[session_log]\nenabled = true\nkeep_days = 100\n").unwrap();
        let s = s.sanitized();
        assert!(s.session_log.enabled);
        assert_eq!(s.session_log.keep_days, 90);
    }

    #[test]
    fn version_1_turns_session_log_on_but_version_2_keeps_choice() {
        let old: Settings =
            toml::from_str("schema_version = 1\n[session_log]\nenabled = false\n").unwrap();
        let old = old.sanitized();
        assert!(old.session_log.enabled);
        assert_eq!(old.schema_version, 2);
        let new: Settings =
            toml::from_str("schema_version = 2\n[session_log]\nenabled = false\n").unwrap();
        assert!(!new.sanitized().session_log.enabled);
    }

    #[test]
    fn sanitize_clamps_values() {
        let mut s = Settings::default();
        s.terminal.scrollback_lines = u32::MAX;
        s.terminal.font = Some("  \u{7}bad ".into());
        let s = s.sanitized();
        assert_eq!(
            s.terminal.scrollback_lines,
            TerminalSettings::MAX_SCROLLBACK
        );
        assert_eq!(s.terminal.font, None);
    }

    #[test]
    fn drive_sync_settings() {
        let drive = SyncSettings {
            drive_account: Some("a@b.c".into()),
            folder: Some("/x".into()),
            device: Some("0a1b".into()),
            ..Default::default()
        }
        .sanitized();
        assert!(drive.is_enabled() && drive.uses_drive());
        assert_eq!(drive.folder, None);
        let bad = SyncSettings {
            drive_account: Some("a\nb".into()),
            device: Some("0a1b".into()),
            ..Default::default()
        };
        assert!(!bad.sanitized().is_enabled());
    }

    #[test]
    fn sync_settings_reject_bad_values() {
        let ok = SyncSettings {
            folder: Some("/home/a/Drive/ssh".into()),
            device: Some("0a1b2c".into()),
            ..Default::default()
        };
        assert!(ok.clone().sanitized().is_enabled());
        let bad_device = SyncSettings {
            device: Some("../x".into()),
            ..ok.clone()
        };
        assert_eq!(bad_device.sanitized(), SyncSettings::default());
        let relative = SyncSettings {
            folder: Some("Drive".into()),
            ..ok
        };
        assert!(!relative.sanitized().is_enabled());
        let uri = SyncSettings {
            folder: Some("/run/user/1000/gvfs/drive/ssh".into()),
            device: Some("0a1b2c".into()),
            folder_uri: Some("google-drive://ben@ornek/ssh".into()),
            ..Default::default()
        };
        assert!(uri.clone().sanitized().folder_uri.is_some());
        let bad_uri = SyncSettings {
            folder_uri: Some("düz metin".into()),
            ..uri
        };
        assert_eq!(bad_uri.sanitized().folder_uri, None);
    }

    #[test]
    fn ai_access_is_off_and_empty_by_default() {
        assert!(!Settings::default().ai.enabled);
        let web = HostKey::from_token("c:web").unwrap();
        assert!(!Settings::default().ai.is_allowed(&web));
        let s: Settings = toml::from_str(
            "[ai]\nenabled = true\nhosts = [\"s:2\", \"c:web\", \"c:web\", \"c:-x\", \"zz\"]\n",
        )
        .unwrap();
        let mut ai = s.sanitized().ai;
        assert_eq!(ai.hosts, ["c:web", "s:2"]);
        assert!(ai.is_allowed(&web));
        assert!(!ai.is_root_allowed(&web));
        ai.set_root_allowed(&web, true);
        assert!(ai.is_root_allowed(&web));
        ai.set_allowed(&web, false);
        ai.set_allowed(&web, false);
        ai.set_root_allowed(&web, true);
        assert!(!ai.is_root_allowed(&web));
        assert!(!ai.is_allowed(&web));
        ai.set_allowed(&web, true);
        assert!(!ai.is_root_allowed(&web));
        assert_eq!(ai.hosts, ["c:web", "s:2"]);
    }
}
