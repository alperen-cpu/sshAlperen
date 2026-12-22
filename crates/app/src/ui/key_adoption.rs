//! "Diskteki anahtarları kasaya al" (ADR 0026): yalnızca anahtar dosyasının
//! yolunu bilen hostların anahtarları okunur, doğrulanır ve şifreli kasaya
//! eklenir; hostlar kasadaki anahtarı kullanır. Hangi hostların hangi dosyayı
//! kullandığına ve taşımanın nasıl yazılacağına `domain::key_adoption` karar
//! verir. Diskteki dosyalara ve `~/.ssh/config`e dokunulmaz.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::rc::Rc;

use adw::prelude::*;
use domain::key_adoption::{self, KeyFileUse};
use domain::{HostEntry, HostKey, HostLabel, KeyId, Secret, VaultData, VaultKey};
use gtk::{gio, glib};

use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use crate::model::ssh_keys::{self, KeyTools};
use crate::model::{LibraryService, VaultService};

/// Aynı anda en çok bu kadar dosya okunur (her biri birkaç `ssh-keygen`).
const PARALLEL: usize = 6;

thread_local! {
    /// Tarama sürüyor: düğmeye yeniden basmak ikinci bir tarama başlatmaz.
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// Tarama bitince (ya da yarıda bırakılınca) `RUNNING`i indirir.
struct Running;

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.set(false);
    }
}

/// Kısa sonuç bildirimi.
type Toast = Rc<dyn Fn(&str)>;

/// Bir dosyanın taranma sonucu.
enum Outcome {
    /// Kasaya eklenecek yeni anahtar.
    New(VaultKey),
    /// Aynı parmak izli anahtar kasada zaten var.
    Existing(KeyId, String),
    /// Parolalı ve yanında `.pub` yok: parmak izi ancak parolayla çıkar.
    /// Onay penceresinde girilen parolayla yeniden denenir.
    Locked {
        private: Secret,
        public_hint: Option<String>,
        /// Kullanıcının girdiği parola denendi ve olmadı: neden
        /// ("Anahtar parolası yanlış" ya da ssh-keygen'in hatası).
        wrong: Option<String>,
    },
    /// Okunamadı ya da anahtar değil: neden.
    Failed(String),
}

struct Scanned {
    use_: KeyFileUse,
    outcome: Outcome,
}

/// Akışı başlatır. `toast`: kısa sonuç bildirimi.
pub fn start(
    parent: &gtk::Widget,
    library: &LibraryService,
    vault: &VaultService,
    tools: &KeyTools,
    config: Vec<HostEntry>,
    toast: impl Fn(&str) + 'static,
) {
    let toast: Toast = Rc::new(toast);
    if RUNNING.get() {
        toast("Anahtar dosyaları zaten okunuyor");
        return;
    }
    let Some(data) = vault.data() else {
        toast("Önce kasayı aç");
        return;
    };
    let uses = key_adoption::disk_key_uses(&library.get(), &config, &data);
    if uses.is_empty() {
        toast("Diskteki anahtar dosyasını kullanan host yok");
        return;
    }
    RUNNING.set(true);
    let running = Running;
    let progress = Progress::new(uses.len());
    progress.dialog.present(Some(parent));
    let (parent, library, vault, tools) = (
        parent.clone(),
        library.clone(),
        vault.clone(),
        tools.clone(),
    );
    let tools_for_confirm = tools.clone();
    glib::spawn_future_local(async move {
        let existing = Rc::new(known(&data));
        let data = Rc::new(data);
        let step = progress.clone();
        let stop = progress.clone();
        let results = parallel(
            uses,
            move |use_| {
                let (data, existing, tools) = (data.clone(), existing.clone(), tools.clone());
                async move {
                    let outcome = scan(&use_, &data, &existing, &tools).await;
                    Scanned { use_, outcome }
                }
            },
            move || step.step(),
            move || stop.cancelled.get(),
        )
        .await;
        let cancelled = progress.cancelled.get();
        progress.dialog.close();
        drop(running);
        if cancelled {
            return;
        }
        let mut scanned: Vec<Scanned> = results.into_iter().flatten().collect();
        dedupe(&mut scanned);
        confirm(&parent, library, vault, tools_for_confirm, scanned, toast);
    });
}

/// Tarama sırasında açık duran pencere: kaç dosyanın okunduğu ve "Vazgeç".
#[derive(Clone)]
struct Progress {
    dialog: ConfirmDialog,
    bar: gtk::ProgressBar,
    done: Rc<Cell<usize>>,
    total: usize,
    cancelled: Rc<Cell<bool>>,
}

impl Progress {
    fn new(total: usize) -> Self {
        let dialog = ConfirmDialog::new(
            "⚿",
            Tone::Key,
            "Anahtar dosyaları okunuyor",
            &format!("0 / {total} dosya"),
        );
        let bar = gtk::ProgressBar::new();
        dialog.add_extra(&bar);
        dialog.add_response("cancel", "Vazgeç", Look::Plain);
        dialog.set_close_response("cancel");
        let cancelled = Rc::new(Cell::new(false));
        dialog.connect_response(glib::clone!(
            #[strong]
            cancelled,
            move |_, _| cancelled.set(true)
        ));
        Self {
            dialog,
            bar,
            done: Rc::default(),
            total,
            cancelled,
        }
    }

    fn step(&self) {
        let done = self.done.get() + 1;
        self.done.set(done);
        self.dialog
            .set_body(&format!("{done} / {} dosya", self.total));
        self.bar
            .set_fraction(done as f64 / self.total.max(1) as f64);
    }
}

/// Öğeleri en çok `PARALLEL` tanesi aynı anda olacak şekilde işler; sonuçlar
/// girdinin sırasıyla döner. `stop()` doğru dönünce yeni öğe alınmaz
/// (alınmamışların yeri `None`).
async fn parallel<T, R, F, Fut>(
    items: Vec<T>,
    work: F,
    on_done: impl Fn() + 'static,
    stop: impl Fn() -> bool + 'static,
) -> Vec<Option<R>>
where
    T: 'static,
    R: 'static,
    F: Fn(T) -> Fut + 'static,
    Fut: Future<Output = R> + 'static,
{
    let total = items.len();
    let queue = Rc::new(RefCell::new(
        items.into_iter().enumerate().collect::<VecDeque<_>>(),
    ));
    let slots: Rc<RefCell<Vec<Option<R>>>> =
        Rc::new(RefCell::new((0..total).map(|_| None).collect()));
    let work = Rc::new(work);
    let on_done = Rc::new(on_done);
    let stop = Rc::new(stop);
    let workers: Vec<_> = (0..PARALLEL.min(total))
        .map(|_| {
            let (queue, slots, work, on_done, stop) = (
                queue.clone(),
                slots.clone(),
                work.clone(),
                on_done.clone(),
                stop.clone(),
            );
            glib::spawn_future_local(async move {
                while !stop() {
                    let Some((i, item)) = queue.borrow_mut().pop_front() else {
                        break;
                    };
                    let result = work(item).await;
                    slots.borrow_mut()[i] = Some(result);
                    on_done();
                }
            })
        })
        .collect();
    for worker in workers {
        let _ = worker.await;
    }
    std::mem::take(&mut *slots.borrow_mut())
}

/// Kasadaki bir anahtar: parmak izi, kimlik, ad (özel anahtar kopyalanmaz).
type Known = (String, KeyId, String);

fn known(data: &VaultData) -> Vec<Known> {
    data.keys()
        .into_iter()
        .map(|k| (k.fingerprint.clone(), k.id.clone(), k.label().to_string()))
        .collect()
}

async fn scan(
    use_: &KeyFileUse,
    data: &VaultData,
    existing: &[Known],
    tools: &KeyTools,
) -> Outcome {
    let path = expand_home(&use_.path);
    if !std::path::Path::new(&path).is_file() {
        return Outcome::Failed("dosya bu bilgisayarda yok".into());
    }
    let (private, public_hint) = match ssh_keys::read_key_file(&gio::File::for_path(&path)).await {
        Ok(read) => read,
        Err(e) => return Outcome::Failed(e),
    };
    let passphrase = key_adoption::passphrase_for(use_, data);
    identify(&path, private, public_hint, passphrase, existing, tools).await
}

/// Anahtarı `ssh-keygen` ile doğrular: önce verilen parolayla, olmazsa
/// parolasız (genel anahtar `.pub`ten). Parmak izi çıkmazsa `Locked`.
async fn identify(
    path: &str,
    private: Secret,
    public_hint: Option<String>,
    passphrase: Option<Secret>,
    existing: &[Known],
    tools: &KeyTools,
) -> Outcome {
    let mut info = None;
    let mut used_pass = None;
    let mut error = None;
    // Yapıştırırken başa/sona boşluk ya da satır sonu karışmış olabilir:
    // olduğu gibi olmazsa kırpılmışı da denenir.
    let candidates: Vec<Secret> = passphrase
        .iter()
        .flat_map(|p| {
            let trimmed = p.expose().trim();
            let mut v = vec![p.clone()];
            if trimmed != p.expose() && !trimmed.is_empty() {
                v.push(Secret::new(trimmed));
            }
            v
        })
        .collect();
    for pass in &candidates {
        match tools
            .inspect(&private, Some(pass), public_hint.as_deref())
            .await
        {
            Ok(i) => {
                info = Some(i);
                used_pass = Some(pass.clone());
                break;
            }
            // Yanlış parola dışındaki neden daha bilgilendiricidir; korunur.
            Err(e) => {
                if error.is_none() || !ssh_keys::is_wrong_passphrase(&e) {
                    error = Some(e);
                }
            }
        }
    }
    let info = match info {
        Some(i) => i,
        None => match tools.inspect(&private, None, public_hint.as_deref()).await {
            Ok(i) => i,
            Err(e) => return Outcome::Failed(e),
        },
    };
    let Some(fp) = info.fingerprint else {
        return Outcome::Locked {
            private,
            public_hint,
            wrong: passphrase.map(|_| error.unwrap_or_else(|| "Anahtar okunamadı".into())),
        };
    };
    if let Some((_, id, label)) = existing.iter().find(|(f, _, _)| *f == fp.fingerprint) {
        return Outcome::Existing(id.clone(), label.clone());
    }
    let Ok(id) = KeyId::new(&glib::uuid_string_random()) else {
        return Outcome::Failed("anahtar kimliği oluşturulamadı".into());
    };
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let label = HostLabel::new(&name)
        .or_else(|_| HostLabel::new(&fp.fingerprint))
        .unwrap_or_else(|_| HostLabel::new("Anahtar").expect("sabit ad geçerli"));
    let public = info.public_key.or(public_hint).unwrap_or_default();
    Outcome::New(VaultKey::new(
        id,
        label,
        fp.algorithm,
        fp.fingerprint,
        public,
        private,
        used_pass.filter(|_| info.encrypted),
    ))
}

/// Aynı anahtara iki yoldan gidiliyorsa (`~/.ssh/a`, `/home/u/.ssh/a` ya da
/// kopyası) kasaya bir kez eklenir; sonrakiler onu kullanır.
fn dedupe(scanned: &mut [Scanned]) {
    let mut seen: Vec<Known> = Vec::new();
    for s in scanned.iter_mut() {
        let Outcome::New(key) = &s.outcome else {
            continue;
        };
        if let Some((_, id, label)) = seen.iter().find(|(fp, _, _)| *fp == key.fingerprint) {
            s.outcome = Outcome::Existing(id.clone(), label.clone());
        } else {
            seen.push((
                key.fingerprint.clone(),
                key.id.clone(),
                key.label().to_string(),
            ));
        }
    }
}

fn count_hosts<'a>(scanned: impl Iterator<Item = &'a Scanned>) -> usize {
    scanned.map(|s| s.use_.hosts.len()).sum()
}

fn is_ok(s: &Scanned) -> bool {
    matches!(s.outcome, Outcome::New(_) | Outcome::Existing(..))
}

fn is_locked(s: &Scanned) -> bool {
    matches!(s.outcome, Outcome::Locked { .. })
}

fn confirm(
    parent: &gtk::Widget,
    library: LibraryService,
    vault: VaultService,
    tools: KeyTools,
    scanned: Vec<Scanned>,
    toast: Toast,
) {
    let hosts = count_hosts(scanned.iter().filter(|s| is_ok(s)));
    let any_ok = scanned.iter().any(is_ok);
    let locked: Vec<usize> = (0..scanned.len())
        .filter(|&i| is_locked(&scanned[i]))
        .collect();
    let wrong = scanned
        .iter()
        .filter(|s| matches!(s.outcome, Outcome::Locked { wrong: Some(_), .. }))
        .count();
    let new_keys = scanned
        .iter()
        .filter(|s| matches!(s.outcome, Outcome::New(_)))
        .count();
    let mut body = if any_ok {
        format!(
            "{hosts} host kasadaki anahtarı kullanacak ({new_keys} yeni anahtar). Anahtarlar \
             şifreli kasaya kopyalanır; hostlardaki dosya yolu kaldırılır. Diskteki dosyalara \
             ve ~/.ssh/config'e dokunulmaz."
        )
    } else if !locked.is_empty() {
        String::new()
    } else {
        "Hiçbir anahtar dosyası okunamadı; aşağıda nedenleri var.".to_string()
    };
    if !locked.is_empty() {
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        if wrong > 0 {
            body.push_str(&format!(
                "{wrong} anahtar alınamadı; nedeni alanın başlığında. Parolayı düzeltip \
                 yeniden dene; boş bıraktıkların dosya yolunda kalır, sonra da alabilirsin."
            ));
        } else {
            body.push_str(&format!(
                "{} anahtar parolalı ve yanında .pub dosyası yok: her birinin parolasını \
                 aşağıya yaz. Parola anahtarla birlikte kasada saklanır; boş bıraktıkların \
                 dosya yolunda kalır.",
                locked.len()
            ));
        }
    }
    let title = if wrong > 0 {
        "Alınamayan parolalı anahtarlar"
    } else {
        "Diskteki anahtarları kasaya al"
    };
    let dialog = ConfirmDialog::new("⚿", Tone::Key, title, &body);
    // Parolalı olmayanların sonucu (parolalılar aşağıda, kendi alanlarıyla).
    if scanned.iter().any(|s| !is_locked(s)) {
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .css_classes(["dialog-box"])
            .build();
        for s in scanned.iter().filter(|s| !is_locked(s)) {
            let hosts = format!("{} host", s.use_.hosts.len());
            let (mark, detail) = match &s.outcome {
                Outcome::New(_) => ("✓", format!("{hosts} · kasaya eklenecek")),
                Outcome::Existing(_, label) => {
                    ("=", format!("{hosts} · anahtarlıkta var: {label}"))
                }
                Outcome::Failed(why) => ("✕", format!("{hosts} · {why}")),
                Outcome::Locked { .. } => continue,
            };
            let row = gtk::Box::new(gtk::Orientation::Vertical, 0);
            row.append(
                &gtk::Label::builder()
                    .label(format!("{mark}  {}", s.use_.path))
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .css_classes(["dialog-mono"])
                    .build(),
            );
            row.append(
                &gtk::Label::builder()
                    .label(detail)
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["caption-label"])
                    .build(),
            );
            list.append(&row);
        }
        dialog.add_extra(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(if locked.is_empty() { 260 } else { 160 })
                .child(&list)
                .build(),
        );
    }
    // Her parolalı anahtarın kendi alanı; birden çoksa en üstte ortak parola
    // (boş bırakılanlarda denenir).
    let mut common: Option<adw::PasswordEntryRow> = None;
    let mut fields: Vec<(usize, adw::PasswordEntryRow)> = Vec::new();
    if !locked.is_empty() {
        let box_ = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["dialog-fields"])
            .build();
        if locked.len() > 1 {
            let row = adw::PasswordEntryRow::builder()
                .title("Ortak parola (boş alanlar için)")
                .activates_default(true)
                .build();
            box_.append(&row);
            common = Some(row);
        }
        for &i in &locked {
            let s = &scanned[i];
            let name = std::path::Path::new(&s.use_.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| s.use_.path.clone());
            let mut title = format!("{name} · {} host", s.use_.hosts.len());
            if let Outcome::Locked {
                wrong: Some(why), ..
            } = &s.outcome
            {
                title.push_str(" · ");
                title.push_str(why);
            }
            let row = adw::PasswordEntryRow::builder()
                .title(title)
                .tooltip_text(&s.use_.path)
                .activates_default(true)
                .build();
            box_.append(&row);
            fields.push((i, row));
        }
        dialog.add_extra(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(240)
                .child(&box_)
                .build(),
        );
    }
    dialog.add_response("cancel", "Vazgeç", Look::Plain);
    if any_ok || !locked.is_empty() {
        dialog.add_response("adopt", "Kasaya al", Look::Primary);
    }
    // Yalnızca parolalı anahtarlar varsa parola yazılmadan alınacak bir şey yok.
    if !any_ok && !locked.is_empty() {
        dialog.set_response_enabled("adopt", false);
        let rows: Vec<adw::PasswordEntryRow> = common
            .iter()
            .cloned()
            .chain(fields.iter().map(|(_, r)| r.clone()))
            .collect();
        for row in &rows {
            let rows = rows.clone();
            row.connect_changed(glib::clone!(
                #[weak]
                dialog,
                move |_| dialog
                    .set_response_enabled("adopt", rows.iter().any(|r| !r.text().is_empty()))
            ));
        }
    }
    dialog.set_close_response("cancel");
    let scanned = RefCell::new(Some(scanned));
    let owner = parent.clone();
    dialog.connect_response(move |_, response| {
        if response != "adopt" {
            return;
        }
        let Some(scanned) = scanned.take() else {
            return;
        };
        let shared = common
            .as_ref()
            .map(|r| r.text().to_string())
            .filter(|p| !p.is_empty());
        let passes: Vec<(usize, Secret)> = fields
            .iter()
            .filter_map(|(i, row)| {
                let own = Some(row.text().to_string()).filter(|p| !p.is_empty());
                own.or_else(|| shared.clone()).map(|p| (*i, Secret::new(p)))
            })
            .collect();
        finish(
            &owner,
            library.clone(),
            vault.clone(),
            tools.clone(),
            scanned,
            passes,
            toast.clone(),
        );
    });
    dialog.present(Some(parent));
}

/// Parolası girilen anahtarları kendi parolasıyla yeniden dener, alınabilenleri
/// yazar. Parolası uymayan kaldıysa pencere yalnızca onlarla yeniden açılır.
fn finish(
    parent: &gtk::Widget,
    library: LibraryService,
    vault: VaultService,
    tools: KeyTools,
    mut scanned: Vec<Scanned>,
    passes: Vec<(usize, Secret)>,
    toast: Toast,
) {
    if passes.is_empty() {
        if let Some(msg) = apply(&library, &vault, &scanned) {
            toast(&msg);
        }
        return;
    }
    toast("Parolalı anahtarlar deneniyor…");
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let existing = Rc::new(vault.data().map(|d| known(&d)).unwrap_or_default());
        let retry_tools = tools.clone();
        let tries: Vec<(usize, String, Secret, Option<String>, Secret)> = passes
            .into_iter()
            .filter_map(|(i, pass)| match &scanned[i].outcome {
                Outcome::Locked {
                    private,
                    public_hint,
                    ..
                } => Some((
                    i,
                    expand_home(&scanned[i].use_.path),
                    private.clone(),
                    public_hint.clone(),
                    pass,
                )),
                _ => None,
            })
            .collect();
        let results = parallel(
            tries,
            move |(i, path, private, hint, pass)| {
                let (existing, tools) = (existing.clone(), tools.clone());
                async move {
                    let outcome =
                        identify(&path, private, hint, Some(pass), &existing, &tools).await;
                    (i, outcome)
                }
            },
            || {},
            || false,
        )
        .await;
        for (i, outcome) in results.into_iter().flatten() {
            scanned[i].outcome = outcome;
        }
        dedupe(&mut scanned);
        if let Some(msg) = apply(&library, &vault, &scanned) {
            toast(&msg);
        }
        // Parolası uymayan varsa: kalan parolalılarla yeniden sor.
        if scanned
            .iter()
            .any(|s| matches!(s.outcome, Outcome::Locked { wrong: Some(_), .. }))
        {
            let rest: Vec<Scanned> = scanned.into_iter().filter(is_locked).collect();
            confirm(&parent, library, vault, retry_tools, rest, toast);
        }
    });
}

/// Önce kasa (anahtarlar ve hostların anahtar seçimi), başarılıysa
/// kütüphane (yolların kaldırılması). Alınacak bir şey yoksa `None`;
/// varsa sonuç metni.
fn apply(library: &LibraryService, vault: &VaultService, scanned: &[Scanned]) -> Option<String> {
    let mut assignments: Vec<(HostKey, KeyId)> = Vec::new();
    let mut keys: Vec<VaultKey> = Vec::new();
    for s in scanned {
        let id = match &s.outcome {
            Outcome::New(key) => {
                keys.push(key.clone());
                key.id.clone()
            }
            Outcome::Existing(id, _) => id.clone(),
            Outcome::Locked { .. } | Outcome::Failed(_) => continue,
        };
        assignments.extend(s.use_.hosts.iter().map(|h| (h.clone(), id.clone())));
    }
    if assignments.is_empty() {
        return None;
    }
    let added = keys.len();
    let mut saved = Vec::new();
    let result = vault.update(|v| {
        for key in keys {
            v.add_key(key);
        }
        saved = key_adoption::adopt(v, &assignments);
    });
    if let Err(e) = result {
        tracing::warn!("kasaya yazılamadı: {e}");
        return Some(format!("Kasaya yazılamadı: {e}"));
    }
    library.update(|lib| {
        for id in &saved {
            lib.clear_saved_identity(*id);
        }
    });
    Some(format!(
        "{} host kasadaki anahtarı kullanıyor ({added} anahtar eklendi)",
        assignments.len()
    ))
}

pub(crate) fn expand_home(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", glib::home_dir().display()),
        None => path.to_string(),
    }
}
