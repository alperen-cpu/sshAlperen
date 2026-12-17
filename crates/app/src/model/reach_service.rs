//! Kartlardaki erişilebilirlik noktası (ADR 0014). Her hostun SSH portuna
//! yalnızca TCP bağlantısı kurulur ve hemen kapatılır: veri gönderilmez,
//! oturum açılmaz, kimlik doğrulanmaz. Hangi hosta bakılacağı
//! `domain::reach::ProbeTarget` kararıdır (proxy arkasındakilere bakılmaz).
//!
//! Açılıştan kısa süre sonra ve `EVERY` aralıkla tüm hostlara, sonradan
//! eklenen hostlara hemen bakılır. Aynı anda en çok `WORKERS` bağlantı denenir.
//! Ayar kapatılınca bekleyenler bırakılır, sonuçlar silinir (noktalar gizlenir).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::OnceLock;
use std::time::Duration;

use domain::{HostKey, ProbeTarget, Reachability};
use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib;
use gtk::glib::subclass::Signal;
use gtk::subclass::prelude::*;

/// Açılıştan sonra ilk tur (açılışla yarışmasın).
const FIRST: Duration = Duration::from_secs(3);
/// Tekrar aralığı.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// Bağlantı zaman aşımı (saniye; ad çözme dahil).
const TIMEOUT_SECS: u32 = 5;
/// Aynı anda denenen en çok bağlantı.
const WORKERS: usize = 16;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct ReachService {
        pub enabled: Cell<bool>,
        /// İlk tur başladı mı (öncesinde gelen hostlar yalnızca saklanır).
        pub started: Cell<bool>,
        /// Host kimliği (`HostKey::token`) → bakılacak adres.
        pub targets: RefCell<BTreeMap<String, ProbeTarget>>,
        pub states: RefCell<HashMap<String, Reachability>>,
        pub queue: RefCell<VecDeque<String>>,
        pub queued: RefCell<BTreeSet<String>>,
        pub workers: Cell<usize>,
        /// Kapatıp açınca eski turun geç gelen sonuçları yok sayılsın.
        pub generation: Cell<u64>,
        pub emit_queued: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ReachService {
        const NAME: &'static str = "SshAlperenReachService";
        type Type = super::ReachService;
    }

    impl ObjectImpl for ReachService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }
}

glib::wrapper! {
    pub struct ReachService(ObjectSubclass<imp::ReachService>);
}

impl Default for ReachService {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ReachService {
    /// Son bilinen durum (bakılmadıysa ya da kapalıysa `Unknown`).
    pub fn state(&self, key: &HostKey) -> Reachability {
        self.imp()
            .states
            .borrow()
            .get(&key.token())
            .copied()
            .unwrap_or_default()
    }

    /// Sonuçlar değişti (birleştirilmiş; kartlar yenilenir).
    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "changed",
            false,
            glib::closure_local!(move |service: &Self| f(service)),
        )
    }

    /// Ayar (ve test kipleri) açık mı.
    pub fn set_enabled(&self, on: bool) {
        let imp = self.imp();
        if imp.enabled.replace(on) == on {
            return;
        }
        // Eski zamanlayıcı ve denemeler kuşak değişince kendiliğinden biter.
        imp.generation.set(imp.generation.get() + 1);
        imp.started.set(false);
        imp.queue.borrow_mut().clear();
        imp.queued.borrow_mut().clear();
        if !on {
            imp.states.borrow_mut().clear();
            self.queue_emit();
            return;
        }
        // Zamanlayıcılar iş parçacığının varsayılan bağlamında (uygulamada ana
        // döngü; testte testin kendi bağlamı).
        let generation = imp.generation.get();
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let mut wait = FIRST;
            loop {
                glib::timeout_future(wait).await;
                let Some(service) = weak.upgrade() else {
                    break;
                };
                // Bu arada kapatıldıysa (ya da kapatılıp açıldıysa) bu tur geçersiz.
                if service.imp().generation.get() != generation {
                    break;
                }
                service.imp().started.set(true);
                service.probe_all();
                wait = EVERY;
            }
        });
    }

    /// Ekrandaki hostlar. Yeni ya da adresi değişen hostlara (ilk tur
    /// başladıysa) hemen bakılır; artık olmayanların sonucu silinir.
    pub fn set_targets(&self, targets: impl IntoIterator<Item = (HostKey, ProbeTarget)>) {
        let imp = self.imp();
        let next: BTreeMap<String, ProbeTarget> =
            targets.into_iter().map(|(k, t)| (k.token(), t)).collect();
        let fresh: Vec<String> = {
            let old = imp.targets.borrow();
            next.iter()
                .filter(|(k, t)| old.get(*k) != Some(*t))
                .map(|(k, _)| k.clone())
                .collect()
        };
        let removed = {
            let mut states = imp.states.borrow_mut();
            let before = states.len();
            states.retain(|k, _| next.contains_key(k) && !fresh.contains(k));
            states.len() != before
        };
        imp.targets.replace(next);
        if removed {
            self.queue_emit();
        }
        if imp.enabled.get() && imp.started.get() {
            self.enqueue(fresh);
        }
    }

    fn probe_all(&self) {
        let keys: Vec<String> = self.imp().targets.borrow().keys().cloned().collect();
        self.enqueue(keys);
    }

    fn enqueue(&self, keys: Vec<String>) {
        let imp = self.imp();
        {
            let mut queue = imp.queue.borrow_mut();
            let mut queued = imp.queued.borrow_mut();
            for key in keys {
                if queued.insert(key.clone()) {
                    queue.push_back(key);
                }
            }
        }
        while imp.workers.get() < WORKERS && !imp.queue.borrow().is_empty() {
            imp.workers.set(imp.workers.get() + 1);
            glib::spawn_future_local(glib::clone!(
                #[weak(rename_to = service)]
                self,
                async move { service.work().await }
            ));
        }
    }

    /// Kuyruk boşalana kadar sırayla bakar.
    async fn work(&self) {
        let imp = self.imp();
        let generation = imp.generation.get();
        loop {
            if imp.generation.get() != generation {
                break;
            }
            let Some(key) = imp.queue.borrow_mut().pop_front() else {
                break;
            };
            imp.queued.borrow_mut().remove(&key);
            let Some(target) = imp.targets.borrow().get(&key).cloned() else {
                continue;
            };
            let up = probe(&target).await;
            // Kapatıldı, açıldı ya da host bu arada kaldırıldı/değişti.
            if imp.generation.get() != generation || imp.targets.borrow().get(&key) != Some(&target)
            {
                continue;
            }
            let state = if up {
                Reachability::Up
            } else {
                Reachability::Down
            };
            if imp.states.borrow_mut().insert(key, state) != Some(state) {
                self.queue_emit();
            }
        }
        imp.workers.set(imp.workers.get().saturating_sub(1));
    }

    /// Sonuçlar art arda gelir; kartlar bir kez yenilensin.
    fn queue_emit(&self) {
        if self.imp().emit_queued.replace(true) {
            return;
        }
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(250)).await;
            if let Some(service) = weak.upgrade() {
                service.imp().emit_queued.set(false);
                service.emit_by_name::<()>("changed", &[]);
            }
        });
    }
}

/// Porta TCP bağlantısı kurulabiliyor mu? Bağlantı hemen kapatılır.
async fn probe(target: &ProbeTarget) -> bool {
    let client = gio::SocketClient::new();
    client.set_timeout(TIMEOUT_SECS);
    // Sistem proxy'sine host adı gitmesin; doğrudan bağlantı denenir.
    client.set_enable_proxy(false);
    let address = gio::NetworkAddress::new(target.host.as_str(), target.port);
    match client.connect_future(&address).await {
        Ok(connection) => {
            let _ = connection.close_future(glib::Priority::LOW).await;
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::validate::Hostname;
    use std::net::TcpListener;

    /// Kendi bağlamında: diğer testlerin ana bağlamdaki kaynaklarına dokunmaz.
    fn run<F: std::future::Future>(f: F) -> F::Output {
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| ctx.block_on(f))
            .expect("bağlam bu iş parçacığına ait")
    }

    fn target(port: u16) -> ProbeTarget {
        ProbeTarget {
            host: Hostname::new("127.0.0.1").expect("geçerli"),
            port,
        }
    }

    #[test]
    fn open_port_is_up_closed_port_is_down() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("dinleyici");
        let open = listener.local_addr().expect("adres").port();
        // Kapalı port: bir dinleyici açıp kapatarak boş bir port bul.
        let closed = {
            let l = TcpListener::bind("127.0.0.1:0").expect("dinleyici");
            l.local_addr().expect("adres").port()
        };
        assert!(run(probe(&target(open))));
        assert!(!run(probe(&target(closed))));
    }

    /// Servis: ilk turda hostlara bakar, kapatılınca sonuçları siler.
    #[test]
    fn service_probes_targets_and_forgets_when_disabled() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("dinleyici");
        let open = listener.local_addr().expect("adres").port();
        let key = HostKey::from_token("c:web").expect("kimlik");
        run(async {
            let service = ReachService::default();
            service.set_targets([(key.clone(), target(open))]);
            service.set_enabled(true);
            assert_eq!(service.state(&key), Reachability::Unknown);
            for _ in 0..100 {
                if service.state(&key) != Reachability::Unknown {
                    break;
                }
                glib::timeout_future(Duration::from_millis(100)).await;
            }
            assert_eq!(service.state(&key), Reachability::Up);
            service.set_enabled(false);
            assert_eq!(service.state(&key), Reachability::Unknown);
        });
    }
}
