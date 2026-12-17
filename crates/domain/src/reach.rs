//! Host erişilebilirliği (ADR 0014): kartta gösterilen "sunucu açık mı"
//! noktası. Denetim yalnızca hostun SSH portuna kurulan bir TCP
//! bağlantısıdır; hiçbir veri gönderilmez, kimlik doğrulanmaz.
//!
//! Burada yalnızca karar vardır: hangi hosta, hangi adrese ve porta
//! bakılabileceği. Atlama sunucusu ya da `ProxyCommand` ile ulaşılan hostlara
//! doğrudan bakmak yanıltıcı olur (dışarıdan kapalı görünür); onlar denetlenmez.

use crate::host::HostEntry;
use crate::validate::{Hostname, Port};

/// SSH'nin varsayılan portu.
pub const SSH_PORT: u16 = 22;

/// Doğrudan TCP bağlantısı kurulacak adres.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProbeTarget {
    pub host: Hostname,
    pub port: u16,
}

impl ProbeTarget {
    /// Config hostu: `HostName` (yoksa host adı) ve `Port`. Proxy ile
    /// ulaşılan ya da adı `%` belirteci içeren hostlar için `None`.
    pub fn for_config(entry: &HostEntry) -> Option<Self> {
        if entry.proxy_jump.is_some() || entry.proxy_command {
            return None;
        }
        let name = entry.hostname.as_deref().unwrap_or(entry.alias.as_str());
        if name.contains('%') {
            return None;
        }
        Some(Self {
            host: Hostname::new(name).ok()?,
            port: entry.port.filter(|p| *p != 0).unwrap_or(SSH_PORT),
        })
    }

    /// Uygulamada kayıtlı host: atlama sunucusu varsa `None`.
    pub fn for_saved(host: &Hostname, port: Option<Port>, has_jump: bool) -> Option<Self> {
        (!has_jump).then(|| Self {
            host: host.clone(),
            port: port.map_or(SSH_PORT, Port::get),
        })
    }
}

/// Bir hostun son bilinen durumu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reachability {
    /// Henüz bakılmadı ya da bakılamaz (proxy arkasında).
    #[default]
    Unknown,
    /// Port bağlantı kabul etti.
    Up,
    /// Bağlantı reddedildi, zaman aşımı ya da ad çözülemedi.
    Down,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::HostAlias;

    fn entry(alias: &str) -> HostEntry {
        HostEntry::new(HostAlias::new(alias).unwrap())
    }

    #[test]
    fn config_target_uses_hostname_and_port() {
        let mut e = entry("web");
        assert_eq!(
            ProbeTarget::for_config(&e),
            Some(ProbeTarget {
                host: Hostname::new("web").unwrap(),
                port: 22
            })
        );
        e.hostname = Some("10.0.0.5".into());
        e.port = Some(2222);
        let t = ProbeTarget::for_config(&e).unwrap();
        assert_eq!((t.host.as_str(), t.port), ("10.0.0.5", 2222));
    }

    #[test]
    fn proxied_or_templated_hosts_are_not_probed() {
        let mut e = entry("a");
        e.proxy_jump = Some("gw".into());
        assert_eq!(ProbeTarget::for_config(&e), None);
        let mut e = entry("b");
        e.proxy_command = true;
        assert_eq!(ProbeTarget::for_config(&e), None);
        let mut e = entry("c");
        e.hostname = Some("%h.internal".into());
        assert_eq!(ProbeTarget::for_config(&e), None);
        // Config'teki doğrulanmamış ad seçenek gibi görünüyorsa kullanılmaz.
        let mut e = entry("d");
        e.hostname = Some("-oProxyCommand=x".into());
        assert_eq!(ProbeTarget::for_config(&e), None);
    }

    #[test]
    fn saved_target() {
        let host = Hostname::new("192.168.1.10").unwrap();
        let t = ProbeTarget::for_saved(&host, "2200".parse().ok(), false).unwrap();
        assert_eq!(t.port, 2200);
        assert_eq!(ProbeTarget::for_saved(&host, None, false).unwrap().port, 22);
        assert_eq!(ProbeTarget::for_saved(&host, None, true), None);
    }
}
