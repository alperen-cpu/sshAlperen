//! Genel yedek pencereleri (ADR 0018 eki): yedek alma ve geri yükleme.
//!
//! Eşitleme açıksa yedekler eşitlemenin yerine (Google Drive ya da klasör)
//! alınır, konum sorulmaz; geri yüklerken oradaki yedekler listelenir.
//! Kapalıysa önce Google ile giriş önerilir, istenirse dosyaya kaydedilir.
//! Eski biçimdeki (yalnızca kasa) yedekler de geri yüklenir.

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use domain::Secret;
use gtk::glib;

use super::confirm_dialog::{ConfirmDialog, Look, Tone};
use super::vault_ui::{fields, password_row};
use crate::model::gdrive;
use crate::model::remote::BackupItem;
use crate::model::sync_service::stamp_text;
use crate::model::{SyncService, VaultService};

const OK: &str = "ok";
const CANCEL: &str = "cancel";

type Notify = Rc<dyn Fn(&str)>;

/// Yedek alır: eşitleme açıksa oraya; kapalıysa Google ile giriş önerilir
/// (sonra yedekler her gün kendiliğinden alınır) ya da dosyaya kaydedilir.
pub fn backup(parent: &impl IsA<gtk::Widget>, sync: &SyncService, notify: impl Fn(&str) + 'static) {
    let sync = sync.clone();
    let notify: Notify = Rc::new(notify);
    if sync.is_enabled() {
        glib::spawn_future_local(async move {
            match sync.backup_now().await {
                Ok(()) => notify(&format!("Yedek alındı: {}", sync.backup_place())),
                Err(e) => notify(&e),
            }
        });
        return;
    }
    let parent: gtk::Widget = parent.clone().upcast();
    if !gdrive::is_available() {
        save_to_file(parent, sync, notify);
        return;
    }
    let dialog = ConfirmDialog::new(
        "⇧",
        Tone::Info,
        "Google Drive'a yedekle",
        "Google ile giriş yaparsan hostlar, parçacıklar ve kasa ana parolanla \
         şifrelenip Drive'ına gider; her gün kendiliğinden yedek alınır ve öbür \
         bilgisayarlarınla eşitlenir. Hiçbir klasör seçmezsin.",
    );
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    dialog.add_response("file", "Dosyaya kaydet…", Look::Plain);
    dialog.add_response(OK, "Google ile giriş yap", Look::Primary);
    let present_on = parent.clone();
    dialog.connect_response(move |_, response| match response {
        OK => {
            let notify = notify.clone();
            super::sync_ui::enable(&parent, &sync, move |result| match result {
                Ok(_) => notify("Eşitleme açıldı; ilk yedek Google Drive'a alınıyor"),
                Err(e) => notify(&e),
            });
        }
        "file" => save_to_file(parent.clone(), sync.clone(), notify.clone()),
        _ => {}
    });
    dialog.present(Some(&present_on));
}

fn save_to_file(parent: gtk::Widget, sync: SyncService, notify: Notify) {
    let date = glib::DateTime::now_local()
        .and_then(|d| d.format("%Y-%m-%d"))
        .map(|d| format!("-{d}"))
        .unwrap_or_default();
    let dialog = gtk::FileDialog::builder()
        .title("Yedekle")
        .accept_label("Yedekle")
        .initial_name(format!("sshalperen-yedek{date}.bak"))
        .modal(true)
        .build();
    let root = parent.root().and_downcast::<gtk::Window>();
    dialog.save(root.as_ref(), gtk::gio::Cancellable::NONE, move |result| {
        let Some(path) = result.ok().and_then(|f| f.path()) else {
            return;
        };
        let (sync, notify) = (sync.clone(), notify.clone());
        glib::spawn_future_local(async move {
            match sync.backup_to_file(path).await {
                Ok(()) => notify("Yedek alındı (açmak için şu anki ana parola gerekir)"),
                Err(e) => notify(&e),
            }
        });
    });
}

/// Geri yükleme: eşitleme açıksa klasördeki yedekler listelenir, değilse
/// dosya seçilir.
pub fn restore(
    parent: &impl IsA<gtk::Widget>,
    sync: &SyncService,
    vault: &VaultService,
    notify: impl Fn(&str) + 'static,
) {
    let notify: Notify = Rc::new(notify);
    if !vault.is_unlocked() {
        notify("Önce kasanın kilidini aç");
        return;
    }
    let parent: gtk::Widget = parent.clone().upcast();
    let (sync, vault) = (sync.clone(), vault.clone());
    if !sync.is_enabled() {
        choose_file(parent, sync, vault, notify);
        return;
    }
    glib::spawn_future_local(async move {
        let stored = sync.list_backups().await;
        let dialog = ConfirmDialog::new(
            "⇧",
            Tone::Warn,
            "Yedekten geri yükle",
            &if stored.is_empty() {
                format!(
                    "{} içinde henüz yedek yok. Yedekler günde bir kendiliğinden \
                     alınır; bir yedek dosyasını da seçebilirsin.",
                    sync.backup_place()
                )
            } else {
                "Kayıtlı yedekler (en yeni üstte). Bir yedek dosyasını da seçebilirsin.".to_string()
            },
        );
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["dialog-fields"])
            .build();
        for item in &stored {
            let row = adw::ActionRow::builder()
                .title(stamp_text(&item.stamp))
                .subtitle(item.place_title())
                .build();
            let pick = gtk::Button::builder()
                .label("Seç")
                .valign(gtk::Align::Center)
                .css_classes(["prefs-button"])
                .build();
            let (item_c, parent_c, sync_c, notify_c) =
                (item.clone(), parent.clone(), sync.clone(), notify.clone());
            pick.connect_clicked(glib::clone!(
                #[weak]
                dialog,
                move |_| {
                    dialog.close();
                    open_item(
                        parent_c.clone(),
                        sync_c.clone(),
                        item_c.clone(),
                        notify_c.clone(),
                    );
                }
            ));
            row.add_suffix(&pick);
            list.append(&row);
        }
        if !stored.is_empty() {
            dialog.add_extra(
                &gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::Never)
                    .propagate_natural_height(true)
                    .max_content_height(280)
                    .child(&list)
                    .build(),
            );
        }
        dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
        dialog.add_response("file", "Dosyadan seç…", Look::Plain);
        let present_on = parent.clone();
        dialog.connect_response(move |_, response| {
            if response == "file" {
                choose_file(parent.clone(), sync.clone(), vault.clone(), notify.clone());
            }
        });
        dialog.present(Some(&present_on));
    });
}

fn choose_file(parent: gtk::Widget, sync: SyncService, vault: VaultService, notify: Notify) {
    let dialog = gtk::FileDialog::builder()
        .title("Yedeği seç")
        .accept_label("Seç")
        .modal(true)
        .build();
    let root = parent.root().and_downcast::<gtk::Window>();
    dialog.open(root.as_ref(), gtk::gio::Cancellable::NONE, move |result| {
        if let Some(path) = result.ok().and_then(|f| f.path()) {
            open_file(
                parent.clone(),
                sync.clone(),
                vault.clone(),
                path,
                notify.clone(),
            );
        }
    });
}

/// Kayıtlı bir yedek (Drive ya da eşitleme klasörü).
fn open_item(parent: gtk::Widget, sync: SyncService, item: BackupItem, notify: Notify) {
    glib::spawn_future_local(async move {
        match sync.read_backup_item(&item).await {
            Ok(bytes) if store::backup::is_bundle(&bytes) => {
                ask_password(parent, sync, bytes, None, notify)
            }
            Ok(_) => notify("Bu dosya bir sshAlperen yedeği değil"),
            Err(e) => notify(&e),
        }
    });
}

/// Dosyanın biçimine göre: genel yedek ya da eski kasa yedeği.
fn open_file(
    parent: gtk::Widget,
    sync: SyncService,
    vault: VaultService,
    path: PathBuf,
    notify: Notify,
) {
    glib::spawn_future_local(async move {
        let bytes = match SyncService::read_backup(path.clone()).await {
            Ok(b) => b,
            Err(e) => return notify(&e),
        };
        if store::backup::is_bundle(&bytes) {
            ask_password(parent, sync, bytes, None, notify);
        } else if store::vault::is_vault_file(&bytes) {
            let done = notify.clone();
            super::vault_ui::restore_vault_file(&parent, &vault, path, move || {
                done("Kasa yedekten geri yüklendi");
            });
        } else {
            notify("Bu dosya bir sshAlperen yedeği değil");
        }
    });
}

fn ask_password(
    parent: gtk::Widget,
    sync: SyncService,
    bytes: Vec<u8>,
    error: Option<String>,
    notify: Notify,
) {
    let others = if sync.is_enabled() {
        " Eşitleme açık: öbür bilgisayarlar da bu hâle döner."
    } else {
        ""
    };
    let password = password_row("Yedeğin alındığı andaki ana parola");
    let dialog = ConfirmDialog::new(
        "⇧",
        Tone::Warn,
        "Yedekten geri yükle",
        &format!(
            "Hostlar, parçacıklar ve kasa bu yedekteki hâline döner; sonradan \
             eklenenler kalkar.{others} Şu anki hâl önce bu bilgisayara yedeklenir."
        ),
    );
    dialog.add_extra(&fields(&[&password]));
    dialog.set_error(error.as_deref());
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    dialog.add_response(OK, "Geri yükle", Look::Primary);
    dialog.set_response_enabled(OK, false);
    password.connect_changed(glib::clone!(
        #[weak]
        dialog,
        move |row| dialog.set_response_enabled(OK, !row.text().is_empty())
    ));
    dialog.set_focus(Some(&password));
    let present_on = parent.clone();
    dialog.connect_response(move |_, response| {
        if response != OK {
            return;
        }
        let secret = Secret::new(password.text().as_str());
        password.set_text("");
        let (parent, sync, bytes, notify) =
            (parent.clone(), sync.clone(), bytes.clone(), notify.clone());
        glib::spawn_future_local(async move {
            match SyncService::open_backup(bytes.clone(), secret).await {
                Err(e) => ask_password(parent, sync, bytes, Some(e), notify),
                Ok(bundle) => {
                    let when = super::preferences::format_time(bundle.created_at);
                    match sync.restore_backup(bundle).await {
                        Ok(()) => notify(&format!("{when} tarihli yedek geri yüklendi")),
                        Err(e) => notify(&e),
                    }
                }
            }
        });
    });
    dialog.present(Some(&present_on));
}
