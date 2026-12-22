//! Eşitleme pencereleri: açma, kapatma onayı, çakışmalar (ADR 0027, 0028).
//! Servis `crate::model::SyncService`. Açarken klasör sorulmaz: Google ile
//! giriş yapılır, her şey Drive'ın görünmeyen uygulama alanına gider.
//! Nextcloud ya da Syncthing için klasör seçmek ikinci yol olarak durur.

use std::rc::Rc;

use adw::prelude::*;
use domain::Secret;
use gtk::{gio, glib};

use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use super::vault_ui::{fields, password_row};
use crate::model::SyncService;
use crate::model::gdrive;
use crate::model::sync_service::{Report, Target};
use domain::sync::Conflict;

const OK: &str = "ok";
const CANCEL: &str = "cancel";
const MANUAL: &str = "manual";

type Done = Rc<dyn Fn(Result<Report, String>)>;

/// Eşitlemeyi açar: Google ile giriş (bu derlemede yoksa klasör seçimi),
/// ana parola, ilk tur.
pub fn enable(
    parent: &impl IsA<gtk::Widget>,
    sync: &SyncService,
    on_done: impl Fn(Result<Report, String>) + 'static,
) {
    let parent: gtk::Widget = parent.clone().upcast();
    let on_done: Done = Rc::new(on_done);
    if gdrive::is_available() {
        sign_in(parent, sync.clone(), on_done);
    } else {
        choose_folder(parent, sync.clone(), on_done);
    }
}

/// Tarayıcıda Google girişi; beklerken pencere ne olduğunu söyler.
fn sign_in(parent: gtk::Widget, sync: SyncService, on_done: Done) {
    let cancel = gio::Cancellable::new();
    let dialog = ConfirmDialog::new(
        "⇄",
        Tone::Info,
        "Google ile giriş",
        "Tarayıcıda Google'ın giriş sayfası açılıyor. Hesabını seç ve izin ver, \
         sonra buraya dön.\n\nsshAlperen yalnızca Drive'daki kendi gizli alanını \
         görür; öbür dosyalarına erişemez. Oraya yazılan her şey ana parolanla \
         şifrelidir.",
    );
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    dialog.add_response(MANUAL, "Klasör seç (Nextcloud, Syncthing)…", Look::Plain);
    dialog.set_default_response(CANCEL);
    let (cancel_c, parent_c, sync_c, done_c) = (
        cancel.clone(),
        parent.clone(),
        sync.clone(),
        on_done.clone(),
    );
    dialog.connect_response(move |_, response| {
        cancel_c.cancel();
        if response == MANUAL {
            choose_folder(parent_c.clone(), sync_c.clone(), done_c.clone());
        }
    });
    dialog.present(Some(&parent));
    glib::spawn_future_local(async move {
        let result = gdrive::sign_in(&cancel).await;
        if cancel.is_cancelled() {
            return;
        }
        cancel.cancel();
        dialog.close();
        let signed = match result {
            Ok(signed) => signed,
            Err(e) => return on_done(Err(e)),
        };
        let label = format!("Google Drive ({})", signed.account);
        let target = Target::Drive {
            drive: signed.drive,
            refresh: signed.refresh,
            account: signed.account,
        };
        match SyncService::has_envelope(&target).await {
            Ok(joining) => ask_password(parent, sync, target, label, joining, None, on_done),
            Err(e) => on_done(Err(e)),
        }
    });
}

/// Klasörü kullanıcı seçer (Nextcloud, Syncthing…).
fn choose_folder(parent: gtk::Widget, sync: SyncService, on_done: Done) {
    let dialog = gtk::FileDialog::builder()
        .title("Eşitleme klasörünü seç (Nextcloud, Syncthing…)")
        .accept_label("Seç")
        .modal(true)
        .build();
    let root = parent.root().and_downcast::<gtk::Window>();
    dialog.select_folder(root.as_ref(), gio::Cancellable::NONE, move |result| {
        let Ok(file) = result else {
            return;
        };
        let Some(path) = file.path() else {
            return;
        };
        let label = format!("“{}”", path.display());
        // Ağ klasörü sonraki açılışlarda bu adresle bağlanır.
        let target = Target::Folder {
            path,
            uri: Some(file.uri().to_string()),
        };
        let (parent, sync, on_done) = (parent.clone(), sync.clone(), on_done.clone());
        glib::spawn_future_local(async move {
            match SyncService::has_envelope(&target).await {
                Ok(joining) => ask_password(parent, sync, target, label, joining, None, on_done),
                Err(e) => on_done(Err(e)),
            }
        });
    });
}

/// Eşitleme bu yerde açık mı?
fn is_active(sync: &SyncService, target: &Target) -> bool {
    let settings = sync.sync_settings();
    settings.is_enabled()
        && match target {
            Target::Drive { account, .. } => settings.drive_account.as_ref() == Some(account),
            Target::Folder { path, .. } => settings.folder.as_deref() == path.to_str(),
        }
}

fn ask_password(
    parent: gtk::Widget,
    sync: SyncService,
    target: Target,
    label: String,
    joining: bool,
    error: Option<String>,
    on_done: Done,
) {
    let (heading, body, field, action) = if joining {
        (
            "Eşitlemeye katıl",
            format!(
                "{label} içinde başka bir bilgisayarın eşitlemesi var. Hostlar, \
                 parçacıklar ve kasa birleştirilir; aynı kayıtta oradaki sürüm kazanır."
            ),
            "Eşitlemeyi açan bilgisayarın ana parolası",
            "Katıl",
        )
    } else {
        (
            "Eşitlemeyi aç",
            format!(
                "Hostlar, parçacıklar ve kasa {label} içine şifreli yazılır; her gün \
                 genel yedek de alınır. Öbür bilgisayarlarda aynı yolla girip bu ana \
                 parolayı girersin."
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
        let (parent, sync, target, label, on_done) = (
            parent.clone(),
            sync.clone(),
            target.clone(),
            label.clone(),
            on_done.clone(),
        );
        glib::spawn_future_local(async move {
            match sync.enable(target.clone(), secret).await {
                // Açılamadı (ör. parola yanlış): yeniden sor.
                Err(e) if !is_active(&sync, &target) => {
                    ask_password(parent, sync, target, label, joining, Some(e), on_done);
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
        "Hostlar, parçacıklar ve kasa bu bilgisayarda olduğu gibi kalır. Bu \
         bilgisayarın eşitleme dosyası silinir, Google oturumu kapanır; öbür \
         bilgisayarlar eşitlemeye devam eder.",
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
