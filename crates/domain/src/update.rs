//! Sürüm denetimi ve güncelleme (ADR 0012): kurallar ve komutlar.
//!
//! Uygulama GitHub'daki son sürümü sorar ([`LATEST_RELEASE_API`]); cevap
//! güvenilmezdir ve [`Release::parse`] ile sınırlı biçimde okunur. İndirilen
//! dosya ancak uygulamaya gömülü sürüm anahtarıyla imzalıysa kurulur:
//! doğrulamayı OpenSSH yapar (`ssh-keygen -Y verify`, [`verify_command`]);
//! kendi kriptomuz yok.
//!
//! Kurulum türü ([`InstallKind`]) çalışan programın yolundan anlaşılır:
//! `.deb` paketi (`/usr/bin`) `pkexec apt-get` ile, kullanıcı kurulumu
//! (`~/.local/bin`, `make install`) dosyanın yerine yazılmasıyla güncellenir.

use std::cmp::Ordering;
use std::fmt;

use crate::session::{CommandLine, Programs, RuntimePath};

/// Depo; sürümler buradan yayımlanır.
pub const REPO: &str = "alperen-cpu/sshAlperen";
pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/alperen-cpu/sshAlperen/releases/latest";
/// İndirme adresleri yalnızca bu önekle başlayabilir.
pub const DOWNLOAD_PREFIX: &str = "https://github.com/alperen-cpu/sshAlperen/releases/download/";
pub const RELEASES_PAGE: &str = "https://github.com/alperen-cpu/sshAlperen/releases";
/// İmza ad alanı ve imzalayanın kimliği (`ssh-keygen -Y`).
pub const SIGNATURE_NAMESPACE: &str = "sshalperen-release";
/// Cevap ve indirme sınırları (bayt).
pub const MAX_API_RESPONSE: usize = 1024 * 1024;
pub const MAX_DOWNLOAD: u64 = 256 * 1024 * 1024;
pub const MAX_SIGNATURE: u64 = 16 * 1024;
/// Kurulum için yetki isteyen program ve paket yöneticisi (sabit sistem yolları).
pub const PKEXEC: &str = "/usr/bin/pkexec";
pub const APT_GET: &str = "/usr/bin/apt-get";

/// `MAJOR.MINOR.PATCH` (başta `v` olabilir; ön sürüm eki kabul edilmez).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix('v').unwrap_or(s);
        let mut parts = s.split('.');
        let mut next = || -> Option<u32> {
            let p = parts.next()?;
            if p.is_empty() || p.len() > 9 || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            p.parse().ok()
        };
        let v = Self {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        parts.next().is_none().then_some(v)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Sürümle yayımlanan bir dosya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// GitHub'daki bir sürüm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// Sürüm notları (gösterilmeden önce kısaltılmış, denetim karakterleri yok).
    pub notes: String,
    pub assets: Vec<Asset>,
}

/// Sürüm notlarından gösterilecek en çok karakter.
const MAX_NOTES: usize = 2000;

impl Release {
    /// GitHub API'nin `releases/latest` cevabı. Taslak ve ön sürüm, geçersiz
    /// sürüm adı ya da beklenmeyen indirme adresi kabul edilmez (o dosya
    /// atlanır).
    pub fn parse(json: &[u8]) -> Option<Self> {
        Self::parse_with_prefix(json, DOWNLOAD_PREFIX)
    }

    /// `prefix`: indirme adreslerinin başı (testte yerel sunucu).
    pub fn parse_with_prefix(json: &[u8], prefix: &str) -> Option<Self> {
        if json.len() > MAX_API_RESPONSE {
            return None;
        }
        let value: serde_json::Value = serde_json::from_slice(json).ok()?;
        if value.get("draft")?.as_bool()? || value.get("prerelease")?.as_bool()? {
            return None;
        }
        let version = Version::parse(value.get("tag_name")?.as_str()?)?;
        let notes: String = value
            .get("body")
            .and_then(|b| b.as_str())
            .unwrap_or_default()
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .take(MAX_NOTES)
            .collect();
        let assets = value
            .get("assets")?
            .as_array()?
            .iter()
            .filter_map(|a| {
                let name = a.get("name")?.as_str()?;
                let url = a.get("browser_download_url")?.as_str()?;
                let size = a.get("size")?.as_u64()?;
                let expected = format!("{prefix}v{version}/{name}");
                let safe_name = !name.is_empty()
                    && name.len() <= 100
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                    && !name.starts_with('.');
                (safe_name && url == expected && size <= MAX_DOWNLOAD).then(|| Asset {
                    name: name.to_string(),
                    url: url.to_string(),
                    size,
                })
            })
            .collect();
        Some(Self {
            version,
            notes: notes.trim().to_string(),
            assets,
        })
    }

    pub fn is_newer_than(&self, current: Version) -> bool {
        self.version.cmp(&current) == Ordering::Greater
    }

    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }

    /// Kurulum türü için gereken dosya ve imzası.
    pub fn files_for(&self, kind: InstallKind, arch: &str) -> Option<(&Asset, &Asset)> {
        let name = kind.asset_name(self.version, arch)?;
        Some((self.asset(&name)?, self.asset(&format!("{name}.sig"))?))
    }

    pub fn page_url(&self) -> String {
        format!("https://github.com/{REPO}/releases/tag/v{}", self.version)
    }
}

/// Uygulama nasıl kurulmuş?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// `.deb` paketi: `/usr/bin/sshalperen`.
    Deb,
    /// `make install`: `~/.local/bin/sshalperen`.
    User,
    /// Kaynaktan çalıştırılıyor ya da başka yerde: kendiliğinden güncellenmez.
    Unsupported,
}

impl InstallKind {
    /// Çalışan programın yolu ve ev dizininden.
    pub fn detect(exe: &str, home: &str) -> Self {
        if exe == "/usr/bin/sshalperen" {
            InstallKind::Deb
        } else if !home.is_empty()
            && exe == format!("{}/.local/bin/sshalperen", home.trim_end_matches('/'))
        {
            InstallKind::User
        } else {
            InstallKind::Unsupported
        }
    }

    /// Bu kurulum için indirilecek dosyanın adı (`arch`: dpkg mimarisi).
    pub fn asset_name(self, version: Version, arch: &str) -> Option<String> {
        if arch.is_empty() || !arch.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        match self {
            InstallKind::Deb => Some(format!("sshalperen_{version}_{arch}.deb")),
            InstallKind::User => Some(format!("sshalperen-{version}-{arch}")),
            InstallKind::Unsupported => None,
        }
    }
}

/// `ssh-keygen -Y verify`: dosya stdin'den okunur; `allowed_signers` gömülü
/// sürüm anahtarını içerir.
pub fn verify_command(
    programs: &Programs,
    allowed_signers: &RuntimePath,
    signature: &RuntimePath,
) -> CommandLine {
    CommandLine::new(vec![
        programs.ssh_keygen.clone(),
        "-Y".into(),
        "verify".into(),
        "-f".into(),
        allowed_signers.as_str().into(),
        "-I".into(),
        SIGNATURE_NAMESPACE.into(),
        "-n".into(),
        SIGNATURE_NAMESPACE.into(),
        "-s".into(),
        signature.as_str().into(),
    ])
}

/// `allowed_signers` satırı: imzalayan kimlik, ad alanı kısıtı, genel anahtar.
pub fn allowed_signers_line(public_key: &str) -> Option<String> {
    let key = public_key.trim();
    let mut parts = key.split_whitespace();
    let (kind, data) = (parts.next()?, parts.next()?);
    let valid = kind == "ssh-ed25519"
        && !data.is_empty()
        && data
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    valid.then(|| {
        format!("{SIGNATURE_NAMESPACE} namespaces=\"{SIGNATURE_NAMESPACE}\" {kind} {data}\n")
    })
}

/// `.deb` kurulumu: yetkiyi sistemin penceresi (polkit) sorar.
pub fn deb_install_command(package: &RuntimePath) -> CommandLine {
    CommandLine::new(vec![
        PKEXEC.into(),
        APT_GET.into(),
        "install".into(),
        "-y".into(),
        "--allow-downgrades".into(),
        package.as_str().into(),
    ])
}

/// Sürüm notlarının (GitHub Markdown'ı) güncelleme penceresinde gösterilecek
/// Pango biçimi. Yalnızca küçük bir alt küme: `#` başlıklar kalın, `-`/`*`
/// maddeler `•`, `**kalın**`, `` `kod` `` eş aralıklı; bağlantılar yalnızca
/// metinleriyle (tıklanmaz). Her şey önce kaçışlanır: notlardaki `<`/`&`
/// biçim olarak yorumlanmaz.
pub fn notes_markup(notes: &str) -> String {
    let mut out = Vec::new();
    for raw in notes.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let rendered = if let Some(rest) = heading_text(trimmed) {
            format!("<b>{}</b>", inline_markup(rest))
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            let pad = if indent >= 2 { "    " } else { "" };
            format!("{pad}• {}", inline_markup(rest))
        } else {
            inline_markup(trimmed)
        };
        out.push(rendered);
    }
    // Ardışık boş satırlar teke iner.
    let mut text = String::new();
    let mut blank = true;
    for line in out {
        if line.is_empty() {
            if !blank {
                text.push('\n');
            }
            blank = true;
            continue;
        }
        blank = false;
        text.push_str(&line);
        text.push('\n');
    }
    text.trim_end().to_string()
}

fn heading_text(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches('#');
    (rest.len() < line.len() && line.len() - rest.len() <= 6 && rest.starts_with(' '))
        .then(|| rest.trim())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Satır içi biçim: kod, kalın, bağlantı metni. Kapanmayan işaret düz kalır.
fn inline_markup(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            out.push_str(&format!("<tt>{}</tt>", escape(&after[..end])));
            rest = &after[end + 1..];
        } else if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
            && end > 0
        {
            out.push_str(&format!("<b>{}</b>", escape(&after[..end])));
            rest = &after[end + 2..];
        } else if let Some(after) = rest.strip_prefix('[')
            && let Some(close) = after.find("](")
            && let Some(paren) = after[close + 2..].find(')')
        {
            out.push_str(&escape(&after[..close]));
            rest = &after[close + 2 + paren + 1..];
        } else {
            let ch = rest.chars().next().unwrap_or_default();
            out.push_str(&escape(&ch.to_string()));
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_json(tag: &str, url_tag: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"body":"Yenilikler\u001b[31m\n- SFTP",
            "assets":[
              {{"name":"sshalperen_0.2.0_amd64.deb","size":10,
                "browser_download_url":"{DOWNLOAD_PREFIX}{url_tag}/sshalperen_0.2.0_amd64.deb"}},
              {{"name":"sshalperen_0.2.0_amd64.deb.sig","size":1,
                "browser_download_url":"{DOWNLOAD_PREFIX}{url_tag}/sshalperen_0.2.0_amd64.deb.sig"}},
              {{"name":"kotu","size":1,"browser_download_url":"https://example.com/kotu"}}
            ]}}"#
        )
    }

    #[test]
    fn versions() {
        let v = Version::parse("v0.10.2").unwrap();
        assert_eq!(v.to_string(), "0.10.2");
        assert!(v > Version::parse("0.9.9").unwrap());
        for bad in [
            "",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1.2.3-rc1",
            "v",
            "1..2",
            "+1.2.3",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn parses_release_and_rejects_foreign_urls() {
        let r = Release::parse(release_json("v0.2.0", "v0.2.0").as_bytes()).unwrap();
        assert_eq!(r.version.to_string(), "0.2.0");
        assert_eq!(r.assets.len(), 2);
        assert_eq!(r.notes, "Yenilikler[31m\n- SFTP");
        assert!(r.is_newer_than(Version::parse("0.1.0").unwrap()));
        assert!(!r.is_newer_than(Version::parse("0.2.0").unwrap()));
        let (file, sig) = r.files_for(InstallKind::Deb, "amd64").unwrap();
        assert!(sig.name == format!("{}.sig", file.name));
        assert!(r.files_for(InstallKind::User, "amd64").is_none());
        // Başka sürümün klasörüne işaret eden adres kabul edilmez.
        let other = Release::parse(release_json("v0.2.0", "v0.1.0").as_bytes()).unwrap();
        assert!(other.assets.is_empty());
        assert!(Release::parse(b"{}").is_none());
        assert!(Release::parse(release_json("v0.2.0-beta", "v0.2.0").as_bytes()).is_none());
    }

    #[test]
    fn install_kind() {
        assert_eq!(
            InstallKind::detect("/usr/bin/sshalperen", "/home/a"),
            InstallKind::Deb
        );
        assert_eq!(
            InstallKind::detect("/home/a/.local/bin/sshalperen", "/home/a/"),
            InstallKind::User
        );
        assert_eq!(
            InstallKind::detect("/home/a/src/target/release/sshalperen", "/home/a"),
            InstallKind::Unsupported
        );
        let v = Version::parse("1.2.3").unwrap();
        assert_eq!(
            InstallKind::User.asset_name(v, "amd64").unwrap(),
            "sshalperen-1.2.3-amd64"
        );
        assert_eq!(InstallKind::Deb.asset_name(v, "../x"), None);
    }

    #[test]
    fn signer_line() {
        let line = allowed_signers_line("ssh-ed25519 AAAAC3Nza+/= yorum\n").unwrap();
        assert_eq!(
            line,
            "sshalperen-release namespaces=\"sshalperen-release\" ssh-ed25519 AAAAC3Nza+/=\n"
        );
        assert!(allowed_signers_line("ssh-rsa AAAA").is_none());
        assert!(allowed_signers_line("ssh-ed25519 AA\"AA").is_none());
    }

    #[test]
    fn release_notes_markdown() {
        let md = "## Yenilikler\n\n\n- **SFTP** sıralama\n  - alt <madde>\n\
                  Bkz. [sürüm](https://x/y) ve `make check` & diğerleri\n* `açık";
        assert_eq!(
            notes_markup(md),
            "<b>Yenilikler</b>\n\n• <b>SFTP</b> sıralama\n    • alt &lt;madde&gt;\n\
             Bkz. sürüm ve <tt>make check</tt> &amp; diğerleri\n• `açık"
        );
        assert_eq!(notes_markup("#etiket değil"), "#etiket değil");
    }
}
