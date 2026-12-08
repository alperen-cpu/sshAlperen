//! Sürüm denetimi ve tek tıkla güncelleme (ADR 0012). Kurallar
//! `domain::update`te; burada ağ (libsoup), dosya ve süreç işleri var.
//!
//! Akış: GitHub'a son sürüm sorulur → daha yeniyse pencere bildirir →
//! kullanıcı "Güncelle" derse kurulum türüne uygun dosya ve imzası çalışma
//! dizinine (bellekte, `0700`) indirilir → imza gömülü sürüm anahtarıyla
//! `ssh-keygen -Y verify` ile doğrulanır → `.deb` ise `pkexec apt-get`,
//! kullanıcı kurulumuysa dosya yerine yazılır. İmza tutmazsa hiçbir şey
//! kurulmaz.
//!
//! İstekte kişisel bilgi yoktur: yalnızca `sshAlperen/<sürüm>` tarayıcı adı.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use domain::update::{
    self, InstallKind, LATEST_RELEASE_API, MAX_API_RESPONSE, MAX_SIGNATURE, Release, Version,
};
use domain::{Programs, RuntimePath};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use soup::prelude::*;

/// Bu programın sürümü.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Sürümleri imzalayan anahtar (genel kısmı; özel anahtar yalnızca sürümü
/// yayımlayanda durur, bkz. `scripts/release.sh`).
const RELEASE_KEY: &str = include_str!("../../../../data/release-signing.pub");

type Result<T> = std::result::Result<T, String>;

pub fn current_version() -> Option<Version> {
    Version::parse(CURRENT)
}

/// Bu kurulum kendiliğinden güncellenebilir mi?
pub fn install_kind() -> InstallKind {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .unwrap_or_default();
    InstallKind::detect(&exe, &glib::home_dir().to_string_lossy())
}

/// dpkg mimarisi adı (`amd64`, `arm64`).
pub fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

/// Yalnızca geliştirme sürümü: `SSHALPEREN_UPDATE_BASE` ile yerel bir test
/// sunucusu (`<taban>/latest.json`, `<taban>/download/v<sürüm>/…`).
fn test_base() -> Option<String> {
    crate::DEVEL
        .then(|| std::env::var("SSHALPEREN_UPDATE_BASE").ok())
        .flatten()
}

fn session() -> soup::Session {
    let session = soup::Session::new();
    session.set_user_agent(&format!("sshAlperen/{CURRENT}"));
    session.set_timeout(60);
    session
}

/// Son sürüm; bu sürümden yeni değilse `None`.
pub async fn check() -> Result<Option<Release>> {
    let current = current_version().ok_or("Sürüm okunamadı")?;
    let (url, prefix) = match test_base() {
        Some(base) => (format!("{base}/latest.json"), format!("{base}/download/")),
        None => (
            LATEST_RELEASE_API.to_string(),
            update::DOWNLOAD_PREFIX.to_string(),
        ),
    };
    let body = fetch(&session(), &url, MAX_API_RESPONSE as u64, |_| {}).await?;
    let release = Release::parse_with_prefix(&body, &prefix).ok_or("Sürüm bilgisi okunamadı")?;
    Ok(release.is_newer_than(current).then_some(release))
}

/// GET; cevap `limit` baytı geçerse durur. `progress`: inen bayt.
async fn fetch(
    session: &soup::Session,
    url: &str,
    limit: u64,
    mut progress: impl FnMut(u64),
) -> Result<Vec<u8>> {
    let message = soup::Message::new("GET", url).map_err(|e| e.to_string())?;
    if let Some(headers) = message.request_headers() {
        headers.append(
            "Accept",
            "application/vnd.github+json, application/octet-stream",
        );
    }
    let stream = session
        .send_future(&message, glib::Priority::DEFAULT)
        .await
        .map_err(|e| format!("Bağlanılamadı: {e}"))?;
    let status = message.status_code();
    if status != 200 {
        return Err(match status {
            404 => "Yayımlanmış sürüm bulunamadı".to_string(),
            403 | 429 => "GitHub şu an çok fazla istek alıyor; sonra dene".to_string(),
            n => format!("Sunucu {n} döndü"),
        });
    }
    let mut out = Vec::new();
    loop {
        let bytes = stream
            .read_bytes_future(64 * 1024, glib::Priority::DEFAULT)
            .await
            .map_err(|e| format!("İndirme kesildi: {e}"))?;
        if bytes.is_empty() {
            break;
        }
        out.extend_from_slice(&bytes);
        if out.len() as u64 > limit {
            return Err("Dosya beklenenden büyük".into());
        }
        progress(out.len() as u64);
    }
    let _ = stream.close_future(glib::Priority::DEFAULT).await;
    Ok(out)
}

/// İndirilen dosyaları çalışma dizininde tutar; bırakılınca siler.
struct Downloads(Vec<PathBuf>);

impl Drop for Downloads {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = store::secure_fs::remove_private(path);
        }
    }
}

impl Downloads {
    fn write(&mut self, name: &str, contents: &[u8]) -> Result<RuntimePath> {
        let dir = store::runtime::process_dir().ok_or("Çalışma dizini yok")?;
        let path = dir.join(name);
        let _ = store::secure_fs::remove_private(&path);
        self.0.push(path.clone());
        store::secure_fs::create_private_new(&path, contents).map_err(|e| e.to_string())?;
        path.to_str()
            .and_then(|p| RuntimePath::new(p).ok())
            .ok_or_else(|| "Geçersiz geçici yol".to_string())
    }
}

/// Güncellemeyi indirir, doğrular ve kurar. `progress`: 0.0–1.0 (indirme).
pub async fn install(
    release: &Release,
    programs: &Programs,
    mut progress: impl FnMut(f64),
) -> Result<()> {
    let kind = install_kind();
    let (file, sig) = release
        .files_for(kind, arch())
        .ok_or("Bu kurulum için güncelleme dosyası yok")?;
    let session = session();
    let signature = fetch(&session, &sig.url, MAX_SIGNATURE, |_| {}).await?;
    let total = file.size.max(1);
    let data = fetch(&session, &file.url, file.size, |n| {
        progress(n as f64 / total as f64)
    })
    .await?;
    if data.len() as u64 != file.size {
        return Err("İndirilen dosyanın boyu tutmuyor".into());
    }

    let mut downloads = Downloads(Vec::new());
    let signers = update::allowed_signers_line(RELEASE_KEY).ok_or("Sürüm anahtarı bozuk")?;
    let signers = downloads.write("allowed_signers", signers.as_bytes())?;
    let sig_path = downloads.write(&sig.name, &signature)?;
    let file_path = downloads.write(&file.name, &data)?;
    verify(programs, &signers, &sig_path, &file_path).await?;

    match kind {
        InstallKind::Deb => run(&update::deb_install_command(&file_path)).await,
        InstallKind::User => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            store::install::replace_executable(&data, &exe).map_err(|e| e.to_string())
        }
        InstallKind::Unsupported => Err("Bu kurulum kendiliğinden güncellenemez".into()),
    }
}

/// İmza gömülü anahtarla doğrulanır; tutmazsa hata.
async fn verify(
    programs: &Programs,
    signers: &RuntimePath,
    signature: &RuntimePath,
    file: &RuntimePath,
) -> Result<()> {
    let command = update::verify_command(programs, signers, signature);
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    launcher.set_stdin_file_path(Some(Path::new(file.as_str())));
    let argv: Vec<&OsStr> = command.argv().iter().map(OsStr::new).collect();
    let process = launcher.spawn(&argv).map_err(|e| e.to_string())?;
    process.wait_future().await.map_err(|e| e.to_string())?;
    if process.is_successful() {
        Ok(())
    } else {
        Err("İmza doğrulanamadı; güncelleme kurulmadı".into())
    }
}

/// Kurulum komutu (pkexec): kullanıcı yetki penceresini kapatırsa hata.
async fn run(command: &domain::CommandLine) -> Result<()> {
    let argv: Vec<&OsStr> = command.argv().iter().map(OsStr::new).collect();
    let process = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|e| e.to_string())?;
    let (_, stderr) = process
        .communicate_utf8_future(None)
        .await
        .map_err(|e| e.to_string())?;
    if process.is_successful() {
        return Ok(());
    }
    // pkexec: 126 vazgeçildi, 127 yetki verilmedi.
    let status = process.exit_status();
    if matches!(status, 126 | 127) {
        return Err("Yetki verilmedi; güncelleme kurulmadı".into());
    }
    let last = stderr
        .as_deref()
        .and_then(|s| s.lines().rev().find(|l| !l.trim().is_empty()))
        .map(|l| {
            l.chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect::<String>()
        })
        .unwrap_or_default();
    Err(format!("Paket kurulamadı: {last}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gömülü genel anahtar geçerli bir `allowed_signers` satırı verir.
    #[test]
    fn embedded_key_is_valid() {
        assert!(update::allowed_signers_line(RELEASE_KEY).is_some());
        assert!(current_version().is_some());
    }
}
