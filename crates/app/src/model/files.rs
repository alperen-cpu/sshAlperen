//! SFTP ekranının dosya işlemleri (ADR 0011): yerel disk (gio) ve uzak
//! sunucu (`SftpClient`) aynı arayüzle kullanılır; aktarım her yönde
//! (yerel→uzak, uzak→yerel, uzak→uzak, yerel→yerel) aynı koddur.
//!
//! Yollar her iki tarafta da bayt dizisidir (Unix yolu). Kaynaktan gelen
//! adlar hedefte kullanılmadan önce `domain::sftp::safe_local_name`dan
//! geçer: `/`, `..` ya da NUL içeren ad atlanır (kötü niyetli sunucu başka
//! dizine yazdıramaz). Sembolik bağlantılı dizinler izlenmez (döngü ve
//! beklenmedik yere inme olmasın); bağlantılı dosyalar hedefin içeriğiyle
//! kopyalanır.
//!
//! Dosya ve klasörlerin değiştirilme zamanı korunur (izin vermeyen sunucuda
//! sessizce atlanır).
//!
//! Yerelde indirilen dosya önce gizli bir `.ad.sshalperen-part` dosyasına
//! (`0600`) yazılır, bitince izinleri ayarlanıp asıl adına taşınır; yarıda
//! kalan aktarım yarım dosya bırakmaz.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::OnceLock;

use domain::sftp::{self, Attrs, CHUNK, OpenMode};
use gtk::gio::prelude::*;
use gtk::glib::subclass::Signal;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::sftp::{Reply, SftpClient, expect_data, expect_status};

/// Aynı anda yoldaki okuma/yazma isteği (32 KiB × 16 = 512 KiB).
const WINDOW: usize = 16;
/// Dizin aktarımında en çok derinlik ve öğe (bozuk/kötü sunucuya karşı).
const MAX_DEPTH: usize = 64;
const MAX_STEPS: usize = 200_000;
const PART_SUFFIX: &str = ".sshalperen-part";

type Result<T> = std::result::Result<T, String>;

/// Bir dosya panelinin gösterdiği yer.
#[derive(Debug, Clone, PartialEq)]
pub enum Location {
    Local,
    Remote(SftpClient),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Dir,
    File,
    Other,
}

/// Dizindeki bir öğe. `kind` bağlantı izlenerek, `link` bağlantının
/// kendisinden gelir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: Vec<u8>,
    pub kind: EntryKind,
    pub link: bool,
    pub size: u64,
    pub mtime: Option<i64>,
    pub mode: Option<u32>,
}

impl Entry {
    /// İçine inilebilir dizin (bağlantı olmayan).
    pub fn is_real_dir(&self) -> bool {
        self.kind == EntryKind::Dir && !self.link
    }

    pub fn display_name(&self) -> String {
        sftp::display_name(&self.name)
    }
}

fn local_path(path: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(path))
}

fn local_file(path: &[u8]) -> gio::File {
    gio::File::for_path(local_path(path))
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

const LOCAL_ATTRS: &str = "standard::name,standard::type,standard::size,\
                           standard::is-symlink,time::modified,unix::mode";

fn local_entry(info: &gio::FileInfo) -> Entry {
    let kind = match info.file_type() {
        gio::FileType::Directory => EntryKind::Dir,
        gio::FileType::Regular => EntryKind::File,
        _ => EntryKind::Other,
    };
    Entry {
        name: info.name().as_os_str().as_bytes().to_vec(),
        kind,
        link: info.is_symlink(),
        size: u64::try_from(info.size()).unwrap_or(0),
        mtime: info.modification_date_time().map(|d| d.to_unix()),
        mode: info
            .has_attribute("unix::mode")
            .then(|| info.attribute_uint32("unix::mode") & 0o7777),
    }
}

fn remote_entry(name: Vec<u8>, lstat: &Attrs, target: Option<&Attrs>) -> Entry {
    let attrs = target.unwrap_or(lstat);
    let kind = if attrs.is_dir() {
        EntryKind::Dir
    } else if attrs.is_regular() {
        EntryKind::File
    } else {
        EntryKind::Other
    };
    Entry {
        name,
        kind,
        link: lstat.is_symlink(),
        size: attrs.size.unwrap_or(0),
        mtime: attrs.mtime.map(i64::from),
        // Yereldeki gibi özel bitler de (aktarım yine yalnızca 0o777 taşır).
        mode: attrs.permission_bits(),
    }
}

impl Location {
    pub fn is_local(&self) -> bool {
        matches!(self, Location::Local)
    }

    /// Açılışta gösterilecek dizin.
    pub async fn home(&self) -> Result<Vec<u8>> {
        match self {
            Location::Local => Ok(glib::home_dir().as_os_str().as_bytes().to_vec()),
            Location::Remote(c) => c.realpath(b".").await.map_err(err),
        }
    }

    /// Yolu mutlak ve sade hâle getirir (uzakta sunucu çözer).
    pub async fn resolve(&self, path: &[u8]) -> Result<Vec<u8>> {
        match self {
            Location::Local => {
                let file = local_file(path);
                let info = file
                    .query_info_future(
                        "standard::type",
                        gio::FileQueryInfoFlags::NONE,
                        glib::Priority::DEFAULT,
                    )
                    .await
                    .map_err(err)?;
                if info.file_type() != gio::FileType::Directory {
                    return Err("Dizin değil".into());
                }
                Ok(file
                    .path()
                    .map(|p| p.as_os_str().as_bytes().to_vec())
                    .unwrap_or_else(|| path.to_vec()))
            }
            Location::Remote(c) => {
                let real = c.realpath(path).await.map_err(err)?;
                if !c.stat(&real).await.map_err(err)?.is_dir() {
                    return Err("Dizin değil".into());
                }
                Ok(real)
            }
        }
    }

    pub async fn list(&self, dir: &[u8]) -> Result<Vec<Entry>> {
        match self {
            Location::Local => {
                let enumerator = local_file(dir)
                    .enumerate_children_future(
                        LOCAL_ATTRS,
                        gio::FileQueryInfoFlags::NONE,
                        glib::Priority::DEFAULT,
                    )
                    .await
                    .map_err(err)?;
                let mut out = Vec::new();
                loop {
                    let infos = enumerator
                        .next_files_future(256, glib::Priority::DEFAULT)
                        .await
                        .map_err(err)?;
                    if infos.is_empty() {
                        break;
                    }
                    out.extend(infos.iter().map(local_entry));
                }
                Ok(out)
            }
            Location::Remote(c) => {
                let names = c.list(dir).await.map_err(err)?;
                // Bağlantıların hedefi (dizin mi?) art arda sorulur.
                let targets: Vec<Option<Reply>> = names
                    .iter()
                    .map(|n| {
                        n.attrs
                            .is_symlink()
                            .then(|| c.stat_reply(&sftp::join(dir, &n.name)))
                    })
                    .collect();
                let mut out = Vec::with_capacity(names.len());
                for (n, target) in names.into_iter().zip(targets) {
                    let target = match target {
                        Some(r) => r
                            .get()
                            .await
                            .ok()
                            .and_then(|r| super::sftp::expect_attrs(r).ok()),
                        None => None,
                    };
                    out.push(remote_entry(n.name, &n.attrs, target.as_ref()));
                }
                Ok(out)
            }
        }
    }

    /// Bağlantı izlenmeden öğenin bilgisi; yoksa `None`.
    pub async fn lookup(&self, path: &[u8]) -> Result<Option<Entry>> {
        let name = path.rsplit(|&b| b == b'/').next().unwrap_or(path).to_vec();
        match self {
            Location::Local => {
                match local_file(path)
                    .query_info_future(
                        LOCAL_ATTRS,
                        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                        glib::Priority::DEFAULT,
                    )
                    .await
                {
                    Ok(info) => Ok(Some(local_entry(&info))),
                    Err(e) if e.matches(gio::IOErrorEnum::NotFound) => Ok(None),
                    Err(e) => Err(err(e)),
                }
            }
            Location::Remote(c) => match c.lstat(path).await {
                Ok(attrs) => Ok(Some(remote_entry(name, &attrs, None))),
                Err(e) if e.is_not_found() => Ok(None),
                Err(e) => Err(err(e)),
            },
        }
    }

    pub async fn mkdir(&self, path: &[u8]) -> Result<()> {
        match self {
            Location::Local => local_file(path)
                .make_directory_future(glib::Priority::DEFAULT)
                .await
                .map_err(err),
            Location::Remote(c) => c.mkdir(path).await.map_err(err),
        }
    }

    /// Dizin yoksa oluşturur.
    async fn ensure_dir(&self, path: &[u8]) -> Result<()> {
        match self.lookup(path).await? {
            Some(e) if e.is_real_dir() => Ok(()),
            Some(_) => Err(format!(
                "“{}” bir dosya; dizin oluşturulamadı",
                sftp::display_name(path)
            )),
            None => self.mkdir(path).await,
        }
    }

    /// İzinleri değiştirir: `old`un yalnızca `0o777` kısmı `new` olur
    /// (`domain::permissions::apply`). Bağlantı izlenmez (yerelde); arayüz
    /// bağlantılarda bu işlemi sunmaz.
    pub async fn set_permissions(&self, path: &[u8], old: u32, new: u32) -> Result<()> {
        let mode = domain::permissions::apply(old, new);
        match self {
            Location::Local => local_file(path)
                .set_attribute_uint32(
                    "unix::mode",
                    mode,
                    gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                    gio::Cancellable::NONE,
                )
                .map_err(err),
            Location::Remote(c) => c.chmod(path, mode).await.map_err(err),
        }
    }

    pub async fn rename(&self, from: &[u8], to: &[u8]) -> Result<()> {
        if self.lookup(to).await?.is_some() {
            return Err("Bu adla bir öğe zaten var".into());
        }
        match self {
            Location::Local => local_file(from)
                .move_(
                    &local_file(to),
                    gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
                    gio::Cancellable::NONE,
                    None,
                )
                .map_err(err),
            Location::Remote(c) => c.rename(from, to).await.map_err(err),
        }
    }

    /// Siler; dizinse içindekilerle birlikte. Bağlantı izlenmez (yalnızca
    /// bağlantının kendisi silinir).
    pub async fn delete(&self, path: &[u8]) -> Result<()> {
        let Some(entry) = self.lookup(path).await? else {
            return Ok(());
        };
        let mut dirs = Vec::new();
        let mut stack = vec![(path.to_vec(), entry.is_real_dir(), 0usize)];
        while let Some((p, is_dir, depth)) = stack.pop() {
            if !is_dir {
                self.remove_file(&p).await?;
                continue;
            }
            if depth > MAX_DEPTH {
                return Err("Dizin çok derin".into());
            }
            for child in self.list(&p).await? {
                let link_or_file = !child.is_real_dir();
                // Uzakta listedeki tür bağlantı izlenerek gelir; dizine
                // bağlantı da dosya gibi silinir.
                stack.push((sftp::join(&p, &child.name), !link_or_file, depth + 1));
            }
            dirs.push(p);
        }
        for dir in dirs.iter().rev() {
            match self {
                Location::Local => local_file(dir)
                    .delete_future(glib::Priority::DEFAULT)
                    .await
                    .map_err(err)?,
                Location::Remote(c) => c.rmdir(dir).await.map_err(err)?,
            }
        }
        Ok(())
    }

    /// Değiştirilme zamanını ayarlar; bağlantı izlenmez (yerelde).
    async fn set_mtime(&self, path: &[u8], mtime: i64) -> Result<()> {
        match self {
            Location::Local => {
                let file = local_file(path);
                let flags = gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS;
                let secs = u64::try_from(mtime).map_err(|_| "Geçersiz zaman".to_string())?;
                file.set_attribute_uint64("time::modified", secs, flags, gio::Cancellable::NONE)
                    .map_err(err)?;
                file.set_attribute_uint32("time::modified-usec", 0, flags, gio::Cancellable::NONE)
                    .map_err(err)
            }
            Location::Remote(c) => {
                let secs = u32::try_from(mtime).map_err(|_| "Geçersiz zaman".to_string())?;
                c.set_mtime(path, secs).await.map_err(err)
            }
        }
    }

    async fn remove_file(&self, path: &[u8]) -> Result<()> {
        match self {
            Location::Local => local_file(path)
                .delete_future(glib::Priority::DEFAULT)
                .await
                .map_err(err),
            Location::Remote(c) => c.remove(path).await.map_err(err),
        }
    }

    async fn reader(&self, path: &[u8]) -> Result<Reader> {
        match self {
            Location::Local => {
                let stream = local_file(path)
                    .read_future(glib::Priority::DEFAULT)
                    .await
                    .map_err(err)?;
                Ok(Reader::Local(stream.upcast()))
            }
            Location::Remote(c) => {
                let handle = c
                    .open(path, OpenMode::Read, Attrs::default())
                    .await
                    .map_err(err)?;
                Ok(Reader::Remote {
                    client: c.clone(),
                    handle,
                    next: 0,
                    queue: VecDeque::new(),
                    eof: false,
                })
            }
        }
    }

    async fn writer(&self, path: &[u8], mode: u32) -> Result<Writer> {
        match self {
            Location::Local => {
                let target = local_path(path);
                let name = target
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let part = target.with_file_name(format!(".{name}{PART_SUFFIX}"));
                let file = gio::File::for_path(&part);
                let stream = file
                    .replace_future(
                        None,
                        false,
                        gio::FileCreateFlags::PRIVATE,
                        glib::Priority::DEFAULT,
                    )
                    .await
                    .map_err(err)?;
                Ok(Writer::Local {
                    stream: stream.upcast(),
                    part,
                    target,
                    mode,
                })
            }
            Location::Remote(c) => {
                let handle = c
                    .open(path, OpenMode::WriteTruncate, Attrs::with_mode(mode))
                    .await
                    .map_err(err)?;
                Ok(Writer::Remote {
                    client: c.clone(),
                    path: path.to_vec(),
                    handle,
                    offset: 0,
                    inflight: VecDeque::new(),
                })
            }
        }
    }
}

enum Reader {
    Local(gio::InputStream),
    Remote {
        client: SftpClient,
        handle: Vec<u8>,
        /// Sıradaki isteğin konumu.
        next: u64,
        /// Gönderilmiş istekler: (konum, boy, cevap), konum sırasıyla.
        queue: VecDeque<(u64, u32, Reply)>,
        eof: bool,
    },
}

impl Reader {
    /// Sıradaki parça; dosya bittiyse `None`.
    async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        match self {
            Reader::Local(stream) => {
                let bytes = stream
                    .read_bytes_future(CHUNK as usize * 4, glib::Priority::DEFAULT)
                    .await
                    .map_err(err)?;
                Ok((!bytes.is_empty()).then(|| bytes.to_vec()))
            }
            Reader::Remote {
                client,
                handle,
                next,
                queue,
                eof,
            } => {
                if *eof {
                    return Ok(None);
                }
                while queue.len() < WINDOW {
                    queue.push_back((*next, CHUNK, client.read(handle, *next, CHUNK)));
                    *next += u64::from(CHUNK);
                }
                let Some((offset, len, reply)) = queue.pop_front() else {
                    return Ok(None);
                };
                let data = expect_data(reply.get().await.map_err(err)?).map_err(err)?;
                match data {
                    Some(d) if !d.is_empty() => {
                        let got = u32::try_from(d.len()).unwrap_or(u32::MAX);
                        if got > len {
                            return Err("Sunucu istenenden fazla veri gönderdi".into());
                        }
                        // Kısa okuma: eksik kalan kısım hemen istenir ve
                        // sıranın başına konur.
                        if got < len {
                            let rest = offset + u64::from(got);
                            queue.push_front((
                                rest,
                                len - got,
                                client.read(handle, rest, len - got),
                            ));
                        }
                        Ok(Some(d))
                    }
                    _ => {
                        *eof = true;
                        queue.clear();
                        Ok(None)
                    }
                }
            }
        }
    }

    async fn close(self) {
        match self {
            Reader::Local(stream) => {
                let _ = stream.close_future(glib::Priority::DEFAULT).await;
            }
            Reader::Remote {
                client,
                handle,
                queue,
                ..
            } => {
                // Yoldaki cevaplar beklenir ki tutamaç kapanmadan önce bitsin.
                for (_, _, reply) in queue {
                    let _ = reply.get().await;
                }
                let _ = client.close_handle(&handle).await;
            }
        }
    }
}

enum Writer {
    Local {
        stream: gio::OutputStream,
        part: PathBuf,
        target: PathBuf,
        mode: u32,
    },
    Remote {
        client: SftpClient,
        path: Vec<u8>,
        handle: Vec<u8>,
        offset: u64,
        inflight: VecDeque<Reply>,
    },
}

impl Writer {
    async fn write(&mut self, data: Vec<u8>) -> Result<()> {
        match self {
            Writer::Local { stream, .. } => stream
                .write_all_future(data, glib::Priority::DEFAULT)
                .await
                .map(|_| ())
                .map_err(|(_, e)| err(e)),
            Writer::Remote {
                client,
                handle,
                offset,
                inflight,
                ..
            } => {
                for piece in data.chunks(CHUNK as usize) {
                    if inflight.len() >= WINDOW
                        && let Some(reply) = inflight.pop_front()
                    {
                        expect_status(reply.get().await.map_err(err)?).map_err(err)?;
                    }
                    inflight.push_back(client.write(handle, *offset, piece.to_vec()));
                    *offset += piece.len() as u64;
                }
                Ok(())
            }
        }
    }

    async fn finish(self) -> Result<()> {
        match self {
            Writer::Local {
                stream,
                part,
                target,
                mode,
            } => {
                stream
                    .close_future(glib::Priority::DEFAULT)
                    .await
                    .map_err(err)?;
                let part = gio::File::for_path(&part);
                // Yazma izni olmayan dosya da kopyalanabilsin; özel bitler yok.
                let _ = part.set_attribute_uint32(
                    "unix::mode",
                    (mode & 0o777) | 0o600,
                    gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                    gio::Cancellable::NONE,
                );
                part.move_(
                    &gio::File::for_path(&target),
                    gio::FileCopyFlags::OVERWRITE | gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
                    gio::Cancellable::NONE,
                    None,
                )
                .map_err(err)
            }
            Writer::Remote {
                client,
                handle,
                inflight,
                ..
            } => {
                let mut result = Ok(());
                for reply in inflight {
                    let r = reply
                        .get()
                        .await
                        .map_err(err)
                        .and_then(|r| expect_status(r).map_err(err));
                    if result.is_ok() {
                        result = r;
                    }
                }
                let closed = client.close_handle(&handle).await.map_err(err);
                result.and(closed)
            }
        }
    }

    /// Yarıda kalan aktarım: yarım dosya silinir.
    async fn abort(self) {
        match self {
            Writer::Local { stream, part, .. } => {
                let _ = stream.close_future(glib::Priority::DEFAULT).await;
                let _ = gio::File::for_path(&part)
                    .delete_future(glib::Priority::DEFAULT)
                    .await;
            }
            Writer::Remote {
                client,
                path,
                handle,
                inflight,
                ..
            } => {
                for reply in inflight {
                    let _ = reply.get().await;
                }
                let _ = client.close_handle(&handle).await;
                let _ = client.remove(&path).await;
            }
        }
    }
}

// --- Aktarım planı ---

/// Aktarımın adımları; dizinler önce oluşturulur.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Mkdir {
        to: Vec<u8>,
        mtime: Option<i64>,
    },
    Copy {
        from: Vec<u8>,
        to: Vec<u8>,
        size: u64,
        mode: u32,
        mtime: Option<i64>,
    },
}

#[derive(Debug, Default)]
struct Plan {
    steps: Vec<Step>,
    total: u64,
    /// Atlanan öğeler (güvensiz ad, bağlantılı dizin, özel dosya).
    skipped: usize,
}

async fn make_plan(
    src: &Location,
    src_dir: &[u8],
    items: &[Entry],
    dst_dir: &[u8],
) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut stack: Vec<(Vec<u8>, Vec<u8>, Entry, usize)> = items
        .iter()
        .rev()
        .map(|e| (src_dir.to_vec(), dst_dir.to_vec(), e.clone(), 0))
        .collect();
    while let Some((from_dir, to_dir, entry, depth)) = stack.pop() {
        if plan.steps.len() > MAX_STEPS {
            return Err("Çok fazla öğe".into());
        }
        let Some(name) = sftp::safe_local_name(&entry.name) else {
            plan.skipped += 1;
            continue;
        };
        let from = sftp::join(&from_dir, &entry.name);
        let to = sftp::join(&to_dir, name.as_bytes());
        match entry.kind {
            EntryKind::Dir if !entry.link && depth < MAX_DEPTH => {
                plan.steps.push(Step::Mkdir {
                    to: to.clone(),
                    mtime: entry.mtime,
                });
                let mut children = src.list(&from).await?;
                children.sort_by(|a, b| a.name.cmp(&b.name));
                for child in children.into_iter().rev() {
                    stack.push((from.clone(), to.clone(), child, depth + 1));
                }
            }
            EntryKind::File => {
                plan.total += entry.size;
                plan.steps.push(Step::Copy {
                    from,
                    to,
                    size: entry.size,
                    mode: entry.mode.unwrap_or(0o644),
                    mtime: entry.mtime,
                });
            }
            _ => plan.skipped += 1,
        }
    }
    Ok(plan)
}

// --- Liste öğesi (dosya panelindeki satır) ---

mod entry_imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct EntryObject {
        pub entry: std::cell::OnceCell<Entry>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EntryObject {
        const NAME: &'static str = "SshAlperenEntryObject";
        type Type = super::EntryObject;
    }

    impl ObjectImpl for EntryObject {}
}

glib::wrapper! {
    /// Dosya panelinin liste modelindeki bir öğe.
    pub struct EntryObject(ObjectSubclass<entry_imp::EntryObject>);
}

impl EntryObject {
    pub fn new(entry: Entry) -> Self {
        let obj: Self = glib::Object::new();
        let _ = obj.imp().entry.set(entry);
        obj
    }

    pub fn entry(&self) -> &Entry {
        self.imp().entry.get().expect("new() öğeyi ayarlar")
    }
}

// --- Aktarım nesnesi (arayüzdeki liste) ---

/// Aktarımın yönü (simge için).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    /// Yerelden sunucuya.
    Upload,
    /// Sunucudan yerele.
    Download,
    /// Yerelden yerele ya da sunucudan sunucuya.
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransferState {
    #[default]
    Running,
    Done,
    Failed,
    Cancelled,
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct Transfer {
        pub title: RefCell<String>,
        pub detail: RefCell<String>,
        pub status: RefCell<String>,
        pub fraction: Cell<f64>,
        pub state: Cell<TransferState>,
        pub cancel: Cell<bool>,
        pub direction: Cell<Direction>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Transfer {
        const NAME: &'static str = "SshAlperenTransfer";
        type Type = super::Transfer;
    }

    impl ObjectImpl for Transfer {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            // İlerleme ya da durum değişti.
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }
}

glib::wrapper! {
    /// Bir aktarım: başlık, ilerleme, durum. İptal edilebilir.
    pub struct Transfer(ObjectSubclass<imp::Transfer>);
}

impl Transfer {
    pub fn title(&self) -> String {
        self.imp().title.borrow().clone()
    }

    /// "kaynak → hedef".
    pub fn detail(&self) -> String {
        self.imp().detail.borrow().clone()
    }

    pub fn status(&self) -> String {
        self.imp().status.borrow().clone()
    }

    pub fn fraction(&self) -> f64 {
        self.imp().fraction.get()
    }

    pub fn state(&self) -> TransferState {
        self.imp().state.get()
    }

    pub fn direction(&self) -> Direction {
        self.imp().direction.get()
    }

    /// Ekran görüntüsü için (`devtools`) sabit durumlu örnek aktarım.
    pub fn sample(
        title: &str,
        detail: &str,
        direction: Direction,
        state: TransferState,
        fraction: f64,
        status: &str,
    ) -> Self {
        let transfer: Self = glib::Object::new();
        let imp = transfer.imp();
        imp.title.replace(title.into());
        imp.detail.replace(detail.into());
        imp.direction.set(direction);
        imp.status.replace(status.into());
        imp.fraction.set(fraction);
        imp.state.set(state);
        transfer
    }

    pub fn cancel(&self) {
        self.imp().cancel.set(true);
    }

    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("changed", false, move |args| {
            if let Some(obj) = args.first().and_then(|a| a.get::<Self>().ok()) {
                f(&obj);
            }
            None
        })
    }

    fn update(&self, status: String, fraction: f64, state: TransferState) {
        let imp = self.imp();
        imp.status.replace(status);
        imp.fraction.set(fraction.clamp(0.0, 1.0));
        imp.state.set(state);
        self.emit_by_name::<()>("changed", &[]);
    }

    /// Aktarımı başlatır. `items`: kaynak dizindeki seçili öğeler; hedef
    /// dizinde aynı adla oluşturulur (varsa üzerine yazılır). Bitince
    /// `done` çağrılır.
    pub fn start(
        src: Location,
        src_dir: Vec<u8>,
        items: Vec<Entry>,
        dst: Location,
        dst_dir: Vec<u8>,
        labels: (String, String),
        done: impl FnOnce(&Transfer) + 'static,
    ) -> Self {
        let transfer: Self = glib::Object::new();
        let imp = transfer.imp();
        let title = match items.as_slice() {
            [one] => one.display_name(),
            many => format!("{} öğe", many.len()),
        };
        imp.title.replace(title);
        imp.detail.replace(format!("{} → {}", labels.0, labels.1));
        imp.direction.set(match (src.is_local(), dst.is_local()) {
            (true, false) => Direction::Upload,
            (false, true) => Direction::Download,
            _ => Direction::Other,
        });
        imp.status.replace("Hazırlanıyor…".into());
        glib::spawn_future_local(glib::clone!(
            #[strong]
            transfer,
            async move {
                transfer.run(&src, &src_dir, &items, &dst, &dst_dir).await;
                done(&transfer);
            }
        ));
        transfer
    }

    async fn run(
        &self,
        src: &Location,
        src_dir: &[u8],
        items: &[Entry],
        dst: &Location,
        dst_dir: &[u8],
    ) {
        let plan = match make_plan(src, src_dir, items, dst_dir).await {
            Ok(p) => p,
            Err(e) => {
                return self.update(
                    format!("Aktarım başarısız: {e}"),
                    0.0,
                    TransferState::Failed,
                );
            }
        };
        let mut done_bytes = 0u64;
        let mut last_update = 0i64;
        let total = plan.total.max(1);
        for step in &plan.steps {
            if self.imp().cancel.get() {
                return self.update(
                    "İptal edildi".into(),
                    self.fraction(),
                    TransferState::Cancelled,
                );
            }
            let result = match step {
                Step::Mkdir { to, .. } => dst.ensure_dir(to).await,
                Step::Copy {
                    from,
                    to,
                    size: _,
                    mode,
                    mtime,
                } => {
                    let progress = |n: u64| {
                        done_bytes += n;
                        let now = glib::monotonic_time();
                        if now - last_update > 150_000 {
                            last_update = now;
                            let fraction = done_bytes as f64 / total as f64;
                            self.update(
                                format!(
                                    "%{} · {} / {}",
                                    (fraction * 100.0).floor() as u64,
                                    glib::format_size(done_bytes),
                                    glib::format_size(plan.total),
                                ),
                                fraction,
                                TransferState::Running,
                            );
                        }
                    };
                    let copied =
                        copy_file(src, from, dst, to, *mode, progress, &self.imp().cancel).await;
                    if copied.is_ok()
                        && let Some(t) = mtime
                    {
                        keep_mtime(dst, to, *t).await;
                    }
                    copied
                }
            };
            if let Err(e) = result {
                if self.imp().cancel.get() {
                    return self.update(
                        "İptal edildi".into(),
                        self.fraction(),
                        TransferState::Cancelled,
                    );
                }
                return self.update(
                    format!("Aktarım başarısız: {e}"),
                    self.fraction(),
                    TransferState::Failed,
                );
            }
        }
        // Klasörlerin zamanı en son, içten dışa: içine yazmak zamanı değiştirir.
        for step in plan.steps.iter().rev() {
            if let Step::Mkdir { to, mtime: Some(t) } = step {
                keep_mtime(dst, to, *t).await;
            }
        }
        let mut status = "Bitti".to_string();
        if plan.skipped > 0 {
            status.push_str(&format!(" · {} öğe atlandı", plan.skipped));
        }
        self.update(status, 1.0, TransferState::Done);
    }
}

/// Zaman korunamazsa (sunucu izin vermedi) aktarım yine başarılıdır.
async fn keep_mtime(dst: &Location, path: &[u8], mtime: i64) {
    if let Err(e) = dst.set_mtime(path, mtime).await {
        tracing::debug!("değiştirilme zamanı korunamadı: {e}");
    }
}

pub(super) async fn copy_file(
    src: &Location,
    from: &[u8],
    dst: &Location,
    to: &[u8],
    mode: u32,
    mut progress: impl FnMut(u64),
    cancel: &Cell<bool>,
) -> Result<()> {
    let mut reader = src.reader(from).await?;
    let mut writer = match dst.writer(to, mode).await {
        Ok(w) => w,
        Err(e) => {
            reader.close().await;
            return Err(e);
        }
    };
    let result: Result<()> = async {
        while let Some(chunk) = reader.next().await? {
            if cancel.get() {
                return Err("İptal edildi".into());
            }
            let n = chunk.len() as u64;
            writer.write(chunk).await?;
            progress(n);
        }
        Ok(())
    }
    .await;
    reader.close().await;
    match result {
        Ok(()) => writer.finish().await,
        Err(e) => {
            writer.abort().await;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Her test kendi ana bağlamında koşar: arka plandaki okuma görevleri
    /// başka testin iş parçacığına kalmasın.
    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| ctx.block_on(f))
            .expect("ana bağlam alınamadı")
    }

    fn bytes(p: &std::path::Path) -> Vec<u8> {
        p.as_os_str().as_bytes().to_vec()
    }

    async fn wait(transfer: &Transfer) {
        while transfer.state() == TransferState::Running {
            glib::timeout_future(std::time::Duration::from_millis(5)).await;
        }
    }

    /// İzinler yerelde ve (sftp-server varsa) uzakta değişir; setuid gibi
    /// özel bitler korunur.
    #[test]
    fn sets_permissions_and_keeps_special_bits() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("geçici dizin");
        let mode =
            |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o7777;
        let file = dir.path().join("betik.sh");
        std::fs::write(&file, b"#!/bin/sh").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o1644)).unwrap();
        let server = "/usr/lib/openssh/sftp-server";
        block_on(async {
            let local = Location::Local;
            let entry = local.lookup(&bytes(&file)).await.unwrap().unwrap();
            assert_eq!(entry.mode, Some(0o1644));
            local
                .set_permissions(&bytes(&file), entry.mode.unwrap(), 0o755)
                .await
                .unwrap();
            assert_eq!(mode(&file), 0o1755);
            if std::path::Path::new(server).exists() {
                let cmd = domain::session::test_command(&[server]);
                let client = SftpClient::connect(&cmd, &[], Vec::new()).await.unwrap();
                let remote = Location::Remote(client);
                let entry = remote.lookup(&bytes(&file)).await.unwrap().unwrap();
                remote
                    .set_permissions(&bytes(&file), entry.mode.unwrap(), 0o600)
                    .await
                    .unwrap();
                assert_eq!(mode(&file), 0o1600);
            }
        });
    }

    /// Bir dizin ağacı yerel ve (sftp-server varsa) uzak yoldan kopyalanır.
    #[test]
    fn copies_tree_both_ways() {
        let src = tempfile::tempdir().expect("geçici dizin");
        let dst = tempfile::tempdir().expect("geçici dizin");
        std::fs::create_dir(src.path().join("proje")).unwrap();
        std::fs::create_dir(src.path().join("proje/alt")).unwrap();
        let big: Vec<u8> = (0..300_001u32).map(|i| (i * 7 % 256) as u8).collect();
        std::fs::write(src.path().join("proje/alt/buyuk.bin"), &big).unwrap();
        std::fs::write(src.path().join("proje/kucuk.txt"), b"merhaba").unwrap();
        std::os::unix::fs::symlink("/", src.path().join("proje/kok")).unwrap();
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        let set_old = |p: &std::path::Path| {
            std::fs::File::open(p).unwrap().set_modified(old).unwrap();
        };
        set_old(&src.path().join("proje/alt/buyuk.bin"));
        set_old(&src.path().join("proje/alt"));
        let mtime = |p: std::path::PathBuf| std::fs::metadata(p).unwrap().modified().unwrap();

        let remote = std::path::Path::new("/usr/lib/openssh/sftp-server").exists();
        block_on(async {
            let local = Location::Local;
            let entries = local.list(&bytes(src.path())).await.unwrap();
            assert_eq!(entries.len(), 1);
            // Yerelden yerele.
            let t = Transfer::start(
                local.clone(),
                bytes(src.path()),
                entries.clone(),
                local.clone(),
                bytes(dst.path()),
                ("a".into(), "b".into()),
                |_| {},
            );
            wait(&t).await;
            assert_eq!(t.state(), TransferState::Done, "{}", t.status());
            assert!(t.status().contains("1 öğe atlandı"), "{}", t.status());
            assert_eq!(
                std::fs::read(dst.path().join("proje/alt/buyuk.bin")).unwrap(),
                big
            );
            assert!(!dst.path().join("proje/kok").exists());
            assert_eq!(mtime(dst.path().join("proje/alt/buyuk.bin")), old);
            assert_eq!(mtime(dst.path().join("proje/alt")), old);

            if !remote {
                return;
            }
            let cmd = domain::session::test_command(&["/usr/lib/openssh/sftp-server"]);
            let client = SftpClient::connect(&cmd, &[], Vec::new()).await.unwrap();
            let remote = Location::Remote(client);
            // Yerelden "uzağa" (aynı makinedeki sftp-server) ve geri.
            let up = tempfile::tempdir().expect("geçici dizin");
            let t = Transfer::start(
                local.clone(),
                bytes(src.path()),
                entries,
                remote.clone(),
                bytes(up.path()),
                ("a".into(), "b".into()),
                |_| {},
            );
            wait(&t).await;
            assert_eq!(t.state(), TransferState::Done, "{}", t.status());
            assert_eq!(
                std::fs::read(up.path().join("proje/alt/buyuk.bin")).unwrap(),
                big
            );

            let listed = remote.list(&bytes(up.path())).await.unwrap();
            let down = tempfile::tempdir().expect("geçici dizin");
            let t = Transfer::start(
                remote.clone(),
                bytes(up.path()),
                listed,
                local.clone(),
                bytes(down.path()),
                ("a".into(), "b".into()),
                |_| {},
            );
            wait(&t).await;
            assert_eq!(t.state(), TransferState::Done, "{}", t.status());
            assert_eq!(
                std::fs::read(down.path().join("proje/alt/buyuk.bin")).unwrap(),
                big
            );
            assert_eq!(
                std::fs::read(down.path().join("proje/kucuk.txt")).unwrap(),
                b"merhaba"
            );
            assert_eq!(mtime(up.path().join("proje/alt/buyuk.bin")), old);
            assert_eq!(mtime(down.path().join("proje/alt/buyuk.bin")), old);
            assert_eq!(mtime(down.path().join("proje/alt")), old);
            // Yarım dosya kalmadı.
            let leftovers: Vec<_> = std::fs::read_dir(down.path().join("proje"))
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(PART_SUFFIX))
                .collect();
            assert!(leftovers.is_empty());

            remote
                .delete(&sftp::join(&bytes(up.path()), b"proje"))
                .await
                .unwrap();
            assert!(remote.list(&bytes(up.path())).await.unwrap().is_empty());
        });
    }
}
