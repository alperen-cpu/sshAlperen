//! "Diskteki anahtarları kasaya al" (ADR 0026): yalnızca anahtar dosyasının
//! yolunu bilen hostların anahtarları okunur, doğrulanır ve şifreli kasaya
//! eklenir; hostlar kasadaki anahtarı kullanır. Hangi hostların hangi dosyayı
//! kullandığına ve taşımanın nasıl yazılacağına `domain::key_adoption` karar
//! verir. Diskteki dosyalara ve `~/.ssh/config`e dokunulmaz.

use adw::prelude::*;
use domain::key_adoption::{self, KeyFileUse};
use domain::{HostEntry, HostKey, HostLabel, KeyId, VaultData, VaultKey};
use gtk::{gio, glib};

use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use crate::model::ssh_keys::{self, KeyTools};
use crate::model::{LibraryService, VaultService};

/// Bir dosyanın taranma sonucu.
enum Outcome {
    /// Kasaya eklenecek yeni anahtar.
    New(VaultKey),
    /// Aynı parmak izli anahtar kasada zaten var.
    Existing(KeyId, String),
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
    let Some(data) = vault.data() else {
        toast("Önce kasayı aç");
        return;
    };
    let uses = key_adoption::disk_key_uses(&library.get(), &config, &data);
    if uses.is_empty() {
        toast("Diskteki anahtar dosyasını kullanan host yok");
        return;
    }
    let (parent, library, vault, tools) = (
        parent.clone(),
        library.clone(),
        vault.clone(),
        tools.clone(),
    );
    glib::spawn_future_local(async move {
        let mut scanned = Vec::with_capacity(uses.len());
        // Bu turda eklenen anahtarlar: aynı dosyaya iki farklı yazımla
        // (`~/.ssh/a`, `/home/u/.ssh/a`) gidilirse bir kez eklensin.
        let mut fresh: Vec<VaultKey> = Vec::new();
        for use_ in uses {
            let outcome = scan(&use_, &data, &fresh, &tools).await;
            if let Outcome::New(key) = &outcome {
                fresh.push(key.clone());
            }
            scanned.push(Scanned { use_, outcome });
        }
        confirm(&parent, library, vault, scanned, toast);
    });
}

async fn scan(
    use_: &KeyFileUse,
    data: &VaultData,
    fresh: &[VaultKey],
    tools: &KeyTools,
) -> Outcome {
    let path = expand_home(&use_.path);
    let file = gio::File::for_path(&path);
    if !std::path::Path::new(&path).is_file() {
        return Outcome::Failed("dosya bu bilgisayarda yok".into());
    }
    let (private, public_hint) = match ssh_keys::read_key_file(&file).await {
        Ok(read) => read,
        Err(e) => return Outcome::Failed(e),
    };
    let passphrase = key_adoption::passphrase_for(use_, data);
    // Önce kayıtlı parolayla; yanlışsa parolasız (genel anahtar `.pub`ten).
    let mut info = None;
    let mut used_pass = None;
    if let Some(pass) = &passphrase
        && let Ok(i) = tools
            .inspect(&private, Some(pass), public_hint.as_deref())
            .await
    {
        info = Some(i);
        used_pass = Some(pass.clone());
    }
    let info = match info {
        Some(i) => i,
        None => match tools.inspect(&private, None, public_hint.as_deref()).await {
            Ok(i) => i,
            Err(e) => return Outcome::Failed(e),
        },
    };
    let Some(fp) = info.fingerprint else {
        return Outcome::Failed(
            "parolalı ve yanında .pub yok; Anahtarlık › Dosyadan içe aktar ile parolasını girerek al"
                .into(),
        );
    };
    let same = |k: &VaultKey| k.fingerprint == fp.fingerprint;
    if let Some(k) = data.keys().into_iter().find(|k| same(k)) {
        return Outcome::Existing(k.id.clone(), k.label().to_string());
    }
    if let Some(k) = fresh.iter().find(|k| same(k)) {
        return Outcome::Existing(k.id.clone(), k.label().to_string());
    }
    let Ok(id) = KeyId::new(&glib::uuid_string_random()) else {
        return Outcome::Failed("anahtar kimliği oluşturulamadı".into());
    };
    let name = std::path::Path::new(&path)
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

fn confirm(
    parent: &gtk::Widget,
    library: LibraryService,
    vault: VaultService,
    scanned: Vec<Scanned>,
    toast: impl Fn(&str) + 'static,
) {
    let ok: Vec<&Scanned> = scanned
        .iter()
        .filter(|s| !matches!(s.outcome, Outcome::Failed(_)))
        .collect();
    let hosts: usize = ok.iter().map(|s| s.use_.hosts.len()).sum();
    let new_keys = scanned
        .iter()
        .filter(|s| matches!(s.outcome, Outcome::New(_)))
        .count();
    let body = if ok.is_empty() {
        "Hiçbir anahtar dosyası okunamadı; aşağıda nedenleri var.".to_string()
    } else {
        format!(
            "{hosts} host kasadaki anahtarı kullanacak ({new_keys} yeni anahtar). Anahtarlar \
             şifreli kasaya kopyalanır; hostlardaki dosya yolu kaldırılır. Diskteki dosyalara \
             ve ~/.ssh/config'e dokunulmaz."
        )
    };
    let dialog = ConfirmDialog::new("⚿", Tone::Key, "Diskteki anahtarları kasaya al", &body);
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .css_classes(["dialog-box"])
        .build();
    for s in &scanned {
        let hosts = match s.use_.hosts.len() {
            1 => "1 host".to_string(),
            n => format!("{n} host"),
        };
        let (mark, detail) = match &s.outcome {
            Outcome::New(_) => ("✓", format!("{hosts} · kasaya eklenecek")),
            Outcome::Existing(_, label) => ("=", format!("{hosts} · anahtarlıkta var: {label}")),
            Outcome::Failed(why) => ("✕", format!("{hosts} · {why}")),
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
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(260)
        .child(&list)
        .build();
    dialog.add_extra(&scroller);
    dialog.add_response("cancel", "Vazgeç", Look::Plain);
    if !ok.is_empty() {
        dialog.add_response("adopt", "Kasaya al", Look::Primary);
    }
    dialog.set_close_response("cancel");
    dialog.connect_response(move |_, response| {
        if response == "adopt" {
            toast(&apply(&library, &vault, &scanned));
        }
    });
    dialog.present(Some(parent));
}

/// Önce kasa (anahtarlar ve hostların anahtar seçimi), başarılıysa
/// kütüphane (yolların kaldırılması). Sonuç metni döner.
fn apply(library: &LibraryService, vault: &VaultService, scanned: &[Scanned]) -> String {
    let mut assignments: Vec<(HostKey, KeyId)> = Vec::new();
    let mut keys: Vec<VaultKey> = Vec::new();
    for s in scanned {
        let id = match &s.outcome {
            Outcome::New(key) => {
                keys.push(key.clone());
                key.id.clone()
            }
            Outcome::Existing(id, _) => id.clone(),
            Outcome::Failed(_) => continue,
        };
        assignments.extend(s.use_.hosts.iter().map(|h| (h.clone(), id.clone())));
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
        return format!("Kasaya yazılamadı: {e}");
    }
    library.update(|lib| {
        for id in &saved {
            lib.clear_saved_identity(*id);
        }
    });
    format!(
        "{} host kasadaki anahtarı kullanıyor ({added} anahtar eklendi)",
        assignments.len()
    )
}

pub(crate) fn expand_home(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", glib::home_dir().display()),
        None => path.to_string(),
    }
}
