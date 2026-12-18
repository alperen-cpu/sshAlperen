//! Host listesinde gösterilen kayıt.

use crate::validate::HostAlias;

/// `~/.ssh/config` içindeki somut bir host.
///
/// Bağlantı her zaman `alias` üzerinden kurulur (`ssh -- <alias>`); OpenSSH
/// ayarları kendisi uygular. `hostname`, `user`, `port` yalnızca arayüzde
/// gösterim ve arama içindir, komut satırına girmez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostEntry {
    pub alias: HostAlias,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    /// İlk `IdentityFile` (yalnızca uygulamaya aktarırken kullanılır).
    pub identity_file: Option<String>,
    /// `ProxyJump` (yalnızca uygulamaya aktarırken kullanılır).
    pub proxy_jump: Option<String>,
    /// `ProxyCommand` tanımlı mı (`none` dışında). Değeri hiçbir yerde
    /// kullanılmaz; yalnızca hosta doğrudan ulaşılamayacağını bildirir.
    pub proxy_command: bool,
    /// Ana config dosyasında ilk `Host` satırının numarası (1'den); host
    /// `Include` ile geldiyse `None`. Yalnızca arayüzde gösterilir.
    pub line: Option<usize>,
}

impl HostEntry {
    pub fn new(alias: HostAlias) -> Self {
        Self {
            alias,
            hostname: None,
            user: None,
            port: None,
            identity_file: None,
            proxy_jump: None,
            proxy_command: false,
            line: None,
        }
    }

    /// Arayüzde alt satırda gösterilecek `user@hostname:port` metni.
    pub fn subtitle(&self) -> String {
        let mut s = String::new();
        if let Some(user) = &self.user {
            s.push_str(user);
            s.push('@');
        }
        s.push_str(self.hostname.as_deref().unwrap_or(self.alias.as_str()));
        if let Some(port) = self.port.filter(|&p| p != 22) {
            s.push_str(&format!(":{port}"));
        }
        s
    }

    /// Arama metniyle eşleşiyor mu (büyük/küçük harf duyarsız; boş metin her şeyle eşleşir).
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty()
            || self.alias.as_str().to_lowercase().contains(&q)
            || self.subtitle().to_lowercase().contains(&q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> HostEntry {
        HostEntry {
            alias: HostAlias::new("web").unwrap(),
            hostname: Some("10.0.0.5".into()),
            user: Some("deploy".into()),
            port: Some(2222),
            identity_file: None,
            proxy_jump: None,
            proxy_command: false,
            line: None,
        }
    }

    #[test]
    fn subtitle_formats() {
        assert_eq!(entry().subtitle(), "deploy@10.0.0.5:2222");
        let bare = HostEntry::new(HostAlias::new("nas").unwrap());
        assert_eq!(bare.subtitle(), "nas");
    }

    #[test]
    fn search() {
        assert!(entry().matches(""));
        assert!(entry().matches("WEB"));
        assert!(entry().matches("10.0.0"));
        assert!(!entry().matches("db"));
    }
}
