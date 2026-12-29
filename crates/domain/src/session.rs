//! Oturum tanımı, komut satırı üretimi ve oturum durum makinesi.

use std::fmt;
use std::path::Path;

use thiserror::Error;

use crate::ai::RemoteCommand;
use crate::ai_root::{Marker, su_command};
use crate::forward::PortForward;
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

/// Uygulamanın çalışma dizinindeki (bellekte, `0700`) bir yol: ssh bağlantı
/// paylaşım soketi (`ControlPath`, ADR 0006) ya da `ssh-keygen`in geçici
/// anahtar dosyası (ADR 0007).
///
/// Uygulama rastgele adla üretir. `ssh` yoldaki `%` ve `~` dizilerini açtığı
/// için yalnızca güvenli karakterlere izin verilir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimePath(String);

impl RuntimePath {
    /// Unix soket yolu sınırı (108) ve ssh'nin geçici ek adı (~17) için pay.
    pub const MAX_LEN: usize = 90;

    pub fn new(path: &str) -> Result<Self, ValidationError> {
        if path.is_empty() {
            return Err(ValidationError::Empty);
        }
        if path.len() > Self::MAX_LEN {
            return Err(ValidationError::TooLong { max: Self::MAX_LEN });
        }
        if !path.starts_with('/') {
            return Err(ValidationError::NotAbsolutePath);
        }
        if let Some(c) = path
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')))
        {
            return Err(ValidationError::InvalidChar(c));
        }
        if path.split('/').any(|part| part == "..") {
            return Err(ValidationError::InvalidChar('.'));
        }
        Ok(Self(path.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Oturumun bağlantı paylaşım soketi (ADR 0006, ADR 0023).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// Yalnızca bu oturum sürerken (algılama için): `ControlMaster=yes`,
    /// `ControlPersist=no`.
    Session(RuntimePath),
    /// Aynı hedefe açılan sekmeler ve SFTP tek bağlantıyı paylaşır:
    /// `ControlMaster=auto`; ana bağlantı arka planda, son oturum kapandıktan
    /// [`Control::PERSIST_SECS`] saniye sonra (ya da uygulama kapanınca) biter.
    Shared(RuntimePath),
}

impl Control {
    pub const PERSIST_SECS: u32 = 60;

    pub fn path(&self) -> &RuntimePath {
        match self {
            Control::Session(p) | Control::Shared(p) => p,
        }
    }

    fn args(&self) -> Vec<String> {
        let (master, persist) = match self {
            Control::Session(_) => ("yes", "no".to_string()),
            Control::Shared(_) => ("auto", Self::PERSIST_SECS.to_string()),
        };
        vec![
            "-o".into(),
            format!("ControlMaster={master}"),
            "-o".into(),
            format!("ControlPath={}", self.path().as_str()),
            "-o".into(),
            format!("ControlPersist={persist}"),
        ]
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
        /// Kayıtlı port yönlendirmeleri (ADR 0022); yalnızca terminal oturumunda.
        forwards: Vec<PortForward>,
    },
    LocalShell,
}

/// Komut üretmek için gereken, ortamdan (uygulama katmanı) gelen mutlak yollar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programs {
    pub ssh: String,
    pub ssh_keygen: String,
    pub shell: String,
}

/// Çalıştırılacak bir komut. Yalnızca bu crate üretebilir: oturumlar
/// [`SessionSpec::command`], anahtar işleri [`crate::keygen`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    argv: Vec<String>,
}

impl CommandLine {
    pub(crate) fn new(argv: Vec<String>) -> Self {
        Self { argv }
    }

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
            forwards: Vec::new(),
        }
    }

    /// Oturumun bağlı olduğu host (hızlı bağlanma ve yerel kabukta yok).
    pub fn host(&self) -> Option<&HostKey> {
        match self {
            SessionSpec::Ssh { host, .. } => host.as_ref(),
            SessionSpec::LocalShell => None,
        }
    }

    /// Oturumun anahtar dosyası (`-i`).
    pub fn identity(&self) -> Option<&IdentityFile> {
        match self {
            SessionSpec::Ssh { identity, .. } => identity.as_ref(),
            SessionSpec::LocalShell => None,
        }
    }

    /// Aynı oturum, başka bir anahtar dosyasıyla (kasadan çıkarılan geçici
    /// anahtar). Yerel kabukta değişmez.
    pub fn with_identity(mut self, file: IdentityFile) -> Self {
        if let SessionSpec::Ssh { identity, .. } = &mut self {
            *identity = Some(file);
        }
        self
    }

    pub fn title(&self) -> String {
        match self {
            SessionSpec::Ssh { title: Some(t), .. } => t.clone(),
            SessionSpec::Ssh { destination, .. } => destination.display_name(),
            SessionSpec::LocalShell => "Yerel".to_string(),
        }
    }

    /// Başlığın yanında gösterilecek adres (başlık zaten adresse yok).
    pub fn subtitle(&self) -> Option<String> {
        match self {
            SessionSpec::Ssh {
                title: Some(t),
                destination,
                ..
            } => Some(destination.display_name()).filter(|d| d != t),
            _ => None,
        }
    }

    /// Bu oturumun komut satırını üretir. Uygulamadaki **tek** argv üretim noktasıdır.
    ///
    /// Güvenlik: hedef her zaman `--` ayracından sonra gelir, kullanıcı adı ve
    /// port ayrı argümanlardır; hiçbir değer kabuktan geçmez.
    ///
    /// `control` verilirse bağlantı paylaşıma açılır: yalnızca bu oturum
    /// sürerken algılama için ya da sekmeler arasında (bkz. [`Control`]).
    pub fn command(&self, programs: &Programs, control: Option<&Control>) -> CommandLine {
        match self {
            SessionSpec::Ssh { forwards, .. } => {
                let mut extra: Vec<String> = control.map(Control::args).unwrap_or_default();
                // Yönlendirmeler yalnızca terminal oturumunda (algılama, SFTP,
                // `ssh -G` aynı portu ikinci kez açmaya çalışmasın).
                for forward in forwards {
                    extra.extend(forward.args());
                }
                self.ssh_argv(programs, &extra, None)
            }
            SessionSpec::LocalShell => CommandLine {
                argv: vec![programs.shell.clone()],
            },
        }
    }

    /// Komutun kullanıcıya gösterilecek hali (host panelindeki önizleme).
    /// [`SessionSpec::command`] ile aynı argv'dir; program yolu yerine
    /// yalnızca `ssh` yazılır. Değerler doğrulanmış tiplerden geldiği için
    /// boşluk içermez; çalıştırılmaz, yalnızca gösterilir.
    pub fn preview(&self) -> String {
        let programs = Programs {
            ssh: "ssh".to_string(),
            ssh_keygen: String::new(),
            shell: "$SHELL".to_string(),
        };
        self.command(&programs, None).argv().join(" ")
    }

    /// İşletim sistemi algılama komutu (ADR 0006): aynı hedefe, etkileşimsiz
    /// (`BatchMode`: parola sorulmaz, bilinmeyen host anahtarı kabul edilmez),
    /// terminalsiz ve sabit [`OS_PROBE`] komutuyla. `control` verilirse
    /// oturumun açık bağlantısı kullanılır (yeni kimlik doğrulama yok); soket
    /// yoksa ssh normal bağlantıya döner. Yerel kabukta `None`.
    pub fn probe_command(
        &self,
        programs: &Programs,
        control: Option<&RuntimePath>,
    ) -> Option<CommandLine> {
        match self {
            SessionSpec::Ssh { .. } => {
                let mut extra: Vec<String> = Vec::new();
                if let Some(c) = control {
                    extra.extend([
                        "-o".into(),
                        "ControlMaster=no".into(),
                        "-o".into(),
                        format!("ControlPath={}", c.as_str()),
                    ]);
                }
                extra.extend(
                    ["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"].map(str::to_string),
                );
                Some(self.ssh_argv(programs, &extra, Some(OS_PROBE)))
            }
            SessionSpec::LocalShell => None,
        }
    }

    /// SFTP alt sistemi (ADR 0011): `ssh … -s -- host sftp`. Yönlendirmeler
    /// kapalıdır (OpenSSH `sftp` komutunun yaptığı gibi); kimlik doğrulama ve
    /// host anahtarı denetimi terminal oturumundakiyle aynıdır. Paylaşım
    /// soketi verilirse terminal sekmeleriyle aynı bağlantı kullanılır
    /// (ADR 0023). Yerel kabukta `None`.
    pub fn sftp_command(
        &self,
        programs: &Programs,
        shared: Option<&RuntimePath>,
    ) -> Option<CommandLine> {
        match self {
            SessionSpec::Ssh { .. } => {
                let mut extra: Vec<String> = shared
                    .map(|p| Control::Shared(p.clone()).args())
                    .unwrap_or_default();
                for opt in [
                    "ForwardX11=no",
                    "ForwardAgent=no",
                    "PermitLocalCommand=no",
                    "ClearAllForwardings=yes",
                    "ConnectTimeout=15",
                    "ServerAliveInterval=30",
                ] {
                    extra.extend(["-o".to_string(), opt.to_string()]);
                }
                extra.push("-s".to_string());
                Some(self.ssh_argv(programs, &extra, Some("sftp")))
            }
            SessionSpec::LocalShell => None,
        }
    }

    /// Yapay zekânın istediği, kullanıcının onayladığı komut (ADR 0029):
    /// terminalsiz, yönlendirmesiz. Paylaşım soketi verilirse yalnızca açık
    /// ana bağlantı kullanılır, yenisi kurulmaz (arka plana geçen ana
    /// bağlantı çıktı borusunu açık tutardı). Komut `--` ve hosttan sonra tek
    /// argümandır; yerelde kabuktan geçmez. `root` verilirse komut `su` ile
    /// root'ta çalışır (`domain::ai_root`). Yerel kabukta `None`.
    pub fn remote_command(
        &self,
        programs: &Programs,
        shared: Option<&RuntimePath>,
        command: &RemoteCommand,
        root: Option<&Marker>,
    ) -> Option<CommandLine> {
        match self {
            SessionSpec::Ssh { .. } => {
                let mut extra = vec!["-T".to_string()];
                let path = shared.map_or("none", RuntimePath::as_str);
                for opt in [
                    "ControlMaster=no",
                    &format!("ControlPath={path}"),
                    "ForwardX11=no",
                    "ForwardAgent=no",
                    "PermitLocalCommand=no",
                    "ClearAllForwardings=yes",
                    // Config'teki `RemoteCommand` ile komut birlikte verilemez.
                    "RemoteCommand=none",
                    "ConnectTimeout=15",
                    "ServerAliveInterval=30",
                ] {
                    extra.extend(["-o".to_string(), opt.to_string()]);
                }
                let text = root.map(|marker| su_command(command, marker));
                let text = text.as_deref().unwrap_or(command.as_str());
                Some(self.ssh_argv(programs, &extra, Some(text)))
            }
            SessionSpec::LocalShell => None,
        }
    }

    /// Bağlantı paylaşımında aynı ana bağlantıyı kullanacak oturumların
    /// anahtarı (ADR 0023): hedef (takma ad ya da kullanıcı/host/port) ve
    /// atlama hostları. Anahtar dosyası dahil değildir (kasadaki anahtar her
    /// sekmede başka geçici dosyadır); aynı hedefe ilk girişte kullanılan
    /// kimlik geçerlidir. Yerel kabukta `None`.
    pub fn share_key(&self) -> Option<String> {
        let SessionSpec::Ssh {
            destination, jump, ..
        } = self
        else {
            return None;
        };
        let target = match destination {
            Destination::Alias(alias) => format!("a:{}", alias.as_str()),
            Destination::Address { user, host, port } => format!(
                "h:{}@{}:{}",
                user.as_ref().map(ToString::to_string).unwrap_or_default(),
                host.as_str(),
                port.map(|p| p.to_string()).unwrap_or_default()
            ),
        };
        let jump = jump.as_ref().map(JumpHosts::as_str).unwrap_or_default();
        Some(format!("{target}|{jump}"))
    }

    /// Paylaşılan ana bağlantıyı kapatır: `ssh -O exit` (uygulama kapanırken).
    pub fn control_exit_command(
        &self,
        programs: &Programs,
        path: &RuntimePath,
    ) -> Option<CommandLine> {
        match self {
            SessionSpec::Ssh { .. } => {
                let extra = [
                    "-o".to_string(),
                    format!("ControlPath={}", path.as_str()),
                    "-O".to_string(),
                    "exit".to_string(),
                ];
                Some(self.ssh_argv(programs, &extra, None))
            }
            SessionSpec::LocalShell => None,
        }
    }

    /// `ssh -G`: bağlanmadan, `~/.ssh/config` uygulanmış son ayarları
    /// yazdırır. Parola sorusundaki kullanıcı ve host adını bilmek için
    /// (ADR 0008); çıktı [`ResolvedTarget::parse`] ile okunur.
    pub fn resolve_command(&self, programs: &Programs) -> Option<CommandLine> {
        match self {
            SessionSpec::Ssh { .. } => Some(self.ssh_argv(programs, &["-G".to_string()], None)),
            SessionSpec::LocalShell => None,
        }
    }

    fn ssh_argv(&self, programs: &Programs, extra: &[String], remote: Option<&str>) -> CommandLine {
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
        argv.extend(extra.iter().cloned());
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

/// Yalnızca testler (`testing` özelliği): sabit bir komut.
#[cfg(feature = "testing")]
pub fn test_command(argv: &[&str]) -> CommandLine {
    CommandLine::new(argv.iter().map(|s| s.to_string()).collect())
}

/// `ssh -G` çıktısından parola sorusunun hedefi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTarget {
    pub user: String,
    /// `ssh`nin soruda kullandığı ad: `HostKeyAlias` varsa o, yoksa `HostName`.
    pub host: String,
    /// `ssh`nin deneyeceği anahtar dosyaları (`identityfile`; config'teki ve
    /// varsayılanlar), yazıldığı gibi (`~` açılmamış olabilir). En çok 16.
    pub identities: Vec<String>,
}

impl ResolvedTarget {
    pub fn parse(output: &str) -> Option<Self> {
        let field = |name: &str| {
            output.lines().find_map(|line| {
                let (k, v) = line.split_once(' ')?;
                (k == name).then(|| v.trim().to_string())
            })
        };
        let user = field("user").filter(|u| !u.is_empty())?;
        let host = field("hostkeyalias")
            .filter(|h| !h.is_empty() && h != "none")
            .or_else(|| field("hostname"))
            .filter(|h| !h.is_empty())?;
        let identities = output
            .lines()
            .filter_map(|line| line.strip_prefix("identityfile "))
            .map(str::trim)
            .filter(|p| !p.is_empty() && !p.chars().any(char::is_control) && p.len() <= 1024)
            .take(16)
            .map(str::to_string)
            .collect();
        Some(Self {
            user,
            host,
            identities,
        })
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
            ExitStatus::Code(c) => write!(f, "çıkış {c}"),
            ExitStatus::Signal(s) => write!(f, "sinyal {s}"),
        }
    }
}

/// `ssh` çıktısında "host anahtarı değişti" uyarısı varsa ssh'nin kısa
/// cümlesi (ör. `Host key for 10.0.1.11 has changed`). Uygulama bu durumda
/// bağlanmayı denetimi gevşeterek tekrarlamaz; yalnızca açıklar.
pub fn host_key_changed(output: &str) -> Option<String> {
    let warned = output.contains("REMOTE HOST IDENTIFICATION HAS CHANGED");
    let line = output
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("Host key for ") && l.contains(" has changed"));
    match line {
        Some(line) => {
            let end = line.find(" has changed").map_or(line.len(), |i| i + 12);
            Some(line[..end].to_string())
        }
        None => warned.then(|| "Host key has changed".to_string()),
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

    #[test]
    fn detects_changed_host_key() {
        // OpenSSH 10 çıktısı (kısaltılmış).
        let out = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
IT IS POSSIBLE THAT SOMEONE IS DOING SOMETHING NASTY!\n\
Host key for 10.0.1.11 has changed and you have requested strict checking.\n\
Host key verification failed.\n";
        assert_eq!(
            host_key_changed(out).as_deref(),
            Some("Host key for 10.0.1.11 has changed")
        );
        assert_eq!(
            host_key_changed("@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @").as_deref(),
            Some("Host key has changed")
        );
        assert!(host_key_changed("Connection to 10.0.1.11 closed by remote host.").is_none());
    }

    use super::*;

    fn programs() -> Programs {
        Programs {
            ssh: "/usr/bin/ssh".into(),
            ssh_keygen: "/usr/bin/ssh-keygen".into(),
            shell: "/bin/bash".into(),
        }
    }

    fn argv(spec: &SessionSpec) -> Vec<String> {
        spec.command(&programs(), None).argv().to_vec()
    }

    #[test]
    fn subtitle_shows_address_only_when_titled_differently() {
        let dest = Destination::parse_address("deploy@10.0.1.11").unwrap();
        let titled = SessionSpec::Ssh {
            destination: dest.clone(),
            title: Some("web-01".into()),
            host: None,
            identity: None,
            jump: None,
            forwards: Vec::new(),
        };
        assert_eq!(titled.subtitle().as_deref(), Some("deploy@10.0.1.11"));
        assert_eq!(SessionSpec::ssh(dest).subtitle(), None);
        let alias = SessionSpec::Ssh {
            destination: Destination::Alias(HostAlias::new("db").unwrap()),
            title: Some("db".into()),
            host: None,
            identity: None,
            jump: None,
            forwards: Vec::new(),
        };
        assert_eq!(alias.subtitle(), None);
        assert_eq!(SessionSpec::LocalShell.subtitle(), None);
    }

    #[test]
    fn forwards_only_in_terminal_command_before_separator() {
        let spec = SessionSpec::Ssh {
            destination: Destination::Alias(HostAlias::new("web").unwrap()),
            title: None,
            host: None,
            identity: None,
            jump: None,
            forwards: vec![
                PortForward::parse("L 8080:localhost:80").unwrap(),
                PortForward::parse("D 1080").unwrap(),
            ],
        };
        assert_eq!(
            argv(&spec),
            [
                "/usr/bin/ssh",
                "-L",
                "8080:localhost:80",
                "-D",
                "1080",
                "--",
                "web"
            ]
        );
        let sftp = spec.sftp_command(&programs(), None).unwrap();
        assert!(!sftp.argv().iter().any(|a| a == "-L" || a == "-D"));
        let probe = spec.probe_command(&programs(), None).unwrap();
        assert!(!probe.argv().iter().any(|a| a == "-L" || a == "-D"));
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
            forwards: Vec::new(),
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
            forwards: Vec::new(),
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
            spec.probe_command(&programs(), None).unwrap().argv(),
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
        assert!(
            SessionSpec::LocalShell
                .probe_command(&programs(), None)
                .is_none()
        );
    }

    #[test]
    fn sftp_uses_subsystem_without_forwarding() {
        let spec = SessionSpec::ssh(Destination::parse_address("ali@web:2222").unwrap());
        let cmd = spec.sftp_command(&programs(), None).unwrap();
        let argv = cmd.argv();
        assert_eq!(argv[0], "/usr/bin/ssh");
        assert!(argv.contains(&"ClearAllForwardings=yes".to_string()));
        assert!(argv.contains(&"ForwardAgent=no".to_string()));
        assert_eq!(
            &argv[argv.len() - 8..],
            ["-s", "-l", "ali", "-p", "2222", "--", "web", "sftp"]
        );
        assert!(
            SessionSpec::LocalShell
                .sftp_command(&programs(), None)
                .is_none()
        );
    }

    #[test]
    fn shared_connection_for_probe() {
        let spec = SessionSpec::ssh(Destination::Alias(HostAlias::new("web").unwrap()));
        let sock = RuntimePath::new("/run/user/1000/sshalperen/ab-12").unwrap();
        assert_eq!(
            spec.command(&programs(), Some(&Control::Session(sock.clone())))
                .argv(),
            [
                "/usr/bin/ssh",
                "-o",
                "ControlMaster=yes",
                "-o",
                "ControlPath=/run/user/1000/sshalperen/ab-12",
                "-o",
                "ControlPersist=no",
                "--",
                "web"
            ]
        );
        let probe = spec.probe_command(&programs(), Some(&sock)).unwrap();
        assert_eq!(
            &probe.argv()[..5],
            [
                "/usr/bin/ssh",
                "-o",
                "ControlMaster=no",
                "-o",
                "ControlPath=/run/user/1000/sshalperen/ab-12"
            ]
        );
        assert_eq!(probe.argv().last().unwrap(), OS_PROBE);
    }

    #[test]
    fn shared_connection_between_tabs() {
        let spec = SessionSpec::ssh(Destination::Alias(HostAlias::new("web").unwrap()));
        let sock = RuntimePath::new("/run/user/1000/sshalperen/m-1").unwrap();
        let argv = spec
            .command(&programs(), Some(&Control::Shared(sock.clone())))
            .argv()
            .to_vec();
        assert_eq!(
            &argv[1..7],
            [
                "-o",
                "ControlMaster=auto",
                "-o",
                "ControlPath=/run/user/1000/sshalperen/m-1",
                "-o",
                "ControlPersist=60"
            ]
        );
        let sftp = spec.sftp_command(&programs(), Some(&sock)).unwrap();
        assert!(sftp.argv().contains(&"ControlMaster=auto".to_string()));
        let exit = spec.control_exit_command(&programs(), &sock).unwrap();
        assert_eq!(
            exit.argv(),
            [
                "/usr/bin/ssh",
                "-o",
                "ControlPath=/run/user/1000/sshalperen/m-1",
                "-O",
                "exit",
                "--",
                "web"
            ]
        );
        assert_eq!(spec.share_key().as_deref(), Some("a:web|"));
        assert!(SessionSpec::LocalShell.share_key().is_none());
    }

    #[test]
    fn control_socket_validation() {
        assert!(RuntimePath::new("/run/user/1/s/x.sock").is_ok());
        assert!(RuntimePath::new("rel/x").is_err());
        assert!(RuntimePath::new("/tmp/%h").is_err());
        assert!(RuntimePath::new("/tmp/a b").is_err());
        assert!(RuntimePath::new("/tmp/../etc/x").is_err());
        assert!(RuntimePath::new(&format!("/{}", "a".repeat(100))).is_err());
    }

    #[test]
    fn resolved_target_from_ssh_g() {
        let out = "user deploy\nhostname 10.0.0.5\nport 22\nhostkeyalias none\n\
                   identityfile ~/.ssh/id_rsa\nidentityfile ~/.ssh/id_ed25519\n";
        assert_eq!(
            ResolvedTarget::parse(out),
            Some(ResolvedTarget {
                user: "deploy".into(),
                host: "10.0.0.5".into(),
                identities: vec!["~/.ssh/id_rsa".into(), "~/.ssh/id_ed25519".into()],
            })
        );
        let aliased = "hostname 10.0.0.5\nuser root\nhostkeyalias web\n";
        assert_eq!(ResolvedTarget::parse(aliased).unwrap().host, "web");
        assert!(ResolvedTarget::parse("port 22").is_none());
        let spec = SessionSpec::ssh(Destination::Alias(HostAlias::new("web").unwrap()));
        assert_eq!(
            spec.resolve_command(&programs()).unwrap().argv(),
            ["/usr/bin/ssh", "-G", "--", "web"]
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

    #[test]
    fn remote_command_is_one_argument_after_the_host() {
        let programs = Programs {
            ssh: "/usr/bin/ssh".into(),
            ssh_keygen: String::new(),
            shell: "/bin/sh".into(),
        };
        let spec = SessionSpec::ssh(Destination::parse_address("root@web:2222").unwrap());
        let command = RemoteCommand::new("df -h; echo $HOME `id`").unwrap();
        let line = spec
            .remote_command(&programs, None, &command, None)
            .unwrap();
        let argv = line.argv();
        assert_eq!(
            argv[argv.len() - 3..],
            ["--", "web", "df -h; echo $HOME `id`"]
        );
        assert_eq!(argv[1], "-T");
        for opt in [
            "ControlMaster=no",
            "ControlPath=none",
            "ForwardAgent=no",
            "ClearAllForwardings=yes",
        ] {
            assert!(argv.iter().any(|a| a == opt), "{opt}");
        }
        assert!(!argv.iter().any(|a| a.contains("StrictHostKeyChecking")));
        assert!(
            SessionSpec::LocalShell
                .remote_command(&programs, None, &command, None)
                .is_none()
        );
        let marker = Marker::new([0; 16]);
        let line = spec
            .remote_command(&programs, None, &command, Some(&marker))
            .unwrap();
        let argv = line.argv();
        assert_eq!(argv[argv.len() - 3..argv.len() - 1], ["--", "web"]);
        assert_eq!(argv[argv.len() - 1], su_command(&command, &marker));
    }
}
