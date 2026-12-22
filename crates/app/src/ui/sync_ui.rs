//! Eşitleme pencereleri: klasör seçip açma, kapatma onayı (ADR 0027).
//! Servis `crate::model::SyncService`.

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use domain::Secret;
use gtk::glib;

use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use super::vault_ui::{fields, password_row};
use crate::model::SyncService;
use crate::model::sync_service::Report;
use domain::sync::Conflict;

const OK: &str = "ok";
const CANCEL: &str = "cancel";

type Done = Rc<dyn Fn(Result<Report, String>)>;

/// Klasör seçtirir, ana parolayı sorar, eşitlemeyi açar ve ilk turu çalıştırır.
pub fn enable(
    parent: &impl IsA<gtk::Widget>,
    sync: &SyncService,
    on_done: impl Fn(Result<Report, String>) + 'static,
) {
    let dialog = gtk::FileDialog::builder()
        .title("Eşitleme klasörünü seç")
        .accept_label("Seç")
        .modal(true)
        .build();
    let root = parent.root().and_downcast::<gtk::Window>();
    let parent: gtk::Widget = parent.clone().upcast();
    let sync = sync.clone();
    let on_done: Done = Rc::new(on_done);
    dialog.select_folder(root.as_ref(), gtk::gio::Cancellable::NONE, move |result| {
        let Some(folder) = result.ok().and_then(|f| f.path()) else {
            return;
        };
        let (parent, sync, on_done) = (parent.clone(), sync.clone(), on_done.clone());
        glib::spawn_future_local(async move {
            let joining = SyncService::folder_has_envelope(folder.clone()).await;
            ask_password(parent, sync, folder, joining, None, on_done);
        });
    });
}

fn ask_password(
    parent: gtk::Widget,
    sync: SyncService,
    folder: PathBuf,
    joining: bool,
    error: Option<String>,
    on_done: Done,
) {
    let name = folder.display().to_string();
    let (heading, body, field, action) = if joining {
        (
            "Eşitlemeye katıl",
            format!(
                "“{name}” klasöründe başka bir bilgisayarın eşitlemesi var. Hostlar, \
                 parçacıklar ve kasa birleştirilir; aynı kayıtta klasördeki sürüm kazanır."
            ),
            "Eşitlemeyi açan bilgisayarın ana parolası",
            "Katıl",
        )
    } else {
        (
            "Eşitlemeyi aç",
            format!(
                "Hostlar, parçacıklar ve kasa “{name}” klasörüne şifreli yazılır. \
                 Öbür bilgisayarlarda aynı klasörü seçip bu ana parolayı girersin."
            ),
            "Ana parola",
            "Aç",
        )
    };
    let password = password_row(field);
    let dialog = ConfirmDialog::new("⇄", Tone::Info, heading, &body);
    dialog.add_extra(&fields(&[&password]));
    dialog.set_error(error.as_deref());
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    dialog.add_response(OK, action, Look::Primary);
    dialog.set_default_response(OK);
    dialog.set_response_enabled(OK, false);
    password.connect_changed(glib::clone!(
        #[weak]
        dialog,
        move |row| dialog.set_response_enabled(OK, !row.text().is_empty())
    ));
    dialog.set_focus(Some(&password));
    let present_on = parent.clone();
    dialog.connect_response(move |dialog, response| {
        if response != OK {
            return;
        }
        let secret = Secret::new(password.text().as_str());
        password.set_text("");
        dialog.set_response_enabled(OK, false);
        let (parent, sync, folder, on_done) = (
            parent.clone(),
            sync.clone(),
            folder.clone(),
            on_done.clone(),
        );
        glib::spawn_future_local(async move {
            match sync.enable(folder.clone(), secret).await {
                // Bu klasörle açılamadı (ör. parola yanlış): yeniden sor.
                Err(e) if sync.sync_settings().folder.as_deref() != folder.to_str() => {
                    ask_password(parent, sync, folder, joining, Some(e), on_done);
                }
                // Açıldı; ilk tur başarılı ya da değil, sonucu ekran gösterir.
                result => on_done(result),
            }
        });
    });
    dialog.present(Some(&present_on));
}

/// "Eşitlemeyi kapat" onayı.
pub fn disable(parent: &impl IsA<gtk::Widget>, sync: &SyncService, on_done: impl Fn() + 'static) {
    let dialog = ConfirmDialog::new(
        "⇄",
        Tone::Danger,
        "Eşitlemeyi kapat",
        "Hostlar, parçacıklar ve kasa bu bilgisayarda olduğu gibi kalır. Klasördeki \
         bu bilgisayarın dosyası silinir; öbür bilgisayarlar eşitlemeye devam eder.",
    );
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    dialog.add_response(OK, "Kapat", Look::Danger);
    let sync = sync.clone();
    let on_done = Rc::new(on_done);
    dialog.connect_response(move |_, response| {
        if response != OK {
            return;
        }
        let (sync, on_done) = (sync.clone(), on_done.clone());
        glib::spawn_future_local(async move {
            sync.disable().await;
            on_done();
        });
    });
    dialog.present(Some(parent));
}

/// Çakışmalar listesi: başka bilgisayarın daha yeni sürümüne yenilen yerel
/// değişiklikler. Her biri geri alınabilir ya da silinebilir. İçerik
/// (parola, anahtar) gösterilmez; yalnızca tür ve ad.
pub fn conflicts(parent: &impl IsA<gtk::Widget>, sync: &SyncService) {
    let items = sync.conflicts();
    let dialog = ConfirmDialog::new(
        "⇄",
        Tone::Warn,
        "Çakışmalar",
        "Bu bilgisayarda değiştirdiğin ama başka bilgisayarda daha sonra \
         değiştirilen (ya da silinen) kayıtlar. Geri alırsan bu sürüm yeniden \
         geçerli olur ve öbür bilgisayarlara gider.",
    );
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["dialog-fields"])
        .build();
    // En yeni üstte.
    for conflict in items.iter().rev() {
        list.append(&conflict_row(&dialog, &list, sync, conflict));
    }
    dialog.add_extra(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(320)
            .child(&list)
            .build(),
    );
    dialog.add_response(OK, "Hepsini sil", Look::Danger);
    dialog.add_response(CANCEL, "Kapat", Look::Plain);
    dialog.set_default_response(CANCEL);
    let sync = sync.clone();
    dialog.connect_response(move |_, response| {
        if response == OK {
            sync.dismiss_all_conflicts();
        }
    });
    dialog.present(Some(parent));
}

fn conflict_row(
    dialog: &ConfirmDialog,
    list: &gtk::ListBox,
    sync: &SyncService,
    conflict: &Conflict,
) -> adw::ActionRow {
    let (kind, name) = sync.describe(conflict);
    let when = glib::DateTime::from_unix_local(i64::try_from(conflict.at).unwrap_or(0))
        .ok()
        .and_then(|d| d.format("%d.%m.%Y %H:%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let fate = if conflict.winner.is_some() {
        "başka bilgisayarda değiştirildi"
    } else {
        "başka bilgisayarda silindi"
    };
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&format!("{kind}: {name}")).as_str())
        .subtitle(glib::markup_escape_text(&format!("{when} · {fate}")).as_str())
        .build();
    let restore = gtk::Button::builder()
        .label("Geri al")
        .valign(gtk::Align::Center)
        .css_classes(["prefs-button"])
        .build();
    let dismiss = gtk::Button::builder()
        .label("Sil")
        .valign(gtk::Align::Center)
        .css_classes(["prefs-button"])
        .build();
    row.add_suffix(&restore);
    row.add_suffix(&dismiss);
    let done = glib::clone!(
        #[weak]
        dialog,
        #[weak]
        list,
        #[weak]
        row,
        move || {
            list.remove(&row);
            if list.first_child().is_none() {
                dialog.close();
            }
        }
    );
    let (sync_r, item_r, done_r) = (sync.clone(), conflict.clone(), done.clone());
    restore.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| match sync_r.restore_conflict(&item_r) {
            Ok(()) => done_r(),
            Err(e) => dialog.set_error(Some(&e)),
        }
    ));
    let (sync_d, item_d) = (sync.clone(), conflict.clone());
    dismiss.connect_clicked(move |_| {
        sync_d.dismiss_conflict(&item_d);
        done();
    });
    row
}

/// GNOME Ayarlar'ın Çevrim İçi Hesaplar bölümü (kuruluysa).
fn online_accounts() -> Option<gtk::gio::AppInfo> {
    gtk::gio::AppInfo::all()
        .into_iter()
        .find(|a| a.id().as_deref() == Some("gnome-online-accounts-panel.desktop"))
}

/// Tanıtım: kasa açılınca (yeni oluşturulduysa da) bir kez eşitleme önerilir.
/// `disk_hosts`: diskteki anahtar dosyasını kullanan host sayısı (o dosyalar
/// eşitlenmez; önce kasaya alınmalı).
pub fn offer(
    parent: &impl IsA<gtk::Widget>,
    sync: &SyncService,
    disk_hosts: usize,
    on_never: impl Fn() + 'static,
    on_done: impl Fn(Result<Report, String>) + 'static,
) {
    let dialog = ConfirmDialog::new(
        "⇄",
        Tone::Info,
        "Bilgisayarlar arasında eşitle",
        "Hostlar, gruplar, parçacıklar ve kasadaki parolalar ile anahtarlar başka \
         bilgisayarlarınla eşitlensin mi? Google Drive, Nextcloud ya da Syncthing \
         klasörü kullanılır; klasöre yalnızca şifreli dosyalar yazılır.",
    );
    let steps = gtk::Label::builder()
        .label(
            "1. GNOME Ayarlar › Çevrim İçi Hesaplar'dan Google hesabını ekle \
             (Dosyalar açık olsun).\n\
             2. “Klasör seç…” ile Drive'da bir klasör seç, ana parolanı gir.\n\
             3. Öbür bilgisayarda sshAlperen'de aynı klasörü seç ve bu ana \
             parolayı gir: her şey gelir.",
        )
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build();
    dialog.add_extra(&steps);
    if let Some(app) = online_accounts() {
        let button = gtk::Button::builder()
            .label("Çevrim İçi Hesaplar'ı aç")
            .halign(gtk::Align::Start)
            .css_classes(["prefs-button"])
            .build();
        button.connect_clicked(move |_| {
            if let Err(e) = app.launch(&[], gtk::gio::AppLaunchContext::NONE) {
                tracing::warn!("Çevrim İçi Hesaplar açılamadı: {e}");
            }
        });
        dialog.add_extra(&button);
    }
    if disk_hosts > 0 {
        dialog.set_note(&format!(
            "{disk_hosts} host diskteki anahtar dosyasını kullanıyor; dosyalar \
             eşitlenmez. Öbür bilgisayarda da çalışsınlar diye önce Anahtarlık › \
             Kasaya al."
        ));
    }
    dialog.add_response("never", "Sorma", Look::Plain);
    dialog.add_response(CANCEL, "Daha sonra", Look::Plain);
    dialog.add_response(OK, "Klasör seç…", Look::Primary);
    let sync = sync.clone();
    let parent: gtk::Widget = parent.clone().upcast();
    let on_done: Done = Rc::new(on_done);
    let present_on = parent.clone();
    dialog.connect_response(move |_, response| match response {
        OK => {
            let on_done = on_done.clone();
            enable(&parent, &sync, move |r| on_done(r));
        }
        "never" => on_never(),
        _ => {}
    });
    dialog.present(Some(&present_on));
}
