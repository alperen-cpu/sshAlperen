//! Kayıtlı port yönlendirme kuralları (ADR 0022): `-L`, `-R`, `-D`.
//!
//! Yazım (tercihte ve dosyada aynı): `L 8080:localhost:80`,
//! `R 9000:localhost:3000`, `D 1080`. Dinleme adresi verilemez: ssh'nin
//! varsayılanı (yalnızca bu bilgisayar / sunucunun `GatewayPorts` ayarı)
//! geçerlidir; kural ağa açılan bir dinleyici kuramaz. Hedef host doğrulanmış
//! `Hostname`, portlar `Port`; argüman tek parça ve `--`dan önce.

use std::fmt;

use thiserror::Error;

use crate::validate::{Hostname, Port};

/// Host başına en çok kural.
pub const MAX_FORWARDS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardKind {
    /// Bu bilgisayardaki port → sunucunun gördüğü hedef.
    Local,
    /// Sunucudaki port → bu bilgisayarın gördüğü hedef.
    Remote,
    /// Bu bilgisayarda SOCKS vekili.
    Dynamic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortForward {
    pub kind: ForwardKind,
    pub listen: Port,
    /// `Local`/`Remote`da hedef; `Dynamic`de yok.
    pub target: Option<(Hostname, Port)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ForwardError {
    #[error("kural L, R ya da D ile başlamalı (ör. L 8080:localhost:80, D 1080)")]
    Kind,
    #[error("port 1–65535 arasında olmalı")]
    Port,
    #[error("hedef host:port biçiminde olmalı (ör. localhost:80)")]
    Target,
}

fn port(s: &str) -> Result<Port, ForwardError> {
    s.parse().map_err(|_| ForwardError::Port)
}

impl PortForward {
    /// `L 8080:localhost:80` / `D 1080` (büyük/küçük harf, boşluk serbest).
    pub fn parse(text: &str) -> Result<Self, ForwardError> {
        let text = text.trim();
        let mut chars = text.chars();
        let kind = match chars.next().map(|c| c.to_ascii_uppercase()) {
            Some('L') => ForwardKind::Local,
            Some('R') => ForwardKind::Remote,
            Some('D') => ForwardKind::Dynamic,
            _ => return Err(ForwardError::Kind),
        };
        let rest = chars.as_str().trim();
        if kind == ForwardKind::Dynamic {
            return Ok(Self {
                kind,
                listen: port(rest)?,
                target: None,
            });
        }
        let (listen, target) = rest.split_once(':').ok_or(ForwardError::Target)?;
        let listen = port(listen.trim())?;
        // Hedef: `host:port` ya da `[ipv6]:port`.
        let (host, target_port) = if let Some(inner) = target.strip_prefix('[') {
            let (host, after) = inner.split_once(']').ok_or(ForwardError::Target)?;
            (host, after.strip_prefix(':').ok_or(ForwardError::Target)?)
        } else {
            target.rsplit_once(':').ok_or(ForwardError::Target)?
        };
        if host.contains('/') {
            return Err(ForwardError::Target);
        }
        let host = Hostname::new(host).map_err(|_| ForwardError::Target)?;
        Ok(Self {
            kind,
            listen,
            target: Some((host, port(target_port)?)),
        })
    }

    /// ssh argümanları: `["-L", "8080:localhost:80"]`.
    pub fn args(&self) -> [String; 2] {
        let flag = match self.kind {
            ForwardKind::Local => "-L",
            ForwardKind::Remote => "-R",
            ForwardKind::Dynamic => "-D",
        };
        [flag.to_string(), self.spec()]
    }

    fn spec(&self) -> String {
        match &self.target {
            Some((host, p)) => {
                let h = host.as_str();
                if h.contains(':') {
                    format!("{}:[{h}]:{}", self.listen.get(), p.get())
                } else {
                    format!("{}:{h}:{}", self.listen.get(), p.get())
                }
            }
            None => self.listen.get().to_string(),
        }
    }

    /// Kullanıcıya kısa açıklama: "localhost:8080 → db:5432 (sunucu üzerinden)".
    pub fn describe(&self) -> String {
        match (self.kind, &self.target) {
            (ForwardKind::Local, Some((h, p))) => format!(
                "Bu bilgisayarın {} portu → sunucudan {}:{}",
                self.listen.get(),
                h.as_str(),
                p.get()
            ),
            (ForwardKind::Remote, Some((h, p))) => format!(
                "Sunucunun {} portu → bu bilgisayardan {}:{}",
                self.listen.get(),
                h.as_str(),
                p.get()
            ),
            _ => format!(
                "Bu bilgisayarda {} portunda SOCKS vekili",
                self.listen.get()
            ),
        }
    }
}

/// Formdaki virgüllü liste: `L 8080:localhost:80, D 1080`. Hata kaçıncı
/// kuralda (1'den) olduğunu söyler.
pub fn parse_list(text: &str) -> Result<Vec<PortForward>, String> {
    let rules: Vec<&str> = text
        .split(',')
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .collect();
    if rules.len() > MAX_FORWARDS {
        return Err(format!("En çok {MAX_FORWARDS} kural"));
    }
    rules
        .iter()
        .enumerate()
        .map(|(i, r)| PortForward::parse(r).map_err(|e| format!("{}. kural: {e}", i + 1)))
        .collect()
}

pub fn format_list(forwards: &[PortForward]) -> String {
    forwards
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

impl fmt::Display for PortForward {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let k = match self.kind {
            ForwardKind::Local => 'L',
            ForwardKind::Remote => 'R',
            ForwardKind::Dynamic => 'D',
        };
        write!(f, "{k} {}", self.spec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_round_trips() {
        for (input, args) in [
            ("L 8080:localhost:80", ["-L", "8080:localhost:80"]),
            ("r 9000:127.0.0.1:3000", ["-R", "9000:127.0.0.1:3000"]),
            ("D 1080", ["-D", "1080"]),
            ("L 5432:[::1]:5432", ["-L", "5432:[::1]:5432"]),
            ("  l8080:db.internal:5432 ", ["-L", "8080:db.internal:5432"]),
        ] {
            let f = PortForward::parse(input).unwrap();
            assert_eq!(f.args(), args.map(str::to_string), "{input}");
            assert_eq!(PortForward::parse(&f.to_string()).unwrap(), f);
        }
    }

    #[test]
    fn list_round_trips_and_reports_position() {
        let list = parse_list(" L 8080:localhost:80 , , D 1080").unwrap();
        assert_eq!(format_list(&list), "L 8080:localhost:80, D 1080");
        assert_eq!(parse_list("").unwrap(), Vec::new());
        assert!(parse_list("D 1080, X").unwrap_err().starts_with("2. kural"));
    }

    #[test]
    fn rejects_injection_and_bind_addresses() {
        for bad in [
            "",
            "X 80",
            "D 0",
            "D 70000",
            "D -oProxyCommand=x",
            "L 8080",
            "L 8080:-oProxyCommand=x:80",
            "L 0.0.0.0:8080:localhost:80",
            "L 8080:local host:80",
            "L 8080:/tmp/sock:0",
            "L 8080:localhost:80 -D 1",
            "R 9000:localhost:",
        ] {
            assert!(PortForward::parse(bad).is_err(), "{bad:?}");
        }
    }
}
