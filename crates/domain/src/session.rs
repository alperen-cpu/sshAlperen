//! Oturum tanımı, komut satırı üretimi ve oturum durum makinesi.

use std::fmt;
use std::path::Path;

use thiserror::Error;

use crate::validate::{HostAlias, Hostname, Port, Username, ValidationError};

/// Bağlanılacak hedef.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// `~/.ssh/config` içindeki bir host; ayarları OpenSSH uygular.
    Alias(HostAlias),
    /// Kullanıcının elle yazdığı adres.
    Address {
        user: Option<Username>,
        host: Hostname,
        port: Option<Port>,
    },
}

impl Destination {
    /// Hızlı bağlan kutusuna yazılan `[user@]host[:port]` metnini çözer.
    /// IPv6 adresler köşeli parantezle yazılır: `[fe80::1]:2222`; parantezsiz
    /// birden fazla `:` içeren metin portsuz IPv6 kabul edilir.
    pub fn parse_address(input: &str) -> Result<Self, ValidationError> {
        let input = input.trim();
        let (user, rest) = match input.rsplit_once('@') {
            Some((u, r)) => (Some(Username::new(u)?), r),
            None => (None, input),
        };
        let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
            let (addr, after) = inner
                .split_once(']')
                .ok_or(ValidationError::UnclosedBracket)?;
            let port = match after {
                "" => None,
                p => Some(
                    p.strip_prefix(':')
                        .ok_or_else(|| ValidationError::InvalidPort(p.to_string()))?
                        .parse()?,
                ),
            };
            (addr, port)
        } else if rest.matches(':').count() == 1 {
            let (h, p) = rest.split_once(':').unwrap_or((rest, ""));
            (h, Some(p.parse()?))
        } else {
            (rest, None)
        };
        Ok(Destination::Address {
            user,
            host: Hostname::new(host)?,
            port,
        })
    }

    pub fn display_name(&self) -> String {
        match self {
            Destination::Alias(a) => a.to_string(),
            Destination::Address { user, host, port } => {
                let mut s = user.as_ref().map(|u| format!("{u}@")).unwrap_or_default();
                s.push_str(host.as_str());
                if let Some(p) = port {
                    s.push_str(&format!(":{p}"));
                }
                s
            }
        }
    }
}

/// Bir sekmede ne çalışacağının tanımı. Yeniden bağlanma aynı tanımla yapılır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionSpec {
    /// `title`: sekmede gösterilecek ad (kayıtlı hostun adı); yoksa hedef gösterilir.
    /// Komut satırına girmez.
    Ssh {
        destination: Destination,
        title: Option<String>,
    },
    LocalShell,
}

/// Komut üretmek için gereken, ortamdan (uygulama katmanı) gelen mutlak yollar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programs {
    pub ssh: String,
    pub shell: String,
}

/// Çalıştırılacak bir komut. Yalnızca [`SessionSpec::command`] üretebilir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    argv: Vec<String>,
}

impl CommandLine {
    /// İlk eleman program yoludur; kabuk yorumlaması yapılmadan doğrudan çalıştırılmalıdır.
    pub fn argv(&self) -> &[String] {
        &self.argv
    }
}

impl SessionSpec {
    /// Başlıksız SSH oturumu (hızlı bağlanma).
    pub fn ssh(destination: Destination) -> Self {
        SessionSpec::Ssh {
            destination,
            title: None,
        }
    }

    pub fn title(&self) -> String {
        match self {
            SessionSpec::Ssh { title: Some(t), .. } => t.clone(),
            SessionSpec::Ssh { destination, .. } => destination.display_name(),
            SessionSpec::LocalShell => "Yerel".to_string(),
        }
    }

    /// Bu oturumun komut satırını üretir. Uygulamadaki **tek** argv üretim noktasıdır.
    ///
    /// Güvenlik: hedef her zaman `--` ayracından sonra gelir, kullanıcı adı ve
    /// port ayrı argümanlardır; hiçbir değer kabuktan geçmez.
    pub fn command(&self, programs: &Programs) -> CommandLine {
        let mut argv = Vec::new();
        match self {
            SessionSpec::Ssh { destination, .. } => {
                argv.push(programs.ssh.clone());
                let host = match destination {
                    Destination::Alias(alias) => alias.as_str(),
                    Destination::Address { user, host, port } => {
                        if let Some(user) = user {
                            argv.extend(["-l".to_string(), user.to_string()]);
                        }
                        if let Some(port) = port {
                            argv.extend(["-p".to_string(), port.to_string()]);
                        }
                        host.as_str()
                    }
                };
                argv.extend(["--".to_string(), host.to_string()]);
            }
            SessionSpec::LocalShell => argv.push(programs.shell.clone()),
        }
        CommandLine { argv }
    }
}

/// Yerel kabuğu seçer: `$SHELL` yalnızca mutlak bir yolsa ve `/etc/shells`
/// içinde listeleniyorsa kullanılır, aksi halde `/bin/sh`.
pub fn choose_shell(env_shell: Option<&str>, etc_shells: &str) -> String {
    const FALLBACK: &str = "/bin/sh";
    let Some(shell) = env_shell.filter(|s| Path::new(s).is_absolute()) else {
        return FALLBACK.to_string();
    };
    let allowed = etc_shells
        .lines()
        .map(str::trim)
        .any(|line| !line.starts_with('#') && line == shell);
    if allowed {
        shell.to_string()
    } else {
        FALLBACK.to_string()
    }
}

/// Bir sürecin bitiş biçimi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitStatus {
    Code(i32),
    Signal(i32),
}

impl ExitStatus {
    /// `waitpid` durum değerini çözer (VTE `child-exited` bunu verir).
    pub fn from_wait_status(raw: i32) -> Self {
        let signal = raw & 0x7f;
        if signal == 0 {
            ExitStatus::Code((raw >> 8) & 0xff)
        } else {
            ExitStatus::Signal(signal)
        }
    }

    pub fn success(self) -> bool {
        self == ExitStatus::Code(0)
    }
}

impl fmt::Display for ExitStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExitStatus::Code(c) => write!(f, "çıkış kodu {c}"),
            ExitStatus::Signal(s) => write!(f, "sinyal {s}"),
        }
    }
}

/// Bir oturumun yaşam döngüsü.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SessionState {
    #[default]
    Starting,
    Running,
    Exited(ExitStatus),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    Spawned,
    SpawnFailed(String),
    ChildExited(ExitStatus),
    Restart,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("geçersiz oturum geçişi: {from:?} + {event:?}")]
pub struct InvalidTransition {
    pub from: SessionState,
    pub event: SessionEvent,
}

impl SessionState {
    pub fn on(&self, event: SessionEvent) -> Result<SessionState, InvalidTransition> {
        use SessionEvent as E;
        use SessionState as S;
        match (self, event) {
            (S::Starting, E::Spawned) => Ok(S::Running),
            (S::Starting, E::SpawnFailed(msg)) => Ok(S::Failed(msg)),
            // Süreç, başlatma geri çağrısından önce bitebilir.
            (S::Starting | S::Running, E::ChildExited(status)) => Ok(S::Exited(status)),
            (S::Exited(_) | S::Failed(_), E::Restart) => Ok(S::Starting),
            (from, event) => Err(InvalidTransition {
                from: from.clone(),
                event,
            }),
        }
    }

    pub fn is_finished(&self) -> bool {
        matches!(self, SessionState::Exited(_) | SessionState::Failed(_))
    }

    /// Politika: oturum başarıyla bittiyse (`exit`) sekme kendiliğinden kapanır;
    /// hata durumunda mesaj okunabilsin diye açık kalır.
    pub fn closes_tab(&self) -> bool {
        matches!(self, SessionState::Exited(s) if s.success())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs() -> Programs {
        Programs {
            ssh: "/usr/bin/ssh".into(),
            shell: "/bin/bash".into(),
        }
    }

    fn argv(spec: &SessionSpec) -> Vec<String> {
        spec.command(&programs()).argv().to_vec()
    }

    #[test]
    fn alias_command_uses_separator() {
        let spec = SessionSpec::ssh(Destination::Alias(HostAlias::new("web").unwrap()));
        assert_eq!(argv(&spec), ["/usr/bin/ssh", "--", "web"]);
    }

    #[test]
    fn address_command_passes_user_and_port_as_separate_args() {
        let spec = SessionSpec::Ssh {
            destination: Destination::parse_address("root@10.0.0.1:2222").unwrap(),
            title: Some("-oProxyCommand=x".into()),
        };
        assert_eq!(
            argv(&spec),
            ["/usr/bin/ssh", "-l", "root", "-p", "2222", "--", "10.0.0.1"]
        );
    }

    #[test]
    fn local_shell_command() {
        assert_eq!(argv(&SessionSpec::LocalShell), ["/bin/bash"]);
    }

    #[test]
    fn parse_address_variants() {
        let d = Destination::parse_address("host").unwrap();
        assert_eq!(d.display_name(), "host");
        let d = Destination::parse_address("a@b@host").unwrap();
        assert_eq!(d.display_name(), "a@b@host");
        let d = Destination::parse_address("[fe80::1]:2222").unwrap();
        assert_eq!(d.display_name(), "fe80::1:2222");
        let d = Destination::parse_address("fe80::1").unwrap();
        assert!(matches!(d, Destination::Address { port: None, .. }));
    }

    #[test]
    fn parse_address_rejects_bad_input() {
        assert!(Destination::parse_address("-oProxyCommand=x").is_err());
        assert!(Destination::parse_address("host:0").is_err());
        assert!(Destination::parse_address("[fe80::1").is_err());
        assert!(Destination::parse_address("host;rm").is_err());
        assert!(Destination::parse_address("-u@host").is_err());
        assert!(Destination::parse_address("").is_err());
    }

    #[test]
    fn shell_must_be_listed() {
        let shells = "# /etc/shells\n/bin/sh\n/bin/bash\n/usr/bin/zsh\n";
        assert_eq!(choose_shell(Some("/usr/bin/zsh"), shells), "/usr/bin/zsh");
        assert_eq!(choose_shell(Some("/tmp/evil"), shells), "/bin/sh");
        assert_eq!(choose_shell(Some("bash"), shells), "/bin/sh");
        assert_eq!(choose_shell(None, shells), "/bin/sh");
    }

    #[test]
    fn wait_status_decoding() {
        assert_eq!(ExitStatus::from_wait_status(0), ExitStatus::Code(0));
        assert_eq!(
            ExitStatus::from_wait_status(255 << 8),
            ExitStatus::Code(255)
        );
        assert_eq!(ExitStatus::from_wait_status(9), ExitStatus::Signal(9));
    }

    #[test]
    fn state_machine() {
        let s = SessionState::Starting.on(SessionEvent::Spawned).unwrap();
        assert_eq!(s, SessionState::Running);
        let s = s
            .on(SessionEvent::ChildExited(ExitStatus::Code(255)))
            .unwrap();
        assert!(s.is_finished() && !s.closes_tab());
        let s = s.on(SessionEvent::Restart).unwrap();
        assert_eq!(s, SessionState::Starting);
        assert!(SessionState::Running.on(SessionEvent::Restart).is_err());
        assert!(SessionState::Running.on(SessionEvent::Spawned).is_err());
        let done = SessionState::Running
            .on(SessionEvent::ChildExited(ExitStatus::Code(0)))
            .unwrap();
        assert!(done.closes_tab());
    }
}
