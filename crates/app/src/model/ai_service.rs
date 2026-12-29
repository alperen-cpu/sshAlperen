//! Yapay zekâ erişiminin uygulama tarafı (ADR 0029): köprünün bağlandığı
//! soket, süreli izinler, çalışan istekler ve işlem kaydı.
//!
//! Soket yalnızca ayar açıkken vardır. Her bağlantı tek istektir: bir satır
//! JSON okunur, cevap yazılıp kapatılır. Karşı taraf önce kapatırsa istek
//! iptal edilir (`gio::Cancellable`). Komutu sormak ve çalıştırmak pencerenin
//! verdiği işleve (`set_handler`) aittir; kurallar `domain::ai`dedir.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::time::Duration;

use domain::HostKey;
use domain::ai::{self, Decision, GrantTime, Grants, MAX_ACTIVE, MAX_REQUEST, Reply, Request};
use futures_channel::oneshot;
use gtk::gio::prelude::*;
use gtk::{gio, glib};

use super::{SettingsService, VaultService};

/// İsteği karşılayan işlev (pencere kurar).
pub type Handler = Rc<dyn Fn(Request, gio::Cancellable) -> Pin<Box<dyn Future<Output = Reply>>>>;

/// İstek satırının gelmesi için beklenen en uzun süre.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// Şeritte gösterilen durum.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Şu anda komut çalışan hostların adları.
    pub running: Vec<String>,
    /// Süreli izinler: host adı, kalan dakika.
    pub grants: Vec<(String, u64)>,
}

struct Inner {
    settings: SettingsService,
    vault: VaultService,
    service: RefCell<Option<(gio::SocketService, PathBuf)>>,
    handler: RefCell<Option<Handler>>,
    changed: RefCell<Vec<Rc<dyn Fn()>>>,
    grants: RefCell<Grants>,
    active: RefCell<Vec<(u64, gio::Cancellable)>>,
    running: RefCell<Vec<(u64, String)>>,
    next_id: Cell<u64>,
    /// İşlem kaydındaki son numara.
    log_id: Cell<u64>,
    /// Onay penceresi sırası: aynı anda tek pencere.
    asking: Cell<bool>,
    waiting: RefCell<Vec<oneshot::Sender<()>>>,
    /// Süreli izin varken kalan süreyi güncelleyen zamanlayıcı.
    ticking: Cell<bool>,
}

#[derive(Clone)]
pub struct AiService(Rc<Inner>);

impl std::fmt::Debug for AiService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiService")
            .field("listening", &self.0.service.borrow().is_some())
            .finish_non_exhaustive()
    }
}

/// Bırakılınca kapatma işlevini çalıştırır (istek yarıda kalsa da).
struct OnDrop<F: FnMut()>(F);

impl<F: FnMut()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl AiService {
    pub fn new(settings: &SettingsService, vault: &VaultService) -> Self {
        let service = Self(Rc::new(Inner {
            settings: settings.clone(),
            vault: vault.clone(),
            service: RefCell::default(),
            handler: RefCell::default(),
            changed: RefCell::default(),
            grants: RefCell::default(),
            active: RefCell::default(),
            running: RefCell::default(),
            next_id: Cell::new(1),
            log_id: Cell::new(0),
            asking: Cell::new(false),
            waiting: RefCell::default(),
            ticking: Cell::new(false),
        }));
        let weak = Rc::downgrade(&service.0);
        settings.connect_changed(move |_| {
            if let Some(service) = Self::upgrade(&weak) {
                service.apply();
            }
        });
        let weak = Rc::downgrade(&service.0);
        vault.connect_changed(move |_| {
            if let Some(service) = Self::upgrade(&weak) {
                service.apply();
            }
        });
        service
    }

    fn upgrade(weak: &Weak<Inner>) -> Option<Self> {
        weak.upgrade().map(Self)
    }

    /// İstekleri karşılayacak işlevi kurar ve (ayar açıksa) dinlemeye başlar.
    pub fn set_handler(&self, handler: Handler) {
        self.0.handler.replace(Some(handler));
        self.apply();
    }

    /// Şeridin durumu değişince çağrılır.
    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.0.changed.borrow_mut().push(Rc::new(f));
    }

    fn emit_changed(&self) {
        let handlers = self.0.changed.borrow().clone();
        for f in handlers {
            f();
        }
    }

    pub fn status(&self) -> Status {
        Status {
            running: self
                .0
                .running
                .borrow()
                .iter()
                .map(|(_, l)| l.clone())
                .collect(),
            grants: self.0.grants.borrow().active(now()),
        }
    }

    /// Kasa var ama kilitli mi? (Kasası olmayan kullanıcı agent/dosya
    /// anahtarı kullanıyordur.)
    pub fn vault_locked(&self) -> bool {
        self.0.vault.exists() && !self.0.vault.is_unlocked()
    }

    /// Ayar ya da kasa değişti: soketi aç/kapat, geçersiz izinleri sil.
    fn apply(&self) {
        let ai = self.0.settings.get().ai;
        let on = ai.enabled && self.0.handler.borrow().is_some();
        let listening = self.0.service.borrow().is_some();
        if on && !listening {
            self.listen();
        } else if !on && listening {
            self.close();
        }
        let locked = self.vault_locked();
        let before = self.0.grants.borrow().clone();
        self.0.grants.borrow_mut().retain(now(), |host, root| {
            !locked && ai.enabled && ai.is_allowed(host) && (!root || ai.is_root_allowed(host))
        });
        if before != *self.0.grants.borrow() {
            self.emit_changed();
        }
    }

    fn listen(&self) {
        let Some(path) = store::paths::ai_socket(crate::DEVEL) else {
            tracing::warn!("yapay zekâ soketi açılamadı: XDG_RUNTIME_DIR yok");
            return;
        };
        match self.listen_at(path) {
            Ok(()) => tracing::info!("yapay zekâ soketi açık"),
            Err(e) => tracing::warn!("yapay zekâ soketi açılamadı: {e}"),
        }
    }

    fn listen_at(&self, path: PathBuf) -> Result<(), String> {
        let dir = path.parent().ok_or("üst dizin yok")?;
        store::secure_fs::ensure_private_dir(dir).map_err(|e| e.to_string())?;
        // Çöken bir sürümden kalan soket.
        store::secure_fs::remove_private(&path).map_err(|e| e.to_string())?;
        let service = gio::SocketService::new();
        service
            .add_address(
                &gio::UnixSocketAddress::new(&path),
                gio::SocketType::Stream,
                gio::SocketProtocol::Default,
                None::<&glib::Object>,
            )
            .map_err(|e| e.to_string())?;
        let weak = Rc::downgrade(&self.0);
        service.connect_incoming(move |_, connection, _| {
            if let Some(this) = Self::upgrade(&weak) {
                let connection = connection.clone();
                glib::spawn_future_local(async move {
                    if let Err(e) = this.serve(&connection).await {
                        tracing::debug!("yapay zekâ isteği yanıtlanamadı: {e}");
                    }
                    let _ = connection.close_future(glib::Priority::DEFAULT).await;
                });
            }
            true
        });
        service.start();
        self.0.service.replace(Some((service, path)));
        Ok(())
    }

    /// Soketi kapatır, süren istekleri keser, izinleri siler.
    pub fn close(&self) {
        if let Some((service, path)) = self.0.service.take() {
            service.stop();
            service.close();
            let _ = store::secure_fs::remove_private(&path);
        }
        self.stop_all();
    }

    /// Şeritteki "Durdur": bekleyen ve çalışan her istek kesilir, süreli
    /// izinler biter. Özellik açık kalır; sonraki komut yeniden sorulur.
    pub fn stop_all(&self) {
        self.0.grants.borrow_mut().clear();
        let active: Vec<_> = self
            .0
            .active
            .borrow()
            .iter()
            .map(|(_, c)| c.clone())
            .collect();
        for cancel in active {
            cancel.cancel();
        }
        self.emit_changed();
    }

    async fn serve(&self, connection: &gio::SocketConnection) -> Result<(), String> {
        let uid = connection
            .socket()
            .credentials()
            .and_then(|c| c.unix_user())
            .map_err(|e| e.to_string())?;
        if uid != rustix::process::getuid().as_raw() {
            return Err("başka kullanıcı".into());
        }
        let line = glib::future_with_timeout(READ_TIMEOUT, read_line(connection))
            .await
            .map_err(|_| "istek gelmedi")??;
        let reply = match serde_json::from_slice::<Request>(&line) {
            Ok(request) => self.dispatch(connection, request).await,
            Err(_) => Some(Reply::error(
                "İstek anlaşılamadı (sürüm uyuşmazlığı olabilir).",
            )),
        };
        let Some(reply) = reply else {
            return Ok(());
        };
        let bytes = serde_json::to_vec(&reply).map_err(|e| e.to_string())?;
        connection
            .output_stream()
            .write_all_future(bytes, glib::Priority::DEFAULT)
            .await
            .map_err(|(_, e)| e.to_string())?;
        Ok(())
    }

    /// `None`: karşı taraf vazgeçti.
    async fn dispatch(
        &self,
        connection: &gio::SocketConnection,
        request: Request,
    ) -> Option<Reply> {
        if self.0.active.borrow().len() >= MAX_ACTIVE {
            return Some(Reply::error(
                "Bekleyen çok fazla istek var; öncekiler bitince yeniden dene.",
            ));
        }
        let handler = self.0.handler.borrow().clone()?;
        let id = self.0.next_id.replace(self.0.next_id.get() + 1);
        let cancel = gio::Cancellable::new();
        self.0.active.borrow_mut().push((id, cancel.clone()));
        let _active = OnDrop(|| self.0.active.borrow_mut().retain(|(i, _)| *i != id));

        // Köprü kapanırsa okuma biter: istek iptal edilir.
        let gone = Rc::new(Cell::new(false));
        let watcher = glib::spawn_future_local(glib::clone!(
            #[strong]
            cancel,
            #[strong]
            gone,
            #[strong(rename_to = input)]
            connection.input_stream(),
            async move {
                let _ = input.read_bytes_future(1, glib::Priority::DEFAULT).await;
                gone.set(true);
                cancel.cancel();
            }
        ));
        let reply = handler(request, cancel).await;
        watcher.abort();
        (!gone.get()).then_some(reply)
    }

    // --- Pencerenin kullandığı durum ---

    pub fn has_grant(&self, host: &HostKey, target: &str, root: bool) -> bool {
        self.0.grants.borrow().is_allowed(host, target, root, now())
    }

    pub fn grant(&self, host: HostKey, target: String, label: String, root: bool, time: GrantTime) {
        self.0
            .grants
            .borrow_mut()
            .allow(host, target, label, root, time, now());
        self.emit_changed();
        self.start_ticking();
    }

    /// Root'a geçilemedi: aynı parola sorulmadan yeniden denenmesin.
    pub fn revoke_root(&self, host: &HostKey) {
        self.0
            .grants
            .borrow_mut()
            .retain(now(), |h, root| !root || h != host);
        self.emit_changed();
    }

    /// Kalan süre şeritte güncellensin, izin bitince şerit kapansın.
    fn start_ticking(&self) {
        if self.0.ticking.replace(true) {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        glib::timeout_add_seconds_local(5, move || {
            let Some(this) = Self::upgrade(&weak) else {
                return glib::ControlFlow::Break;
            };
            this.0.grants.borrow_mut().retain(now(), |_, _| true);
            this.emit_changed();
            if *this.0.grants.borrow() == Grants::default() {
                this.0.ticking.set(false);
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    /// Onay penceresi için sıra bekler; dönen değer bırakılınca sıra geçer.
    /// `None`: beklerken iptal edildi.
    pub async fn turn_to_ask(&self, cancel: &gio::Cancellable) -> Option<impl Drop + use<>> {
        while self.0.asking.get() {
            let (tx, rx) = oneshot::channel();
            self.0.waiting.borrow_mut().push(tx);
            let waited = gio::CancellableFuture::new(rx, cancel.clone()).await;
            if waited.is_err() {
                // Sıra bize verilmişken iptal olduysa öbürleri uyansın.
                self.wake();
                return None;
            }
        }
        self.0.asking.set(true);
        let this = self.clone();
        Some(OnDrop(move || {
            this.0.asking.set(false);
            this.wake();
        }))
    }

    fn wake(&self) {
        for tx in self.0.waiting.take() {
            let _ = tx.send(());
        }
    }

    /// Komut çalışıyor olarak gösterilir; dönen değer bırakılınca biter.
    pub fn mark_running(&self, label: &str) -> impl Drop + use<> {
        let id = self.0.next_id.replace(self.0.next_id.get() + 1);
        self.0.running.borrow_mut().push((id, label.to_string()));
        self.emit_changed();
        let this = self.clone();
        OnDrop(move || {
            this.0.running.borrow_mut().retain(|(i, _)| *i != id);
            this.emit_changed();
        })
    }

    // --- İşlem kaydı ---

    /// Kararı yazar; kaydın numarasını döner. Hata olursa komut çalıştırılmaz.
    pub fn log_decision(&self, host: &str, decision: Decision, what: &str) -> Result<u64, String> {
        let id = self.0.log_id.get() + 1;
        self.0.log_id.set(id);
        append(|time| ai::log_decision(time, id, host, decision, what))?;
        Ok(id)
    }

    pub fn log_result(&self, id: u64, result: &str) {
        if let Err(e) = append(|time| ai::log_result(time, id, result)) {
            tracing::warn!("yapay zekâ işlem kaydı yazılamadı: {e}");
        }
    }
}

fn append(text: impl Fn(&str) -> String) -> Result<(), String> {
    let now = glib::DateTime::now_local().map_err(|e| e.to_string())?;
    let format = |f: &str| {
        now.format(f)
            .map(|s| s.to_string())
            .map_err(|e| e.to_string())
    };
    let name = ai::log_file_name(&format("%Y-%m-%d")?);
    let header =
        domain::session_log::header(ai::LOG_TITLE, "MCP köprüsü", &format("%Y-%m-%d %H:%M:%S")?);
    store::session_logs::append(&name, &header, &text(&format("%H:%M:%S")?))
        .map_err(|e| e.to_string())
}

/// Açılıştan beri geçen saniye. Uykuda geçen süre de sayılır (GLib'in
/// tekdüze saati saymaz): bilgisayar uyurken süreli izin uzamasın.
fn now() -> u64 {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    u64::try_from(time.tv_sec).unwrap_or(0)
}

/// Satır sonuna kadar okur (satır sonu dahil değil).
async fn read_line(connection: &gio::SocketConnection) -> Result<Vec<u8>, String> {
    let input = connection.input_stream();
    let mut line = Vec::new();
    loop {
        let bytes = input
            .read_bytes_future(4096, glib::Priority::DEFAULT)
            .await
            .map_err(|e| e.to_string())?;
        if bytes.is_empty() {
            return Err("satır yarım kaldı".into());
        }
        if let Some(end) = bytes.iter().position(|b| *b == b'\n') {
            line.extend_from_slice(&bytes[..end]);
            return Ok(line);
        }
        line.extend_from_slice(&bytes);
        if line.len() > MAX_REQUEST {
            return Err("istek çok büyük".into());
        }
    }
}
