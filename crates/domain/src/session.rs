//! Oturum tanımı, komut satırı üretimi ve oturum durum makinesi.

use std::fmt;
use std::path::Path;

use thiserror::Error;

use crate::library::HostKey;
use crate::os::OS_PROBE;
use crate::validate::{HostAlias, Hostname, IdentityFile, Port, Username, ValidationError};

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

/// `ssh -J` atlama sunucuları: virgülle ayrılmış `[user@]host[:port]` listesi.
/// Her parça hızlı bağlan adresi gibi doğrulanır ve yeniden yazılır; bu yüzden
/// seçenek (`-…`), boşluk ya da kabuk karakteri içeremez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpHosts(String);

impl JumpHosts {
    /// En fazla atlama sayısı.
    pub const MAX_HOPS: usize = 8;

    pub fn new(input: &str) -> Result<Self, ValidationError> {
        let mut hops = Vec::new();
        for part in input.split(',').map(str::trim) {
            let Destination::Address { user, host, port } = Destination::parse_address(part)?
            else {
                return Err(ValidationError::Empty);
            };
            let mut s = user.map(|u| format!("{u}@")).unwrap_or_default();
            match port {
                Some(p) if host.as_str().contains(':') => s.push_str(&format!("[{host}]:{p}")),
                Some(p) => s.push_str(&format!("{host}:{p}")),
                None => s.push_str(host.as_str()),
            }
            hops.push(s);
        }
        if hops.len() > Self::MAX_HOPS {
            return Err(ValidationError::TooLong {
                max: Self::MAX_HOPS,
            });
        }
        Ok(Self(hops.join(",")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Bir sekmede ne çalışacağının tanımı. Yeniden bağlanma aynı tanımla yapılır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionSpec {
    Ssh {
        destination: Destination,
        /// Sekmede gösterilecek ad (kayıtlı hostun adı); yoksa hedef gösterilir.
        /// Komut satırına girmez.
        title: Option<String>,
        /// Hangi kayıtlı/config hostu (işletim sistemi bilgisini yazmak için).
        host: Option<HostKey>,
        identity: Option<IdentityFile>,
        jump: Option<JumpHosts>,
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
            host: None,
            identity: None,
            jump: None,
        }
    }

    /// Oturumun bağlı olduğu host (hızlı bağlanma ve yerel kabukta yok).
    pub fn host(&self) -> Option<&HostKey> {
        match self {
            SessionSpec::Ssh { host, .. } => host.as_ref(),
            SessionSpec::LocalShell => None,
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
        match self {
            SessionSpec::Ssh { .. } => self.ssh_argv(programs, &[], None),
            SessionSpec::LocalShell => CommandLine {
                argv: vec![programs.shell.clone()],
            },
        }
    }

    /// İşletim sistemi algılama komutu (ADR 0006): aynı hedefe, etkileşimsiz
    /// (`BatchMode`: parola sorulmaz, bilinmeyen host anahtarı kabul edilmez),
    /// terminalsiz ve sabit [`OS_PROBE`] komutuyla. Yerel kabukta `None`.
    pub fn probe_command(&self, programs: &Programs) -> Option<CommandLine> {
        match self {
            SessionSpec::Ssh { .. } => Some(self.ssh_argv(
                programs,
                &["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"],
                Some(OS_PROBE),
            )),
            SessionSpec::LocalShell => None,
        }
    }

    fn ssh_argv(&self, programs: &Programs, extra: &[&str], remote: Option<&str>) -> CommandLine {
        let SessionSpec::Ssh {
            destination,
            identity,
            jump,
            ..
        } = self
        else {
            return CommandLine { argv: Vec::new() };
        };
        let mut argv = vec![programs.ssh.clone()];
        argv.extend(extra.iter().map(|s| s.to_string()));
        if let Some(identity) = identity {
            // Yalnızca seçilen anahtar denensin (agent'taki diğerleri değil).
            argv.extend([
                "-i".to_string(),
                identity.to_string(),
                "-o".to_string(),
                "IdentitiesOnly=yes".to_string(),
            ]);
        }
        if let Some(jump) = jump {
            argv.extend(["-J".to_string(), jump.as_str().to_string()]);
        }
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
        if let Some(remote) = remote {
            argv.push(remote.to_string());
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
            host: None,
            identity: None,
            jump: None,
        };
        assert_eq!(
            argv(&spec),
            ["/usr/bin/ssh", "-l", "root", "-p", "2222", "--", "10.0.0.1"]
        );
    }

    #[test]
    fn identity_and_jump_are_separate_args_before_separator() {
        let spec = SessionSpec::Ssh {
            destination: Destination::parse_address("root@srv").unwrap(),
            title: None,
            host: None,
            identity: Some(IdentityFile::new("~/.ssh/my key").unwrap()),
            jump: Some(JumpHosts::new("ops@bastion:2222, [fe80::1]:22").unwrap()),
        };
        assert_eq!(
            argv(&spec),
            [
                "/usr/bin/ssh",
                "-i",
                "~/.ssh/my key",
                "-o",
                "IdentitiesOnly=yes",
                "-J",
                "ops@bastion:2222,[fe80::1]:22",
                "-l",
                "root",
                "--",
                "srv"
            ]
        );
    }

    #[test]
    fn jump_hosts_validation() {
        assert_eq!(JumpHosts::new("bastion").unwrap().as_str(), "bastion");
        assert!(JumpHosts::new("-oProxyCommand=x").is_err());
        assert!(JumpHosts::new("a,,b").is_err());
        assert!(JumpHosts::new("a b").is_err());
        assert!(JumpHosts::new("a;b").is_err());
        assert!(JumpHosts::new("").is_err());
        assert!(JumpHosts::new(&["h"; 9].join(",")).is_err());
    }

    #[test]
    fn probe_is_non_interactive_and_constant() {
        let spec = SessionSpec::ssh(Destination::Alias(HostAlias::new("web").unwrap()));
        assert_eq!(
            spec.probe_command(&programs()).unwrap().argv(),
            [
                "/usr/bin/ssh",
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=10",
                "--",
                "web",
                OS_PROBE
            ]
        );
        assert!(SessionSpec::LocalShell.probe_command(&programs()).is_none());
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
