//! SFTP istemcisi (ADR 0011). Taşıma OpenSSH'dir: `ssh … -s -- host sftp`
//! süreci (`domain::SessionSpec::sftp_command`) başlatılır, SFTP v3 paketleri
//! (`domain::sftp`) onun stdin/stdout'undan gider. Kimlik doğrulama, host
//! anahtarı denetimi ve şifreleme ssh'nindir; parolalar askpass köprüsünden
//! verilir (ADR 0008).
//!
//! Her şey ana döngüde çalışır: bir okuma görevi gelen paketleri istek
//! kimliğine göre bekleyen cevaba dağıtır, bir yazma kuyruğu istekleri
//! sırayla gönderir. İstekler hemen gönderilir ve [`Reply`] döner; böylece
//! okuma/yazma istekleri art arda gönderilip (pipelining) cevapları sırayla
//! beklenebilir.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::fmt;
use std::rc::{Rc, Weak};

use domain::CommandLine;
use domain::sftp::{self, Attrs, NameEntry, OpenMode, PacketBuffer, Request, Response, StatusCode};
use futures_channel::oneshot;
use gtk::gio::prelude::*;
use gtk::{gio, glib};

/// ssh'nin hata çıktısından tutulan en çok bayt (hata mesajı için).
const STDERR_TAIL: usize = 4096;

/// SFTP işleminin hatası.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpError {
    /// Sunucu isteği reddetti.
    Status(StatusCode, String),
    /// Bağlantı yok ya da koptu; ssh'nin son hata satırı.
    Closed(String),
    Protocol(String),
}

impl SftpError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, SftpError::Status(StatusCode::NoSuchFile, _))
    }
}

impl fmt::Display for SftpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SftpError::Status(code, msg) => {
                let text = match code {
                    StatusCode::NoSuchFile => "Dosya ya da dizin yok",
                    StatusCode::PermissionDenied => "İzin yok",
                    StatusCode::Eof => "Dosya sonu",
                    _ => "Sunucu işlemi yapamadı",
                };
                if msg.is_empty() || matches!(code, StatusCode::NoSuchFile) {
                    write!(f, "{text}")
                } else {
                    write!(f, "{text}: {msg}")
                }
            }
            SftpError::Closed(msg) if msg.is_empty() => write!(f, "Bağlantı kapandı"),
            SftpError::Closed(msg) => write!(f, "{msg}"),
            SftpError::Protocol(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for SftpError {}

type Result<T> = std::result::Result<T, SftpError>;
type Waiter = oneshot::Sender<Result<Response>>;
type ClosedHandler = Box<dyn Fn(&SftpError)>;

/// Gönderilmiş bir isteğin cevabı.
#[derive(Debug)]
pub struct Reply(oneshot::Receiver<Result<Response>>);

impl Reply {
    pub async fn get(self) -> Result<Response> {
        self.0
            .await
            .unwrap_or_else(|_| Err(SftpError::Closed(String::new())))
    }
}

struct Inner {
    process: gio::Subprocess,
    stdin: gio::OutputStream,
    next_id: Cell<u32>,
    pending: RefCell<HashMap<u32, Waiter>>,
    version: RefCell<Option<oneshot::Sender<Result<u32>>>>,
    queue: RefCell<VecDeque<Vec<u8>>>,
    writing: Cell<bool>,
    closed: RefCell<Option<SftpError>>,
    stderr: RefCell<Vec<u8>>,
    /// Bağlantı bitince çalışacaklar (askpass kaydı, geçici anahtar).
    cleanups: RefCell<Vec<Box<dyn FnOnce()>>>,
    on_closed: RefCell<Vec<ClosedHandler>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.process.force_exit();
        for cleanup in self.cleanups.take() {
            cleanup();
        }
    }
}

impl Inner {
    /// Bağlantı bitti: bekleyen her istek hatayla döner.
    fn fail(&self, error: SftpError) {
        if self.closed.borrow().is_some() {
            return;
        }
        let error = match error {
            SftpError::Closed(msg) if msg.is_empty() => SftpError::Closed(self.ssh_error()),
            e => e,
        };
        self.closed.replace(Some(error.clone()));
        if let Some(tx) = self.version.take() {
            let _ = tx.send(Err(error.clone()));
        }
        for (_, tx) in self.pending.take() {
            let _ = tx.send(Err(error.clone()));
        }
        self.queue.borrow_mut().clear();
        self.process.force_exit();
        for f in self.on_closed.borrow().iter() {
            f(&error);
        }
    }

    /// ssh'nin son anlamlı hata satırı (ör. "Permission denied (publickey)").
    fn ssh_error(&self) -> String {
        let text = String::from_utf8_lossy(&self.stderr.borrow()).to_string();
        let line = text
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty() && !l.starts_with("**") && !l.starts_with("Warning"))
            .unwrap_or("");
        sftp::display_name(line.as_bytes())
    }

    fn dispatch(&self, packet: &[u8]) -> Result<()> {
        let response = Response::decode(packet).map_err(|e| SftpError::Protocol(e.to_string()))?;
        if let Response::Version(v) = response {
            if let Some(tx) = self.version.take() {
                let _ = tx.send(Ok(v));
            }
            return Ok(());
        }
        let Some(id) = response.id() else {
            return Ok(());
        };
        if let Some(tx) = self.pending.borrow_mut().remove(&id) {
            let _ = tx.send(Ok(response));
        }
        Ok(())
    }
}

/// Bir sunucuya açık SFTP bağlantısı. Kopyalar aynı bağlantıyı paylaşır;
/// son kopya bırakılınca ssh süreci kapanır.
#[derive(Clone)]
pub struct SftpClient(Rc<Inner>);

impl fmt::Debug for SftpClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SftpClient")
            .field("closed", &self.0.closed.borrow().is_some())
            .finish_non_exhaustive()
    }
}

impl PartialEq for SftpClient {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl SftpClient {
    /// ssh'yi başlatır ve SFTP oturumunu açar. `env`: askpass ortamı;
    /// `cleanups`: bağlantı bitince (ya da kurulamazsa) çalışır.
    pub async fn connect(
        command: &CommandLine,
        env: &[String],
        cleanups: Vec<Box<dyn FnOnce()>>,
    ) -> Result<Self> {
        let launcher = gio::SubprocessLauncher::new(
            gio::SubprocessFlags::STDIN_PIPE
                | gio::SubprocessFlags::STDOUT_PIPE
                | gio::SubprocessFlags::STDERR_PIPE,
        );
        for pair in env {
            if let Some((k, v)) = pair.split_once('=') {
                launcher.setenv(k, v, true);
            }
        }
        let argv: Vec<&OsStr> = command.argv().iter().map(OsStr::new).collect();
        let process = match launcher.spawn(&argv) {
            Ok(p) => p,
            Err(e) => {
                for cleanup in cleanups {
                    cleanup();
                }
                return Err(SftpError::Closed(format!("ssh başlatılamadı: {e}")));
            }
        };
        let (Some(stdin), Some(stdout), Some(stderr)) = (
            process.stdin_pipe(),
            process.stdout_pipe(),
            process.stderr_pipe(),
        ) else {
            process.force_exit();
            for cleanup in cleanups {
                cleanup();
            }
            return Err(SftpError::Closed("ssh başlatılamadı".into()));
        };
        let (tx, rx) = oneshot::channel();
        let inner = Rc::new(Inner {
            process,
            stdin,
            next_id: Cell::new(1),
            pending: RefCell::default(),
            version: RefCell::new(Some(tx)),
            queue: RefCell::default(),
            writing: Cell::new(false),
            closed: RefCell::default(),
            stderr: RefCell::default(),
            cleanups: RefCell::new(cleanups),
            on_closed: RefCell::default(),
        });
        spawn_stderr_reader(Rc::downgrade(&inner), stderr);
        spawn_reader(Rc::downgrade(&inner), stdout);
        let client = Self(inner);
        client.enqueue(sftp::encode_init());
        let version = rx
            .await
            .unwrap_or_else(|_| Err(SftpError::Closed(String::new())))?;
        if version < 3 {
            return Err(SftpError::Protocol(format!(
                "Sunucunun SFTP sürümü desteklenmiyor ({version})"
            )));
        }
        Ok(client)
    }

    /// Bağlantı koptuğunda çağrılır (yalnızca bir kez).
    pub fn connect_closed(&self, f: impl Fn(&SftpError) + 'static) {
        self.0.on_closed.borrow_mut().push(Box::new(f));
    }

    pub fn is_closed(&self) -> bool {
        self.0.closed.borrow().is_some()
    }

    /// Bağlantıyı kapatır; bekleyen istekler hatayla döner.
    pub fn disconnect(&self) {
        self.0.fail(SftpError::Closed("Bağlantı kapatıldı".into()));
    }

    fn enqueue(&self, packet: Vec<u8>) {
        self.0.queue.borrow_mut().push_back(packet);
        if self.0.writing.replace(true) {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        let stdin = self.0.stdin.clone();
        glib::spawn_future_local(async move {
            loop {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let Some(packet) = inner.queue.borrow_mut().pop_front() else {
                    inner.writing.set(false);
                    return;
                };
                drop(inner);
                if let Err((_, e)) = stdin
                    .write_all_future(packet, glib::Priority::DEFAULT)
                    .await
                {
                    if let Some(inner) = weak.upgrade() {
                        tracing::debug!("sftp yazılamadı: {e}");
                        inner.writing.set(false);
                        inner.fail(SftpError::Closed(String::new()));
                    }
                    return;
                }
            }
        });
    }

    /// İsteği gönderir; cevap [`Reply::get`] ile beklenir.
    pub fn send(&self, request: &Request) -> Reply {
        let (tx, rx) = oneshot::channel();
        if let Some(error) = self.0.closed.borrow().clone() {
            let _ = tx.send(Err(error));
            return Reply(rx);
        }
        let id = self.0.next_id.get();
        self.0.next_id.set(id.wrapping_add(1).max(1));
        self.0.pending.borrow_mut().insert(id, tx);
        self.enqueue(request.encode(id));
        Reply(rx)
    }

    async fn call(&self, request: &Request) -> Result<Response> {
        self.send(request).get().await
    }

    async fn status(&self, request: &Request) -> Result<()> {
        expect_status(self.call(request).await?)
    }

    /// Yolu sunucuda mutlak yola çevirir (`.`: ev dizini).
    pub async fn realpath(&self, path: &[u8]) -> Result<Vec<u8>> {
        match self.call(&Request::RealPath(path.to_vec())).await? {
            Response::Name { mut entries, .. } if !entries.is_empty() => {
                Ok(entries.swap_remove(0).name)
            }
            other => Err(unexpected(other)),
        }
    }

    /// Bağlantı izlenir: sembolik bağlantılar hedefin bilgisini verir.
    pub async fn stat(&self, path: &[u8]) -> Result<Attrs> {
        expect_attrs(self.call(&Request::Stat(path.to_vec())).await?)
    }

    pub fn stat_reply(&self, path: &[u8]) -> Reply {
        self.send(&Request::Stat(path.to_vec()))
    }

    /// Bağlantının kendisinin bilgisi.
    pub async fn lstat(&self, path: &[u8]) -> Result<Attrs> {
        expect_attrs(self.call(&Request::Lstat(path.to_vec())).await?)
    }

    /// Dizin içeriği (`.` ve `..` hariç). Öznitelikler bağlantıyı izlemez.
    pub async fn list(&self, dir: &[u8]) -> Result<Vec<NameEntry>> {
        let handle = expect_handle(self.call(&Request::OpenDir(dir.to_vec())).await?)?;
        let mut all = Vec::new();
        let result = loop {
            match self.call(&Request::ReadDir(handle.clone())).await {
                Ok(Response::Name { entries, .. }) => all.extend(
                    entries
                        .into_iter()
                        .filter(|e| e.name != b"." && e.name != b".."),
                ),
                Ok(Response::Status {
                    code: StatusCode::Eof,
                    ..
                }) => break Ok(all),
                Ok(other) => break Err(unexpected(other)),
                Err(e) => break Err(e),
            }
        };
        let _ = self.close_handle(&handle).await;
        result
    }

    pub async fn mkdir(&self, path: &[u8]) -> Result<()> {
        self.status(&Request::Mkdir(path.to_vec())).await
    }

    pub async fn rmdir(&self, path: &[u8]) -> Result<()> {
        self.status(&Request::Rmdir(path.to_vec())).await
    }

    pub async fn remove(&self, path: &[u8]) -> Result<()> {
        self.status(&Request::Remove(path.to_vec())).await
    }

    pub async fn rename(&self, from: &[u8], to: &[u8]) -> Result<()> {
        self.status(&Request::Rename {
            from: from.to_vec(),
            to: to.to_vec(),
        })
        .await
    }

    /// Değiştirilme zamanını ayarlar (erişim zamanı da aynı olur).
    pub async fn set_mtime(&self, path: &[u8], mtime: u32) -> Result<()> {
        self.status(&Request::SetStat {
            path: path.to_vec(),
            attrs: Attrs::with_mtime(mtime),
        })
        .await
    }

    /// chmod: `0o7777` bitleri (setuid vb. dahil) olduğu gibi gönderilir.
    pub async fn chmod(&self, path: &[u8], mode: u32) -> Result<()> {
        self.status(&Request::SetStat {
            path: path.to_vec(),
            attrs: Attrs::with_permissions(mode),
        })
        .await
    }

    /// İzinleri ayarlar (`0o777` dışındaki bitler atılır).
    pub async fn set_mode(&self, path: &[u8], mode: u32) -> Result<()> {
        self.status(&Request::SetStat {
            path: path.to_vec(),
            attrs: Attrs::with_mode(mode),
        })
        .await
    }

    pub async fn open(&self, path: &[u8], mode: OpenMode, attrs: Attrs) -> Result<Vec<u8>> {
        expect_handle(
            self.call(&Request::Open {
                path: path.to_vec(),
                mode,
                attrs,
            })
            .await?,
        )
    }

    pub fn read(&self, handle: &[u8], offset: u64, len: u32) -> Reply {
        self.send(&Request::Read {
            handle: handle.to_vec(),
            offset,
            len,
        })
    }

    pub fn write(&self, handle: &[u8], offset: u64, data: Vec<u8>) -> Reply {
        self.send(&Request::Write {
            handle: handle.to_vec(),
            offset,
            data,
        })
    }

    pub async fn close_handle(&self, handle: &[u8]) -> Result<()> {
        self.status(&Request::Close(handle.to_vec())).await
    }
}

/// `READ` cevabı: veri ya da dosya sonu (`None`).
pub fn expect_data(response: Response) -> Result<Option<Vec<u8>>> {
    match response {
        Response::Data { data, .. } => Ok(Some(data)),
        Response::Status {
            code: StatusCode::Eof,
            ..
        } => Ok(None),
        other => Err(unexpected(other)),
    }
}

pub fn expect_status(response: Response) -> Result<()> {
    match response {
        Response::Status {
            code: StatusCode::Ok,
            ..
        } => Ok(()),
        other => Err(unexpected(other)),
    }
}

pub fn expect_attrs(response: Response) -> Result<Attrs> {
    match response {
        Response::Attrs { attrs, .. } => Ok(attrs),
        other => Err(unexpected(other)),
    }
}

fn expect_handle(response: Response) -> Result<Vec<u8>> {
    match response {
        Response::Handle { handle, .. } => Ok(handle),
        other => Err(unexpected(other)),
    }
}

fn unexpected(response: Response) -> SftpError {
    match response {
        Response::Status { code, message, .. } => SftpError::Status(code, message),
        _ => SftpError::Protocol("Sunucudan beklenmeyen cevap".into()),
    }
}

fn spawn_reader(weak: Weak<Inner>, stdout: gio::InputStream) {
    glib::spawn_future_local(async move {
        let mut buffer = PacketBuffer::default();
        loop {
            let read = stdout
                .read_bytes_future(64 * 1024, glib::Priority::DEFAULT)
                .await;
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let bytes = match read {
                Ok(b) if !b.is_empty() => b,
                Ok(_) => return inner.fail(SftpError::Closed(String::new())),
                Err(e) => {
                    tracing::debug!("sftp okunamadı: {e}");
                    return inner.fail(SftpError::Closed(String::new()));
                }
            };
            buffer.push(&bytes);
            loop {
                match buffer.next_packet() {
                    Ok(Some(packet)) => {
                        if let Err(e) = inner.dispatch(&packet) {
                            return inner.fail(e);
                        }
                    }
                    Ok(None) => break,
                    Err(e) => return inner.fail(SftpError::Protocol(e.to_string())),
                }
            }
        }
    });
}

/// ssh'nin hata çıktısının sonunu tutar (bağlantı hatasını göstermek için).
fn spawn_stderr_reader(weak: Weak<Inner>, stderr: gio::InputStream) {
    glib::spawn_future_local(async move {
        loop {
            let read = stderr
                .read_bytes_future(4096, glib::Priority::DEFAULT)
                .await;
            let Some(inner) = weak.upgrade() else {
                return;
            };
            match read {
                Ok(b) if !b.is_empty() => {
                    let mut tail = inner.stderr.borrow_mut();
                    tail.extend_from_slice(&b);
                    if tail.len() > STDERR_TAIL {
                        let cut = tail.len() - STDERR_TAIL;
                        tail.drain(..cut);
                    }
                }
                _ => return,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    //! OpenSSH'nin `sftp-server`ı doğrudan çalıştırılarak (ssh olmadan)
    //! istemci gerçek bir sunucuyla denenir. Sunucu kurulu değilse atlanır.

    use super::*;

    const SERVER: &str = "/usr/lib/openssh/sftp-server";

    /// Her test kendi ana bağlamında koşar: arka plandaki okuma görevleri
    /// başka testin iş parçacığına kalmasın.
    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| ctx.block_on(f))
            .expect("ana bağlam alınamadı")
    }

    fn server() -> Option<CommandLine> {
        std::path::Path::new(SERVER)
            .exists()
            .then(|| domain::session::test_command(&[SERVER]))
    }

    #[test]
    fn talks_to_openssh_sftp_server() {
        let Some(cmd) = server() else {
            return;
        };
        let dir = tempfile::tempdir().expect("geçici dizin");
        let base = dir.path().as_os_str().as_encoded_bytes().to_vec();
        block_on(async {
            let client = SftpClient::connect(&cmd, &[], Vec::new()).await.unwrap();
            let sub = sftp::join(&base, b"alt");
            client.mkdir(&sub).await.unwrap();
            let file = sftp::join(&sub, b"veri.bin");
            let handle = client
                .open(&file, OpenMode::WriteTruncate, Attrs::with_mode(0o640))
                .await
                .unwrap();
            let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
            let mut replies = Vec::new();
            for (i, chunk) in data.chunks(sftp::CHUNK as usize).enumerate() {
                let offset = (i * sftp::CHUNK as usize) as u64;
                replies.push(client.write(&handle, offset, chunk.to_vec()));
            }
            for r in replies {
                expect_status(r.get().await.unwrap()).unwrap();
            }
            client.close_handle(&handle).await.unwrap();

            let attrs = client.stat(&file).await.unwrap();
            assert_eq!(attrs.size, Some(100_000));
            assert!(attrs.is_regular());

            let names = client.list(&sub).await.unwrap();
            assert_eq!(names.len(), 1);
            assert_eq!(names[0].name, b"veri.bin");

            let handle = client
                .open(&file, OpenMode::Read, Attrs::default())
                .await
                .unwrap();
            let mut back = Vec::new();
            loop {
                let reply = client.read(&handle, back.len() as u64, sftp::CHUNK);
                match expect_data(reply.get().await.unwrap()).unwrap() {
                    Some(d) => back.extend(d),
                    None => break,
                }
            }
            client.close_handle(&handle).await.unwrap();
            assert_eq!(back, data);

            let renamed = sftp::join(&sub, b"yeni.bin");
            client.rename(&file, &renamed).await.unwrap();
            let missing = client.stat(&file).await.unwrap_err();
            assert!(missing.is_not_found(), "{missing:?}");
            client.remove(&renamed).await.unwrap();
            client.rmdir(&sub).await.unwrap();
            assert!(client.realpath(b".").await.unwrap().starts_with(b"/"));

            client.disconnect();
            assert!(client.stat(&base).await.is_err());
        });
    }

    #[test]
    fn failed_start_reports_error() {
        block_on(async {
            let cmd = domain::session::test_command(&["/bin/false"]);
            let err = SftpClient::connect(&cmd, &[], Vec::new())
                .await
                .unwrap_err();
            assert!(matches!(err, SftpError::Closed(_)), "{err:?}");
        });
    }
}
