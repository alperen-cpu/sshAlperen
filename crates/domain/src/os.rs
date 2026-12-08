//! Sunucunun işletim sistemi: kart ve sekme simgesi için.
//!
//! Algılama (ADR 0006): bağlantı kurulduktan sonra aynı hosta etkileşimsiz
//! ikinci bir `ssh` ile [`OS_PROBE`] çalıştırılır; çıktı [`OsKind::detect`]
//! ile çözülür. Çıktı sunucudan gelir, yani güvenilmezdir: yalnızca bilinen
//! adlarla eşleştirilir, metnin kendisi hiçbir yerde gösterilmez ya da saklanmaz.

use std::fmt;

/// Uzakta çalıştırılan sabit komut. Kullanıcı girdisi içermez.
pub const OS_PROBE: &str = "cat /etc/os-release 2>/dev/null || uname -s";

/// Algılama çıktısından okunacak en fazla bayt; fazlası yok sayılır.
pub const PROBE_OUTPUT_LIMIT: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OsKind {
    Ubuntu,
    Debian,
    Centos,
    Rhel,
    Rocky,
    Alma,
    Fedora,
    Suse,
    Arch,
    Alpine,
    Raspbian,
    Linux,
    Freebsd,
    Macos,
    Windows,
}

impl OsKind {
    /// Düzenleme penceresindeki sıra.
    pub const ALL: [OsKind; 15] = [
        OsKind::Ubuntu,
        OsKind::Debian,
        OsKind::Centos,
        OsKind::Rhel,
        OsKind::Rocky,
        OsKind::Alma,
        OsKind::Fedora,
        OsKind::Suse,
        OsKind::Arch,
        OsKind::Alpine,
        OsKind::Raspbian,
        OsKind::Linux,
        OsKind::Freebsd,
        OsKind::Macos,
        OsKind::Windows,
    ];

    /// Dosyada saklanan kimlik.
    pub fn id(self) -> &'static str {
        match self {
            OsKind::Ubuntu => "ubuntu",
            OsKind::Debian => "debian",
            OsKind::Centos => "centos",
            OsKind::Rhel => "rhel",
            OsKind::Rocky => "rocky",
            OsKind::Alma => "alma",
            OsKind::Fedora => "fedora",
            OsKind::Suse => "suse",
            OsKind::Arch => "arch",
            OsKind::Alpine => "alpine",
            OsKind::Raspbian => "raspbian",
            OsKind::Linux => "linux",
            OsKind::Freebsd => "freebsd",
            OsKind::Macos => "macos",
            OsKind::Windows => "windows",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            OsKind::Ubuntu => "Ubuntu",
            OsKind::Debian => "Debian",
            OsKind::Centos => "CentOS",
            OsKind::Rhel => "Red Hat",
            OsKind::Rocky => "Rocky Linux",
            OsKind::Alma => "AlmaLinux",
            OsKind::Fedora => "Fedora",
            OsKind::Suse => "SUSE",
            OsKind::Arch => "Arch Linux",
            OsKind::Alpine => "Alpine",
            OsKind::Raspbian => "Raspberry Pi OS",
            OsKind::Linux => "Linux",
            OsKind::Freebsd => "FreeBSD",
            OsKind::Macos => "macOS",
            OsKind::Windows => "Windows",
        }
    }

    /// Simge ailesi: aynı simgeyi paylaşan dağıtımlar aynı adı döner.
    pub fn icon_slug(self) -> &'static str {
        match self {
            OsKind::Ubuntu => "ubuntu",
            OsKind::Debian => "debian",
            OsKind::Centos => "centos",
            OsKind::Rhel => "redhat",
            OsKind::Rocky => "rocky",
            OsKind::Alma => "alma",
            OsKind::Fedora => "fedora",
            OsKind::Suse => "suse",
            OsKind::Arch => "arch",
            OsKind::Alpine => "alpine",
            OsKind::Linux => "linux",
            OsKind::Raspbian => "raspberry-pi",
            OsKind::Freebsd => "freebsd",
            OsKind::Macos => "apple",
            OsKind::Windows => "windows",
        }
    }

    /// [`OS_PROBE`] çıktısını çözer: önce `/etc/os-release` (`ID`, sonra
    /// `ID_LIKE`), yoksa `uname -s`. Tanınmayan çıktı `None`.
    pub fn detect(output: &str) -> Option<Self> {
        let output = truncate(output, PROBE_OUTPUT_LIMIT);
        let field = |name: &str| {
            output.lines().find_map(|line| {
                let value = line.trim().strip_prefix(name)?.strip_prefix('=')?;
                Some(value.trim().trim_matches(['"', '\'']).to_lowercase())
            })
        };
        if let Some(kind) = field("ID").as_deref().and_then(from_os_release_id) {
            return Some(kind);
        }
        if let Some(like) = field("ID_LIKE")
            && let Some(kind) = like.split_whitespace().find_map(from_os_release_id)
        {
            return Some(kind);
        }
        if field("ID").is_some() {
            // os-release var ama dağıtım tanınmıyor: yine de Linux.
            return Some(OsKind::Linux);
        }
        match output.trim() {
            "Linux" => Some(OsKind::Linux),
            "Darwin" => Some(OsKind::Macos),
            "FreeBSD" => Some(OsKind::Freebsd),
            s if s.starts_with("MINGW") || s.starts_with("MSYS") || s.starts_with("CYGWIN") => {
                Some(OsKind::Windows)
            }
            _ => None,
        }
    }
}

impl fmt::Display for OsKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

fn from_os_release_id(id: &str) -> Option<OsKind> {
    Some(match id {
        "ubuntu" => OsKind::Ubuntu,
        "debian" => OsKind::Debian,
        "centos" => OsKind::Centos,
        "rhel" | "ol" => OsKind::Rhel,
        "rocky" => OsKind::Rocky,
        "almalinux" => OsKind::Alma,
        "fedora" => OsKind::Fedora,
        "opensuse" | "opensuse-leap" | "opensuse-tumbleweed" | "sles" | "suse" => OsKind::Suse,
        "arch" | "manjaro" | "endeavouros" => OsKind::Arch,
        "alpine" => OsKind::Alpine,
        "raspbian" => OsKind::Raspbian,
        _ => return None,
    })
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_from_os_release() {
        let ubuntu =
            "PRETTY_NAME=\"Ubuntu 24.04 LTS\"\nNAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n";
        assert_eq!(OsKind::detect(ubuntu), Some(OsKind::Ubuntu));
        let rocky = "NAME=\"Rocky Linux\"\nID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n";
        assert_eq!(OsKind::detect(rocky), Some(OsKind::Rocky));
        // Mint: ID tanınmıyor, ID_LIKE'taki ilk tanınan ad.
        let mint = "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n";
        assert_eq!(OsKind::detect(mint), Some(OsKind::Ubuntu));
        assert_eq!(OsKind::detect("ID=nixos\n"), Some(OsKind::Linux));
        // VERSION_ID, ID ile karışmaz.
        assert_eq!(
            OsKind::detect("VERSION_ID=\"12\"\nID=debian\n"),
            Some(OsKind::Debian)
        );
    }

    #[test]
    fn detects_from_uname() {
        assert_eq!(OsKind::detect("Darwin\n"), Some(OsKind::Macos));
        assert_eq!(OsKind::detect("FreeBSD\n"), Some(OsKind::Freebsd));
        assert_eq!(OsKind::detect("Linux"), Some(OsKind::Linux));
    }

    #[test]
    fn unknown_or_hostile_output() {
        assert_eq!(OsKind::detect(""), None);
        assert_eq!(OsKind::detect("\x1b]0;hacked\x07"), None);
        let huge = "x".repeat(PROBE_OUTPUT_LIMIT * 4) + "\nID=ubuntu";
        assert_eq!(OsKind::detect(&huge), None);
        let multibyte = "ş".repeat(PROBE_OUTPUT_LIMIT);
        assert_eq!(OsKind::detect(&multibyte), None);
    }

    #[test]
    fn ids_round_trip() {
        for kind in OsKind::ALL {
            assert_eq!(OsKind::from_id(kind.id()), Some(kind));
        }
        assert_eq!(OsKind::from_id("haiku"), None);
    }
}
