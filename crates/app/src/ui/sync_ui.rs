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
        let Ok(file) = result else {
            return;
        };
        let Some(folder) = file.path() else {
            return;
        };
        // Ağ klasörü (ör. Google Drive) sonraki açılışlarda bununla bağlanır.
        let uri = Some(file.uri().to_string());
        let (parent, sync, on_done) = (parent.clone(), sync.clone(), on_done.clone());
        glib::spawn_future_local(async move {
            let joining = SyncService::folder_has_envelope(folder.clone()).await;
            ask_password(parent, sync, folder, uri, joining, None, on_done);
        });
    });
}

fn ask_password(
    parent: gtk::Widget,
    sync: SyncService,
    folder: PathBuf,
    uri: Option<String>,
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
        let (parent, sync, folder, uri, on_done) = (
            parent.clone(),
            sync.clone(),
            folder.clone(),
            uri.clone(),
            on_done.clone(),
        );
        glib::spawn_future_local(async move {
            match sync.enable(folder.clone(), uri.clone(), secret).await {
                // Bu klasörle açılamadı (ör. parola yanlış): yeniden sor.
                Err(e) if sync.sync_settings().folder.as_deref() != folder.to_str() => {
                    ask_password(parent, sync, folder, uri, joining, Some(e), on_done);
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
