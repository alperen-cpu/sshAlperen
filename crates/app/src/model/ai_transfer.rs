//! Yapay zekânın istediği, kullanıcının onayladığı tek dosyalık aktarım
//! (ADR 0029 eki). Kurallar `domain::ai_files`te, SFTP `model::sftp`dedir.
//!
//! Yerelde onay penceresinde gösterilen, bağlantıları çözülmüş gerçek yoldur.
//! Sunucuya önce gizli bir yan dosyaya yazılır, bitince asıl adına taşınır:
//! yarıda kalan aktarım var olan dosyayı bozmaz.

use std::cell::Cell;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use domain::ai_files::{self, FilePath, MAX_FILE};
use gtk::gio::prelude::*;
use gtk::{gio, glib};

use super::files::{Location, copy_file};
use super::sftp::SftpClient;

/// "Durdur"dan sonra yarım dosyanın silinmesi için beklenen süre; sonra
/// bağlantı kesilir (cevap vermeyen sunucu takılı bırakmasın).
const ABORT_GRACE: Duration = Duration::from_secs(3);

const TYPE_MASK: u32 = 0o170_000;
const REGULAR: u32 = 0o100_000;

type Result<T> = std::result::Result<T, String>;

/// Gönderilecek dosya; onaydan sonra değişip değişmediği karşılaştırılır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub path: PathBuf,
    pub size: u64,
    mode: u32,
    modified: (i64, i64),
    inode: (u64, u64),
}

fn expand(path: &FilePath) -> PathBuf {
    match path.in_home() {
        Some(rest) => glib::home_dir().join(rest),
        None => PathBuf::from(path.as_str()),
    }
}

/// Üst dizinin bağlantıları çözülmüş hâli + dosya adı.
fn real_path(path: &Path) -> Result<PathBuf> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err("Yol dosya adıyla bitmeli.".into());
    };
    let parent = parent.canonicalize().map_err(|e| {
        format!(
            "Bu bilgisayardaki klasör açılamadı ({}): {e}",
            parent.display()
        )
    })?;
    if !parent.is_dir() {
        return Err(format!("{} bir klasör değil.", parent.display()));
    }
    Ok(parent.join(name))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    gio::spawn_blocking(f)
        .await
        .unwrap_or_else(|_| Err("Dosya bilgisi okunamadı.".into()))
}

pub async fn source(path: &FilePath) -> Result<Source> {
    let path = expand(path);
    blocking(move || source_at(&path)).await
}

fn source_at(path: &Path) -> Result<Source> {
    let path = real_path(path)?;
    let home = glib::home_dir();
    let home = home.canonicalize().unwrap_or(home);
    if let Some(reason) = ai_files::source_refusal(&path, &home) {
        return Err(reason.into());
    }
    // Uygulamanın dizinleri XDG değişkenleriyle başka yerde de olabilir.
    let own = [store::paths::config_dir(), store::paths::data_dir()];
    if own
        .into_iter()
        .flatten()
        .filter_map(|d| d.canonicalize().ok())
        .any(|d| path.starts_with(d))
    {
        return Err("sshAlperen'in kendi dosyaları gönderilemez.".into());
    }
    let meta = path.symlink_metadata().map_err(|e| {
        format!(
            "Bu bilgisayardaki dosya okunamadı ({}): {e}",
            path.display()
        )
    })?;
    if meta.is_symlink() {
        return Err("Bu yol bir sembolik bağlantı; gerçek dosyanın yolunu ver.".into());
    }
    if meta.is_dir() {
        return Err("Bu bir klasör; önce arşiv yap (tar), sonra arşivi gönder.".into());
    }
    if !meta.is_file() {
        return Err("Yalnızca normal dosyalar gönderilebilir.".into());
    }
    if meta.len() > MAX_FILE {
        return Err(too_big());
    }
    Ok(Source {
        size: meta.len(),
        mode: meta.permissions().mode() & 0o777,
        modified: (meta.mtime(), meta.mtime_nsec()),
        inode: (meta.dev(), meta.ino()),
        path,
    })
}

/// İndirmenin yerel hedefi: klasör var, dosya yok.
pub async fn target(path: &FilePath) -> Result<PathBuf> {
    let path = expand(path);
    blocking(move || target_at(&path)).await
}

fn target_at(path: &Path) -> Result<PathBuf> {
    let path = real_path(path)?;
    if let Some(reason) = ai_files::target_refusal(&path) {
        return Err(reason.into());
    }
    match path.symlink_metadata() {
        Ok(_) => Err(format!(
            "{} zaten var; üzerine yazılmaz, başka ad seç.",
            path.display()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(path),
        Err(e) => Err(format!("Hedefe bakılamadı ({}): {e}", path.display())),
    }
}

fn too_big() -> String {
    format!("Dosya çok büyük (en çok {}).", glib::format_size(MAX_FILE))
}

/// Aynı dizinde, aktarımın kullandığı gizli yan dosya.
fn beside(path: &[u8], suffix: &str) -> Vec<u8> {
    let cut = path.iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
    let mut out = path[..cut].to_vec();
    out.push(b'.');
    out.extend_from_slice(&path[cut..]);
    out.extend_from_slice(suffix.as_bytes());
    out
}

/// Sunucuya gönderir; gönderilen bayt sayısını döner.
pub async fn upload(
    client: &SftpClient,
    source: &Source,
    remote: &FilePath,
    overwrite: bool,
    cancel: &gio::Cancellable,
) -> Result<u64> {
    let to = remote.remote().as_bytes();
    let old_mode = match client.lstat(to).await {
        Err(e) if e.is_not_found() => None,
        Err(e) => return Err(format!("Sunucudaki hedefe bakılamadı: {e}")),
        Ok(attrs) if attrs.is_dir() => {
            return Err("Sunucudaki hedef bir klasör; dosya adını da yaz.".into());
        }
        Ok(attrs) => {
            let mode = attrs.permissions.unwrap_or(REGULAR | 0o644);
            if mode & TYPE_MASK != REGULAR {
                return Err("Sunucudaki hedef normal bir dosya değil; dokunulmadı.".into());
            }
            if !overwrite {
                return Err(
                    "Sunucuda bu adla bir dosya var; değiştirilmedi. Kullanıcı isterse \
                     uzerine_yaz ile yeniden gönder."
                        .into(),
                );
            }
            Some(mode & 0o777)
        }
    };
    let part = beside(to, &format!(".{}.part", glib::uuid_string_random()));
    let remote_side = Location::Remote(client.clone());
    let sent = copy(
        client,
        (&Location::Local, source.path.as_os_str().as_bytes()),
        (&remote_side, &part),
        old_mode.unwrap_or(source.mode),
        cancel,
    )
    .await;
    let placed = match sent {
        Ok(sent) if sent != source.size => Err("Dosya aktarılırken değişti.".into()),
        Ok(sent) => {
            // Sunucunun umask'ı kısmış olabilir; eski dosyanın izni korunur.
            if let Some(mode) = old_mode
                && let Err(e) = client.set_mode(&part, mode).await
            {
                tracing::debug!("izinler korunamadı: {e}");
            }
            replace(client, &part, to, old_mode.is_some())
                .await
                .map(|()| sent)
        }
        Err(e) => Err(e),
    };
    if placed.is_err() {
        let _ = client.remove(&part).await;
    }
    placed
}

/// Yan dosyayı asıl adına taşır. SFTP v3 var olanın üzerine taşımaz: eski
/// dosya önce kenara alınır, olmazsa geri konur.
async fn replace(client: &SftpClient, part: &[u8], to: &[u8], exists: bool) -> Result<()> {
    let failed = |e| format!("Dosya yerine konamadı: {e}");
    if !exists {
        return client.rename(part, to).await.map_err(failed);
    }
    let old = beside(to, &format!(".{}.old", glib::uuid_string_random()));
    client.rename(to, &old).await.map_err(failed)?;
    if let Err(e) = client.rename(part, to).await {
        return Err(match client.rename(&old, to).await {
            Ok(()) => failed(e),
            Err(_) => format!(
                "Dosya yerine konamadı: {e}. Eski dosya şu adla duruyor: {}",
                String::from_utf8_lossy(&old)
            ),
        });
    }
    if let Err(e) = client.remove(&old).await {
        tracing::debug!("eski dosya silinemedi: {e}");
    }
    Ok(())
}

/// Bu bilgisayara indirir; indirilen bayt sayısını döner.
pub async fn download(
    client: &SftpClient,
    remote: &FilePath,
    target: &Path,
    cancel: &gio::Cancellable,
) -> Result<u64> {
    let from = remote.remote().as_bytes();
    // Bağlantı izlenir: `current.log` gibi adlar da indirilebilsin.
    let attrs = client
        .stat(from)
        .await
        .map_err(|e| format!("Sunucudaki dosya okunamadı: {e}"))?;
    if attrs.is_dir() {
        return Err("Sunucudaki yol bir klasör; önce arşiv yap (tar), sonra arşivi al.".into());
    }
    if attrs
        .permissions
        .is_some_and(|mode| mode & TYPE_MASK != REGULAR)
    {
        return Err("Yalnızca normal dosyalar alınabilir.".into());
    }
    if attrs.size.is_some_and(|size| size > MAX_FILE) {
        return Err(too_big());
    }
    // Yalnızca kullanıcı okuyup yazabilir; çalıştırılabilir olmaz.
    copy(
        client,
        (&Location::Remote(client.clone()), from),
        (&Location::Local, target.as_os_str().as_bytes()),
        0o600,
        cancel,
    )
    .await
}

/// Kopyalar; `cancel` tetiklenirse ya da sınır aşılırsa durur.
async fn copy(
    client: &SftpClient,
    from: (&Location, &[u8]),
    to: (&Location, &[u8]),
    mode: u32,
    cancel: &gio::Cancellable,
) -> Result<u64> {
    let stop = Rc::new(Cell::new(false));
    let watcher = glib::spawn_future_local(glib::clone!(
        #[strong]
        stop,
        #[strong]
        cancel,
        #[strong]
        client,
        async move {
            cancel.future().await;
            stop.set(true);
            glib::timeout_future(ABORT_GRACE).await;
            client.disconnect();
        }
    ));
    let mut bytes = 0u64;
    let result = copy_file(
        from.0,
        from.1,
        to.0,
        to.1,
        mode,
        |n| {
            bytes += n;
            if bytes > MAX_FILE {
                stop.set(true);
            }
        },
        &stop,
    )
    .await;
    watcher.abort();
    if cancel.is_cancelled() && result.is_err() {
        return Err("Durduruldu; dosya aktarılmadı.".into());
    }
    if bytes > MAX_FILE {
        return Err(too_big());
    }
    result.map(|()| bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<F: Future>(f: F) -> F::Output {
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| ctx.block_on(f)).unwrap()
    }

    fn file_path(path: &Path) -> FilePath {
        FilePath::new(path.to_str().unwrap()).unwrap()
    }

    /// Gizli olmayan geçici dizin (`target_refusal` `.tmpX`i reddeder).
    fn temp() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("ai-dosya")
            .tempdir()
            .unwrap()
    }

    #[test]
    fn local_paths_are_resolved_and_checked() {
        let dir = temp();
        let real = dir.path().canonicalize().unwrap();
        std::fs::create_dir(dir.path().join("a")).unwrap();
        std::fs::write(dir.path().join("a/x.txt"), "x").unwrap();
        std::os::unix::fs::symlink("a", dir.path().join("b")).unwrap();
        std::os::unix::fs::symlink("a/x.txt", dir.path().join("link")).unwrap();
        std::fs::create_dir(dir.path().join(".gizli")).unwrap();
        std::os::unix::fs::symlink(".gizli", dir.path().join("acik")).unwrap();

        let found = source_at(&dir.path().join("b/x.txt")).unwrap();
        assert_eq!(found.path, real.join("a/x.txt"));
        assert_eq!(found.size, 1);
        for bad in ["link", "a", "yok", "yok/x"] {
            assert!(source_at(&dir.path().join(bad)).is_err(), "{bad}");
        }
        assert_eq!(
            target_at(&dir.path().join("b/yeni")).unwrap(),
            real.join("a/yeni")
        );
        // Var olan dosya, bağlantı ve bağlantıyla ulaşılan gizli dizin.
        for bad in ["a/x.txt", "link", "acik/x", ".gizli/x", "yok/x"] {
            assert!(target_at(&dir.path().join(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn sends_replaces_and_fetches() {
        let server = "/usr/lib/openssh/sftp-server";
        if !Path::new(server).exists() {
            return;
        }
        let dir = temp();
        let local = dir.path().join("yerel.bin");
        let data: Vec<u8> = (0..700_001u32).map(|i| (i * 7 % 256) as u8).collect();
        std::fs::write(&local, &data).unwrap();
        let far = dir.path().join("sunucu");
        std::fs::create_dir(&far).unwrap();
        let remote = file_path(&far.join("hedef.bin"));
        let names = || -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&far)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
                .collect();
            names.sort();
            names
        };
        block_on(async {
            let cmd = domain::session::test_command(&[server]);
            let client = SftpClient::connect(&cmd, &[], Vec::new()).await.unwrap();
            let go = gio::Cancellable::new();
            let src = source_at(&local).unwrap();
            let sent = upload(&client, &src, &remote, false, &go).await.unwrap();
            assert_eq!(sent, data.len() as u64);
            assert_eq!(std::fs::read(far.join("hedef.bin")).unwrap(), data);

            // Var olan dosya izinsiz değişmez; izinle değişir, izni korunur.
            let target = far.join("hedef.bin");
            std::fs::write(&target, "eski").unwrap();
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
            assert!(upload(&client, &src, &remote, false, &go).await.is_err());
            assert_eq!(std::fs::read(&target).unwrap(), b"eski");

            // Durdurulan aktarım eskisini bozmaz, yarım dosya bırakmaz.
            let stopped = gio::Cancellable::new();
            stopped.cancel();
            assert!(
                upload(&client, &src, &remote, true, &stopped)
                    .await
                    .is_err()
            );
            assert_eq!(std::fs::read(&target).unwrap(), b"eski");
            assert_eq!(names(), ["hedef.bin"]);

            upload(&client, &src, &remote, true, &go).await.unwrap();
            assert_eq!(std::fs::read(&target).unwrap(), data);
            assert_eq!(target.metadata().unwrap().mode() & 0o777, 0o640);
            assert_eq!(names(), ["hedef.bin"]);

            // Klasör ve bağlantı hedef olamaz.
            assert!(
                upload(&client, &src, &file_path(&far), true, &go)
                    .await
                    .is_err()
            );
            std::os::unix::fs::symlink(&local, far.join("bag")).unwrap();
            assert!(
                upload(&client, &src, &file_path(&far.join("bag")), true, &go)
                    .await
                    .is_err()
            );

            let down = target_at(&dir.path().join("inen.bin")).unwrap();
            let got = download(&client, &remote, &down, &go).await.unwrap();
            assert_eq!(got, data.len() as u64);
            assert_eq!(std::fs::read(&down).unwrap(), data);
            assert_eq!(down.metadata().unwrap().mode() & 0o777, 0o600);
            assert!(
                download(&client, &file_path(&far), &down, &go)
                    .await
                    .is_err()
            );
        });
    }
}
