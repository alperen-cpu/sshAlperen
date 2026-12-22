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
