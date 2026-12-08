//! Kasa pencereleri: oluşturma, kilit açma, ana parolayı değiştirme.
//! Kasa servisi `crate::model::VaultService`, kurallar ADR 0007.

use std::rc::Rc;

use adw::prelude::*;
use domain::Secret;
use gtk::glib;
use store::vault::MIN_PASSWORD_CHARS;

use crate::model::VaultService;

const OK: &str = "ok";
const CANCEL: &str = "cancel";
const SKIP: &str = "skip";

/// Kilit açmanın sonucu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Unlocked,
    /// Kullanıcı "kasasız devam et"i seçti.
    Skipped,
    Cancelled,
}

fn password_row(title: &str) -> adw::PasswordEntryRow {
    adw::PasswordEntryRow::builder()
        .title(title)
        .activates_default(true)
        .build()
}

fn boxed(rows: &[&adw::PasswordEntryRow]) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    for row in rows {
        list.append(*row);
    }
    list
}

/// Kasa kilitliyse kilidi açar; hiç yoksa oluşturur. `reason` pencerede
/// gösterilir; `skip_label` verilirse kasasız devam etme seçeneği eklenir.
pub fn unlock(
    parent: &impl IsA<gtk::Widget>,
    vault: &VaultService,
    reason: Option<&str>,
    skip_label: Option<&str>,
    on_done: impl Fn(Outcome) + 'static,
) {
    if vault.is_unlocked() {
        on_done(Outcome::Unlocked);
        return;
    }
    show(
        parent.as_ref().clone(),
        vault.clone(),
        reason.map(str::to_string),
        skip_label.map(str::to_string),
        None,
        Rc::new(on_done),
    );
}

fn show(
    parent: gtk::Widget,
    vault: VaultService,
    reason: Option<String>,
    skip_label: Option<String>,
    error: Option<String>,
    on_done: Rc<dyn Fn(Outcome)>,
) {
    let create = !vault.exists();
    let first = password_row("Ana parola");
    let second = password_row("Ana parola (tekrar)");
    let (heading, mut body, ok_label) = if create {
        (
            "Kasa oluştur",
            "Parolalar ve SSH anahtarları bu ana parolayla şifrelenip yalnızca bu \
             bilgisayarda saklanır. Ana parolayı unutursan kasadakiler kurtarılamaz."
                .to_string(),
            "Oluştur",
        )
    } else {
        (
            "Kasanın kilidini aç",
            "Kayıtlı parolalar ve anahtarlar için ana parolayı gir.".to_string(),
            "Kilidi aç",
        )
    };
    if let Some(reason) = &reason {
        body = format!("{reason}\n\n{body}");
    }
    if let Some(error) = &error {
        body = format!("{error}\n\n{body}");
    }
    let rows: Vec<&adw::PasswordEntryRow> = if create {
        vec![&first, &second]
    } else {
        vec![&first]
    };
    let list = boxed(&rows);
    let remember = adw::SwitchRow::builder()
        .title("Bu bilgisayarda hatırla")
        .subtitle(
            "Ana parola GNOME Anahtarlığı'nda saklanır; oturum açtığında kasa sorulmadan açılır",
        )
        .active(true)
        .build();
    list.append(&remember);
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(&body)
        .extra_child(&list)
        .default_response(OK)
        .close_response(CANCEL)
        .build();
    dialog.add_response(CANCEL, "Vazgeç");
    if let Some(skip) = &skip_label {
        dialog.add_response(SKIP, skip);
    }
    dialog.add_response(OK, ok_label);
    dialog.set_response_appearance(OK, adw::ResponseAppearance::Suggested);

    let valid = glib::clone!(
        #[weak]
        first,
        #[weak]
        second,
        #[upgrade_or]
        false,
        move || {
            let a = first.text();
            if create {
                a.chars().count() >= MIN_PASSWORD_CHARS && a == second.text()
            } else {
                !a.is_empty()
            }
        }
    );
    dialog.set_response_enabled(OK, valid());
    let valid = Rc::new(valid);
    for row in &rows {
        row.connect_changed(glib::clone!(
            #[weak]
            dialog,
            #[strong]
            valid,
            move |_| dialog.set_response_enabled(OK, valid())
        ));
    }
    if create {
        second.set_title(&format!(
            "Ana parola (tekrar; en az {MIN_PASSWORD_CHARS} karakter)"
        ));
    }

    let focus = first.clone();
    let present_on = parent.clone();
    dialog.connect_response(None, move |_, response| match response {
        OK => {
            let password = Secret::new(first.text().as_str());
            first.set_text("");
            second.set_text("");
            let remember = remember.is_active();
            let (parent, vault, reason, skip, on_done) = (
                parent.clone(),
                vault.clone(),
                reason.clone(),
                skip_label.clone(),
                on_done.clone(),
            );
            glib::spawn_future_local(async move {
                match vault.unlock(password.clone()).await {
                    Ok(()) => {
                        if remember && let Err(e) = vault.remember(&password).await {
                            tracing::warn!("ana parola anahtarlığa kaydedilemedi: {e}");
                        }
                        on_done(Outcome::Unlocked);
                    }
                    Err(e) => show(parent, vault, reason, skip, Some(e), on_done),
                }
            });
        }
        SKIP => on_done(Outcome::Skipped),
        _ => on_done(Outcome::Cancelled),
    });
    dialog.present(Some(&present_on));
    focus.grab_focus();
}

/// Ana parolayı değiştirir (kasa açıkken).
pub fn change_password(
    parent: &impl IsA<gtk::Widget>,
    vault: &VaultService,
    on_result: impl Fn(Result<(), String>) + 'static,
) {
    let first = password_row("Yeni ana parola");
    let second = password_row("Yeni ana parola (tekrar)");
    let dialog = adw::AlertDialog::builder()
        .heading("Ana parolayı değiştir")
        .body(format!(
            "Kasa yeni parolayla yeniden şifrelenir. En az {MIN_PASSWORD_CHARS} karakter."
        ))
        .extra_child(&boxed(&[&first, &second]))
        .default_response(OK)
        .close_response(CANCEL)
        .build();
    dialog.add_responses(&[(CANCEL, "Vazgeç"), (OK, "Değiştir")]);
    dialog.set_response_appearance(OK, adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled(OK, false);
    for row in [&first, &second] {
        row.connect_changed(glib::clone!(
            #[weak]
            dialog,
            #[weak]
            first,
            #[weak]
            second,
            move |_| {
                let a = first.text();
                dialog.set_response_enabled(
                    OK,
                    a.chars().count() >= MIN_PASSWORD_CHARS && a == second.text(),
                );
            }
        ));
    }
    let vault = vault.clone();
    let on_result = Rc::new(on_result);
    dialog.connect_response(Some(OK), move |_, _| {
        let password = Secret::new(first.text().as_str());
        first.set_text("");
        second.set_text("");
        let (vault, on_result) = (vault.clone(), on_result.clone());
        glib::spawn_future_local(async move {
            on_result(vault.change_password(password).await);
        });
    });
    dialog.present(Some(parent));
}
