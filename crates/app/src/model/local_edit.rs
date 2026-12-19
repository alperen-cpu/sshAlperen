//! SFTP'de "Yerelde aç ve düzenle" (ADR 0019): uzak dosya bellekteki çalışma
//! dizinine (`$XDG_RUNTIME_DIR/sshalperen/<pid>/edit/<n>/`, `0700`) `0600`
//! izinle, çalıştırılamaz olarak indirilir; kullanıcı onu seçtiği uygulamayla
//! açar. Dosya her kaydedildiğinde `modified` sinyali gelir, arayüz
//! `upload()` ile sunucuya geri yazar. Sunucudaki dosya bu arada değiştiyse
//! `upload(false)` yazmaz, `Upload::RemoteChanged` döner; sormak arayüzün işi.
//!
//! Widget bilmez. Geçici dosyalar uygulama kapanınca `store::runtime::cleanup`
//! ile silinir.

use std::cell::{Cell, OnceCell, RefCell};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use domain::sftp;
use gtk::gio::prelude::*;
use gtk::glib::subclass::Signal;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::files::{Entry, EntryKind, Location, copy_file};

/// Yerelde düzenlenecek dosya için üst sınır.
pub const MAX_SIZE: u64 = 64 * 1024 * 1024;
/// Kaydetme olaylarını birleştirme süresi (editörler birkaç olay üretir).
const SETTLE: Duration = Duration::from_millis(600);

type Result<T> = std::result::Result<T, String>;

/// `upload()` sonucu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upload {
    Done,
    /// Yerelde değişiklik yok (yalnızca dokunulmuş).
    Unchanged,
    /// Sunucudaki dosya indirildikten sonra değişmiş; yazılmadı.
    RemoteChanged,
}

/// Dosyanın değişip değişmediğini anlamak için boyut ve zaman (ns).
type Stamp = (u64, i128);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((meta.len(), i128::try_from(mtime).unwrap_or(i128::MAX)))
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct LocalEdit {
        pub location: OnceCell<Location>,
        pub remote: OnceCell<Vec<u8>>,
        pub local: OnceCell<PathBuf>,
        pub mode: Cell<u32>,
        /// Sunucudaki dosyanın son bilinen değiştirilme zamanı ve boyutu.
        pub remote_stamp: Cell<Option<(Option<i64>, u64)>>,
        /// Son indirilen/yüklenen yerel içeriğin damgası.
        pub synced: Cell<Option<Stamp>>,
        pub monitor: OnceCell<gio::FileMonitor>,
        pub settle: RefCell<Option<glib::SourceId>>,
        pub uploading: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LocalEdit {
        const NAME: &'static str = "SshAlperenLocalEdit";
        type Type = super::LocalEdit;
    }

    impl ObjectImpl for LocalEdit {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            // Yerel kopya kaydedildi (birleştirilmiş, içerik değişmiş).
            SIGNALS.get_or_init(|| vec![Signal::builder("modified").build()])
        }

        fn dispose(&self) {
            if let Some(id) = self.settle.take() {
                id.remove();
            }
            if let Some(m) = self.monitor.get() {
                m.cancel();
            }
        }
    }
}

glib::wrapper! {
    pub struct LocalEdit(ObjectSubclass<imp::LocalEdit>);
}

async fn remote_stamp(location: &Location, path: &[u8]) -> Option<(Option<i64>, u64)> {
    location
        .lookup(path)
        .await
        .ok()
        .flatten()
        .map(|e| (e.mtime, e.size))
}

/// Her düzenleme kendi dizininde: aynı adlı iki dosya karışmasın.
fn edit_dir() -> Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let base = store::runtime::process_dir()
        .ok_or("Geçici dizin yok (XDG_RUNTIME_DIR)")?
        .join("edit");
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = base.join(n.to_string());
    store::secure_fs::ensure_private_dir(&base).map_err(|e| e.to_string())?;
    store::secure_fs::ensure_private_dir(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

impl LocalEdit {
    /// Dosyayı indirir ve izlemeye başlar. Yalnızca uzak, normal dosya.
    pub async fn start(location: Location, dir: &[u8], entry: &Entry) -> Result<Self> {
        if location.is_local() {
            return Err("Dosya zaten bu bilgisayarda".into());
        }
        if entry.kind != EntryKind::File {
            return Err("Yalnızca dosyalar yerelde açılabilir".into());
        }
        if entry.size > MAX_SIZE {
            return Err(format!(
                "Dosya yerelde düzenlemek için çok büyük (en çok {})",
                glib::format_size(MAX_SIZE)
            ));
        }
        let name = sftp::safe_local_name(&entry.name).ok_or("Dosya adı güvenli değil")?;
        let remote = sftp::join(dir, &entry.name);
        let local = edit_dir()?.join(name);
        let local_bytes = local.as_os_str().as_bytes().to_vec();
        // İzin her zaman 0600: sunucudaki çalıştırma biti buraya gelmez.
        copy_file(
            &location,
            &remote,
            &Location::Local,
            &local_bytes,
            0o600,
            |_| {},
            &Cell::new(false),
        )
        .await?;
        let remote_stamp = remote_stamp(&location, &remote).await;

        let edit: Self = glib::Object::new();
        let imp = edit.imp();
        let _ = imp.location.set(location);
        let _ = imp.remote.set(remote);
        imp.mode.set(entry.mode.unwrap_or(0o644) & 0o777);
        imp.remote_stamp.set(remote_stamp);
        imp.synced.set(stamp(&local));
        // Editörler çoğu zaman geçici dosyaya yazıp yeniden adlandırır:
        // dizin izlenir, yalnızca bu adın olayları sayılır.
        let monitor = gio::File::for_path(local.parent().unwrap_or(&local))
            .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            .map_err(|e| e.to_string())?;
        let file_name = local.file_name().map(|n| n.to_os_string());
        monitor.connect_changed(glib::clone!(
            #[weak]
            edit,
            move |_, file, other, _| {
                let is_ours = |f: Option<&gio::File>| {
                    f.and_then(|f| f.basename()).map(|b| b.into_os_string()) == file_name
                };
                if is_ours(Some(file)) || is_ours(other) {
                    edit.schedule_check();
                }
            }
        ));
        let _ = imp.monitor.set(monitor);
        let _ = imp.local.set(local);
        Ok(edit)
    }

    pub fn local_path(&self) -> &Path {
        self.imp().local.get().expect("start() ayarlar")
    }

    pub fn display_name(&self) -> String {
        self.imp()
            .remote
            .get()
            .map(|r| sftp::display_name(r.rsplit(|&b| b == b'/').next().unwrap_or(r)))
            .unwrap_or_default()
    }

    /// Bu düzenleme `location`daki `path` için mi?
    pub fn is_for(&self, location: &Location, path: &[u8]) -> bool {
        self.imp().location.get() == Some(location)
            && self.imp().remote.get().map(Vec::as_slice) == Some(path)
    }

    pub fn connect_modified<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "modified",
            false,
            glib::closure_local!(move |s: &Self| f(s)),
        )
    }

    fn schedule_check(&self) {
        let imp = self.imp();
        if let Some(id) = imp.settle.take() {
            id.remove();
        }
        let id = glib::timeout_add_local_once(
            SETTLE,
            glib::clone!(
                #[weak(rename_to = edit)]
                self,
                move || {
                    edit.imp().settle.take();
                    if !edit.imp().uploading.get()
                        && stamp(edit.local_path()) != edit.imp().synced.get()
                    {
                        edit.emit_by_name::<()>("modified", &[]);
                    }
                }
            ),
        );
        imp.settle.replace(Some(id));
    }

    /// Yerel kopyayı sunucuya yazar. `force` değilse önce sunucudaki dosyanın
    /// indirildiğinden beri değişmediğine bakılır.
    pub async fn upload(&self, force: bool) -> Result<Upload> {
        let imp = self.imp();
        let local = self.local_path().to_path_buf();
        let now = stamp(&local);
        if now.is_none() {
            return Err("Yerel kopya bulunamadı".into());
        }
        if now == imp.synced.get() {
            return Ok(Upload::Unchanged);
        }
        let (Some(location), Some(remote)) = (imp.location.get(), imp.remote.get()) else {
            return Err("Düzenleme başlamadı".into());
        };
        if imp.uploading.replace(true) {
            return Ok(Upload::Unchanged);
        }
        let result = async {
            if !force {
                let current = location.lookup(remote).await?.map(|e| (e.mtime, e.size));
                if current != imp.remote_stamp.get() {
                    return Ok(Upload::RemoteChanged);
                }
            }
            copy_file(
                &Location::Local,
                local.as_os_str().as_bytes(),
                location,
                remote,
                imp.mode.get(),
                |_| {},
                &Cell::new(false),
            )
            .await?;
            imp.synced.set(now);
            imp.remote_stamp.set(remote_stamp(location, remote).await);
            Ok(Upload::Done)
        }
        .await;
        imp.uploading.set(false);
        // Yükleme sürerken yeniden kaydedildiyse bir daha bak.
        if result.is_ok() && stamp(&local) != imp.synced.get() {
            self.schedule_check();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::sftp::SftpClient;

    /// `schedule_check` `timeout_add_local_once` kullanır; bu, varsayılan ana
    /// bağlamı ister. Onu tutan testlerle (askpass, ssh_keys) aynı anda
    /// koşmasın.
    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let _guard = crate::model::MAIN_CONTEXT_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| ctx.block_on(f))
            .expect("ana bağlam alınamadı")
    }

    /// Aynı makinedeki sftp-server ile: indir (0600), düzenle, yükle;
    /// sunucu tarafı değişince sormadan yazmaz.
    #[test]
    fn edits_round_trip_and_detect_remote_change() {
        let server = "/usr/lib/openssh/sftp-server";
        if !Path::new(server).exists() || store::runtime::process_dir().is_none() {
            return;
        }
        let dir = tempfile::tempdir().expect("geçici dizin");
        let remote_file = dir.path().join("nginx.conf");
        std::fs::write(&remote_file, b"eski").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&remote_file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let old = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        std::fs::File::open(&remote_file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        block_on(async {
            let cmd = domain::session::test_command(&[server]);
            let client = SftpClient::connect(&cmd, &[], Vec::new()).await.unwrap();
            let location = Location::Remote(client);
            let dir_bytes = dir.path().as_os_str().as_bytes().to_vec();
            let entry = location
                .lookup(&sftp::join(&dir_bytes, b"nginx.conf"))
                .await
                .unwrap()
                .unwrap();
            let edit = LocalEdit::start(location.clone(), &dir_bytes, &entry)
                .await
                .unwrap();
            let local = edit.local_path().to_path_buf();
            assert_eq!(std::fs::read(&local).unwrap(), b"eski");
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&local).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "yerel kopya özel ve çalıştırılamaz");
            }
            assert!(local.starts_with(store::runtime::process_dir().unwrap()));
            assert_eq!(edit.upload(false).await, Ok(Upload::Unchanged));

            std::fs::write(&local, b"yeni").unwrap();
            assert_eq!(edit.upload(false).await, Ok(Upload::Done));
            assert_eq!(std::fs::read(&remote_file).unwrap(), b"yeni");

            // Sunucuda başkası değiştirdi.
            std::fs::write(&remote_file, b"baskasi").unwrap();
            std::fs::File::open(&remote_file)
                .unwrap()
                .set_modified(old)
                .unwrap();
            std::fs::write(&local, b"benimki").unwrap();
            assert_eq!(edit.upload(false).await, Ok(Upload::RemoteChanged));
            assert_eq!(std::fs::read(&remote_file).unwrap(), b"baskasi");
            assert_eq!(edit.upload(true).await, Ok(Upload::Done));
            assert_eq!(std::fs::read(&remote_file).unwrap(), b"benimki");
        });
    }
}
