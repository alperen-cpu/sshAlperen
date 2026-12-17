//! Yalnızca geliştirme sürümü: performans testi (`make perf`; `make check` içinde).
//!
//! `SSHALPEREN_PERF=<n>`: host kütüphanesi yerine bellekte `n` sahte host
//! kullanılır (hiçbir şey diske yazılmaz). Pencere açılınca ekranlar sırayla
//! çalıştırılır (arama, kaydırma, liste görünümü, görünümler, bağlanma,
//! toplu işlem, SFTP yer seçimi) ve ana döngünün her tıkanması ölçülür.
//! Bir adımdaki en uzun tıkanma `MAX_STALL`ı ya da ilk kare `MAX_FIRST_FRAME`i
//! aşarsa günlüğe `PERF BAŞARISIZ`, aşmazsa `PERF GEÇTİ` yazılır ve uygulama
//! kapanır; karar `scripts/perf.sh`indir.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use domain::settings::HostView;
use domain::{GroupName, HostDraft, HostFilter, HostKey, HostLibrary, HostMeta, OsKind, TagName};
use gtk::glib;
use gtk::prelude::*;

use crate::ui::Window;

/// Açılış sonrası bir adımda izin verilen en uzun tıkanma. Geliştirme
/// derlemesi optimize edilmemiştir; sürüm derlemesi kat kat hızlıdır.
const MAX_STALL: Duration = Duration::from_millis(300);
/// Pencere oluşturulduktan ilk kareye kadar izin verilen süre.
const MAX_FIRST_FRAME: Duration = Duration::from_secs(4);
/// Ana döngü bekçisinin aralığı; bundan uzun gecikmeler tıkanmadır.
const TICK: Duration = Duration::from_millis(10);
/// Adımlar arası bekleme: yenileme, yerleşim ve çizim bitsin.
const STEP_GAP: Duration = Duration::from_millis(350);
/// Açılıştan sonra ölçüme başlamadan önce beklenen süre.
const SETTLE: Duration = Duration::from_millis(1500);

/// Performans testi isteniyorsa sahte host sayısı.
pub fn hosts() -> Option<usize> {
    if !crate::DEVEL {
        return None;
    }
    std::env::var("SSHALPEREN_PERF")
        .ok()?
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

/// `n` uygulamada kayıtlı sahte host: 20 grup, etiketler, işletim
/// sistemleri, bir kısmı favori, bir kısmı yakın zamanda kullanılmış.
pub fn fake_library(n: usize) -> HostLibrary {
    let mut lib = HostLibrary::default();
    let groups: Vec<GroupName> = (1..=20)
        .filter_map(|g| GroupName::new(&format!("Grup {g:02}")).ok())
        .collect();
    let tags: Vec<TagName> = ["prod", "web", "db", "yedek"]
        .iter()
        .filter_map(|t| TagName::new(t).ok())
        .collect();
    for i in 0..n {
        let draft = HostDraft {
            label: format!("sunucu-{i:04}"),
            hostname: format!("10.{}.{}.{}", (i >> 16) & 255, (i >> 8) & 255, i & 255),
            user: "root".into(),
            port: if i % 3 == 0 {
                "2222".into()
            } else {
                String::new()
            },
            ..HostDraft::default()
        };
        let Ok(conn) = draft.validate() else {
            continue;
        };
        let group = (i % 4 != 0).then(|| groups[i % groups.len()].clone());
        let host_tags = tags.iter().skip(i % 3).take(i % 3).cloned().collect();
        let id = lib.add_saved(conn, HostMeta::new(i % 17 == 0, group, host_tags));
        let key = HostKey::Saved(id);
        lib.set_os(&key, Some(OsKind::ALL[i % OsKind::ALL.len()]));
        if i % 7 == 0 {
            lib.mark_used(&key, 1_700_000_000 + i as u64);
        }
    }
    lib
}

type Action = Box<dyn Fn(&Window)>;

#[derive(Default)]
struct Probe {
    step: Cell<&'static str>,
    /// Senaryodaki sıra (günlükte hangi eylemin tıkadığı görünsün).
    index: Cell<usize>,
    measuring: Cell<bool>,
    last: Cell<Option<Instant>>,
    /// Adım adı → en uzun tıkanma.
    worst: RefCell<Vec<(&'static str, Duration)>>,
}

impl Probe {
    fn record(&self, stall: Duration) {
        if !self.measuring.get() {
            return;
        }
        let step = self.step.get();
        if stall > MAX_STALL / 2 {
            tracing::debug!(
                adim = step,
                sira = self.index.get(),
                ms = stall.as_millis(),
                "tıkanma"
            );
        }
        let mut worst = self.worst.borrow_mut();
        match worst.iter_mut().find(|(s, _)| *s == step) {
            Some((_, d)) => *d = (*d).max(stall),
            None => worst.push((step, stall)),
        }
    }
}

/// `SSHALPEREN_PERF` verilmişse senaryoyu planlar.
pub fn schedule(window: &Window) {
    let Some(n) = hosts() else {
        return;
    };
    let created = Instant::now();
    let first_frame = Rc::new(Cell::new(None::<Duration>));
    let frame = first_frame.clone();
    window.add_tick_callback(move |_, _| {
        frame.set(Some(created.elapsed()));
        glib::ControlFlow::Break
    });

    // Bekçi: her TICK'te çalışır; gecikme tıkanma süresidir.
    let probe = Rc::new(Probe::default());
    let watch = probe.clone();
    glib::timeout_add_local(TICK, move || {
        let now = Instant::now();
        if let Some(last) = watch.last.replace(Some(now)) {
            watch.record(now.duration_since(last).saturating_sub(TICK));
        }
        glib::ControlFlow::Continue
    });

    let steps = Rc::new(steps());
    tracing::info!(hosts = n, adim = steps.len(), "performans testi başlıyor");
    let window = window.downgrade();
    glib::timeout_add_local_once(SETTLE, move || {
        probe.measuring.set(true);
        run_step(window, steps, probe, first_frame, 0);
    });
}

fn run_step(
    window: glib::WeakRef<Window>,
    steps: Rc<Vec<(&'static str, Action)>>,
    probe: Rc<Probe>,
    first_frame: Rc<Cell<Option<Duration>>>,
    i: usize,
) {
    let Some(win) = window.upgrade() else {
        return;
    };
    let Some((name, action)) = steps.get(i) else {
        report(&win, &probe, first_frame.get());
        return;
    };
    probe.step.set(name);
    probe.index.set(i);
    action(&win);
    glib::timeout_add_local_once(STEP_GAP, move || {
        run_step(window, steps, probe, first_frame, i + 1);
    });
}

fn report(window: &Window, probe: &Probe, first_frame: Option<Duration>) {
    let mut failed = Vec::new();
    for (step, stall) in probe.worst.borrow().iter() {
        tracing::info!(adim = step, ms = stall.as_millis(), "en uzun tıkanma");
        if *stall > MAX_STALL {
            failed.push(format!("{step}: {} ms", stall.as_millis()));
        }
    }
    match first_frame {
        Some(d) => {
            tracing::info!(ms = d.as_millis(), "ilk kare");
            if d > MAX_FIRST_FRAME {
                failed.push(format!("ilk kare: {} ms", d.as_millis()));
            }
        }
        None => failed.push("ilk kare çizilmedi".into()),
    }
    if failed.is_empty() {
        tracing::info!(
            "PERF GEÇTİ (sınır: adım başına {} ms)",
            MAX_STALL.as_millis()
        );
    } else {
        tracing::error!("PERF BAŞARISIZ: {}", failed.join(", "));
    }
    if let Some(app) = window.application() {
        app.quit();
    }
}

fn scroll(scroller: &gtk::ScrolledWindow) {
    let adj = scroller.vadjustment();
    adj.set_value(adj.value() + adj.page_size());
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Senaryo: (adım adı, eylem). Aynı adlı eylemler tek adım sayılır.
fn steps() -> Vec<(&'static str, Action)> {
    let mut steps: Vec<(&'static str, Action)> = Vec::new();
    for text in ["s", "su", "sun", "sunucu-0", "sunucu-09", "sunucu-099", ""] {
        steps.push((
            "arama",
            Box::new(move |w: &Window| w.home_page().perf_search(text)),
        ));
    }
    for _ in 0..15 {
        steps.push((
            "kaydırma",
            Box::new(|w: &Window| scroll(&w.home_page().perf_grid().scroller())),
        ));
    }
    steps.push((
        "liste görünümü",
        Box::new(|w: &Window| {
            w.context()
                .settings
                .update(|s| s.appearance.host_view = HostView::List);
        }),
    ));
    for _ in 0..10 {
        steps.push((
            "liste görünümü",
            Box::new(|w: &Window| scroll(&w.home_page().perf_grid().scroller())),
        ));
    }
    steps.push((
        "ızgara görünümü",
        Box::new(|w: &Window| {
            w.context()
                .settings
                .update(|s| s.appearance.host_view = HostView::Grid);
        }),
    ));
    let views = [
        HostFilter::Favorites,
        HostFilter::Recent,
        HostFilter::Group(GroupName::new("Grup 01").expect("geçerli ad")),
        HostFilter::All,
    ];
    for view in views {
        steps.push((
            "görünümler",
            Box::new(move |w: &Window| w.home_page().perf_show(view.clone())),
        ));
    }
    for id in [3, 500, 999] {
        steps.push((
            "bağlanma",
            Box::new(move |w: &Window| {
                w.context()
                    .library
                    .update(|lib| lib.mark_used(&HostKey::Saved(id), now()));
            }),
        ));
    }
    steps.push((
        "seçim",
        Box::new(|w: &Window| w.home_page().perf_set_selection(true)),
    ));
    steps.push((
        "seçim",
        Box::new(|w: &Window| w.home_page().perf_grid().toggle_select_all()),
    ));
    steps.push((
        "toplu favori",
        Box::new(|w: &Window| w.home_page().perf_bulk_favorite()),
    ));
    steps.push((
        "toplu favori",
        Box::new(|w: &Window| w.home_page().perf_bulk_favorite()),
    ));
    steps.push((
        "seçim",
        Box::new(|w: &Window| w.home_page().perf_set_selection(false)),
    ));
    steps.push((
        "sftp",
        Box::new(|w: &Window| {
            w.select_sftp_tab();
        }),
    ));
    for _ in 0..12 {
        steps.push((
            "sftp",
            Box::new(|w: &Window| {
                if let Some(scroller) = w.select_sftp_tab() {
                    scroll(&scroller);
                }
            }),
        ));
    }
    steps.push(("hostlar", Box::new(|w: &Window| w.select_home_tab())));
    steps
}
