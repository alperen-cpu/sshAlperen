//! Eşitleme pencereleri: açma, kapatma onayı, çakışmalar (ADR 0027).
//! Servis `crate::model::SyncService`. Google Drive bağlıysa kullanıcı klasör
//! seçmez: Drive'daki "sshalperen" klasörü kendiliğinden bulunur ya da açılır.

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use domain::Secret;
use gtk::glib;

use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use super::vault_ui::{fields, password_row};
use crate::model::SyncService;
use crate::model::drive::{self, Account};
use crate::model::sync_service::Report;
use domain::sync::Conflict;

const OK: &str = "ok";
const CANCEL: &str = "cancel";
const MANUAL: &str = "manual";
const RETRY: &str = "retry";
const ACCOUNTS: &str = "accounts";

type Done = Rc<dyn Fn(Result<Report, String>)>;

/// Eşitlemenin yazacağı yer.
#[derive(Clone)]
struct Place {
    folder: PathBuf,
    uri: Option<String>,
    /// Kullanıcıya gösterilen ad ("Google Drive › sshalperen" ya da yol).
    label: String,
    /// Drive kendiliğinden seçildiyse "Başka klasör…" önerilir.
    automatic: bool,
}

/// Eşitlemeyi açar: Google Drive'ı bulur, içinde "sshalperen" klasörünü
/// bulur ya da açar, ana parolayı sorar ve ilk turu çalıştırır. Drive yoksa
/// ne yapılacağını anlatır (ya da klasörü kendin seçersin).
pub fn enable(
    parent: &impl IsA<gtk::Widget>,
    sync: &SyncService,
    on_done: impl Fn(Result<Report, String>) + 'static,
) {
    start(parent.clone().upcast(), sync.clone(), Rc::new(on_done));
}

fn start(parent: gtk::Widget, sync: SyncService, on_done: Done) {
    let mut accounts = drive::accounts();
    match accounts.len() {
        0 => no_drive(parent, sync, None, on_done),
        1 => use_drive(parent, sync, accounts.remove(0), on_done),
        _ => pick_account(parent, sync, accounts, on_done),
    }
}

fn use_drive(parent: gtk::Widget, sync: SyncService, account: Account, on_done: Done) {
    glib::spawn_future_local(async move {
        match drive::prepare(&account).await {
            Ok((folder, uri)) => {
                let joining = SyncService::folder_has_envelope(folder.clone()).await;
                let place = Place {
                    folder,
                    uri: Some(uri),
                    label: format!("Google Drive ({}) › {}", account.name, drive::FOLDER),
                    automatic: true,
                };
                ask_password(parent, sync, place, joining, None, on_done);
            }
            Err(e) => no_drive(parent, sync, Some(e), on_done),
        }
    });
}

/// Birden çok Google hesabı ekliyse hangisi.
fn pick_account(parent: gtk::Widget, sync: SyncService, accounts: Vec<Account>, on_done: Done) {
    let dialog = ConfirmDialog::new(
        "⇄",
        Tone::Info,
        "Hangi Google hesabı?",
        "Bu bilgisayarda birden çok Google hesabı var. Eşitleme seçtiğin hesabın \
         Drive'ında “sshalperen” klasörüne yazılır; öbür bilgisayarlarda da aynı \
         hesabı seç.",
    );
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    for (i, account) in accounts.iter().enumerate() {
        let look = if i == 0 { Look::Primary } else { Look::Plain };
        dialog.add_response(&i.to_string(), &account.name, look);
    }
    let present_on = parent.clone();
    dialog.connect_response(move |_, response| {
        if let Some(account) = response.parse::<usize>().ok().and_then(|i| accounts.get(i)) {
            use_drive(
                parent.clone(),
                sync.clone(),
                account.clone(),
                on_done.clone(),
            );
        }
    });
    dialog.present(Some(&present_on));
}

/// Google Drive bulunamadı: ne yapılacağını anlatır.
fn no_drive(parent: gtk::Widget, sync: SyncService, error: Option<String>, on_done: Done) {
    let dialog = ConfirmDialog::new(
        "⇄",
        Tone::Info,
        "Google Drive bulunamadı",
        "Eşitleme Google Drive'ındaki “sshalperen” klasörü üzerinden olur; klasörü \
         uygulama kendisi açar. Önce GNOME Ayarlar › Çevrim İçi Hesaplar'dan Google \
         hesabını ekle (“Dosyalar” açık kalsın), sonra “Yeniden dene”ye bas.\n\n\
         Nextcloud ya da Syncthing kullanıyorsan o klasörü kendin seçebilirsin.",
    );
    dialog.set_error(error.as_deref());
    let accounts_app = drive::online_accounts();
    dialog.add_response(MANUAL, "Klasörü kendim seçeceğim…", Look::Plain);
    dialog.add_response(RETRY, "Yeniden dene", Look::Plain);
    if accounts_app.is_some() {
        dialog.add_response(ACCOUNTS, "Çevrim İçi Hesaplar'ı aç", Look::Primary);
    } else {
        dialog.set_default_response(RETRY);
    }
    let present_on = parent.clone();
    dialog.connect_response(move |_, response| match response {
        MANUAL => choose_folder(parent.clone(), sync.clone(), on_done.clone()),
        RETRY => start(parent.clone(), sync.clone(), on_done.clone()),
        ACCOUNTS => {
            if let Some(app) = &accounts_app
                && let Err(e) = app.launch(&[], gtk::gio::AppLaunchContext::NONE)
            {
                tracing::warn!("Çevrim İçi Hesaplar açılamadı: {e}");
            }
        }
        _ => {}
    });
    dialog.present(Some(&present_on));
}

/// Klasörü kullanıcı seçer (Nextcloud, Syncthing ya da Drive'da başka klasör).
fn choose_folder(parent: gtk::Widget, sync: SyncService, on_done: Done) {
    let dialog = gtk::FileDialog::builder()
        .title("Eşitleme klasörünü seç (Nextcloud, Syncthing, Drive…)")
        .accept_label("Seç")
        .modal(true)
        .build();
    let root = parent.root().and_downcast::<gtk::Window>();
    dialog.select_folder(root.as_ref(), gtk::gio::Cancellable::NONE, move |result| {
        let Ok(file) = result else {
            return;
        };
        let Some(folder) = file.path() else {
            return;
        };
        // Ağ klasörü (ör. Google Drive) sonraki açılışlarda bununla bağlanır.
        let place = Place {
            label: folder.display().to_string(),
            folder,
            uri: Some(file.uri().to_string()),
            automatic: false,
        };
        let (parent, sync, on_done) = (parent.clone(), sync.clone(), on_done.clone());
        glib::spawn_future_local(async move {
            let joining = SyncService::folder_has_envelope(place.folder.clone()).await;
            ask_password(parent, sync, place, joining, None, on_done);
        });
    });
}

fn ask_password(
    parent: gtk::Widget,
    sync: SyncService,
    place: Place,
    joining: bool,
    error: Option<String>,
    on_done: Done,
) {
    let name = &place.label;
    let (heading, body, field, action) = if joining {
        (
            "Eşitlemeye katıl",
            format!(
                "{name} içinde başka bir bilgisayarın eşitlemesi var. Hostlar, \
                 parçacıklar ve kasa birleştirilir; aynı kayıtta klasördeki sürüm kazanır."
            ),
            "Eşitlemeyi açan bilgisayarın ana parolası",
            "Katıl",
        )
    } else {
        (
            "Eşitlemeyi aç",
            format!(
                "Hostlar, parçacıklar ve kasa {name} içine şifreli yazılır. Öbür \
                 bilgisayarlarda eşitlemeyi açıp bu ana parolayı girersin."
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
    if place.automatic {
        dialog.add_response(MANUAL, "Başka klasör…", Look::Plain);
    }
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
        if response == MANUAL {
            choose_folder(parent.clone(), sync.clone(), on_done.clone());
            return;
        }
        if response != OK {
            return;
        }
        let secret = Secret::new(password.text().as_str());
        password.set_text("");
        dialog.set_response_enabled(OK, false);
        let (parent, sync, place, on_done) =
            (parent.clone(), sync.clone(), place.clone(), on_done.clone());
        glib::spawn_future_local(async move {
            match sync
                .enable(place.folder.clone(), place.uri.clone(), secret)
                .await
            {
                // Bu klasörle açılamadı (ör. parola yanlış): yeniden sor.
                Err(e) if sync.sync_settings().folder.as_deref() != place.folder.to_str() => {
                    ask_password(parent, sync, place, joining, Some(e), on_done);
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
    let fate = match &conflict.winner {
        Some(device) => format!("{} bilgisayarında değiştirildi", sync.peer_title(device)),
        None => "başka bilgisayarda silindi".to_string(),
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
