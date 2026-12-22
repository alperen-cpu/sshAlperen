//! Kasa pencereleri: oluşturma, kilit açma, ana parolayı değiştirme, yedekleme.
//! Kasa servisi `crate::model::VaultService`, kurallar ADR 0007.

use std::rc::Rc;

use adw::prelude::*;
use domain::Secret;
use gtk::glib;
use store::vault::MIN_PASSWORD_CHARS;

use super::confirm_dialog::{ConfirmDialog, Look, Tone};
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

pub(crate) fn password_row(title: &str) -> adw::PasswordEntryRow {
    adw::PasswordEntryRow::builder()
        .title(title)
        .activates_default(true)
        .build()
}

/// Her alan ayrı çerçeveli kutu (tuvalde .fld).
pub(crate) fn fields(rows: &[&adw::PasswordEntryRow]) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["dialog-fields"])
        .build();
    for row in rows {
        list.append(*row);
    }
    list
}

/// Parola gücü çubuğu (`domain::vault::password_strength`), ilk alanı izler.
fn strength_bar(row: &adw::PasswordEntryRow) -> gtk::LevelBar {
    let bar = gtk::LevelBar::builder()
        .min_value(0.0)
        .max_value(4.0)
        .mode(gtk::LevelBarMode::Continuous)
        .css_classes(["password-strength"])
        .build();
    // Hazır eşik renkleri yerine kendi sınıflarımız (CSS'te).
    for name in [
        gtk::LEVEL_BAR_OFFSET_LOW,
        gtk::LEVEL_BAR_OFFSET_HIGH,
        gtk::LEVEL_BAR_OFFSET_FULL,
    ] {
        bar.remove_offset_value(Some(name));
    }
    bar.add_offset_value("weak", 1.0);
    bar.add_offset_value("fair", 2.0);
    bar.add_offset_value("good", 4.0);
    bar.update_property(&[gtk::accessible::Property::Label("Parola gücü")]);
    row.connect_changed(glib::clone!(
        #[weak]
        bar,
        move |row| bar.set_value(f64::from(domain::vault::password_strength(&row.text())))
    ));
    bar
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
        !vault.exists(),
        reason.map(str::to_string),
        skip_label.map(str::to_string),
        None,
        Rc::new(on_done),
    );
}

/// Ekran görüntüsü için (`devtools`): kilit açma (hatalı) ya da oluşturma.
pub(crate) fn show_sample(parent: &impl IsA<gtk::Widget>, vault: &VaultService, create: bool) {
    let error = (!create).then(|| "Ana parola yanlış.".to_string());
    show(
        parent.as_ref().clone(),
        vault.clone(),
        create,
        None,
        Some("Kasasız devam et".into()),
        error,
        Rc::new(|_| {}),
    );
}

fn show(
    parent: gtk::Widget,
    vault: VaultService,
    create: bool,
    reason: Option<String>,
    skip_label: Option<String>,
    error: Option<String>,
    on_done: Rc<dyn Fn(Outcome)>,
) {
    let (heading, tone, mut body, ok_label, first) = if create {
        (
            "Kasa oluştur",
            Tone::Accent,
            "Parola ve anahtarlar bu ana parolayla şifrelenir (Argon2id + \
             XChaCha20-Poly1305). Unutursan geri getirilemez."
                .to_string(),
            "Oluştur",
            password_row(&format!("Ana parola (en az {MIN_PASSWORD_CHARS} karakter)")),
        )
    } else {
        (
            "Kasanın kilidini aç",
            Tone::Warn,
            "Kayıtlı parolalar ve anahtarlar için ana parolayı gir.".to_string(),
            "Kilidi aç",
            password_row("Ana parola"),
        )
    };
    let second = password_row("Ana parola (tekrar)");
    if let Some(reason) = &reason {
        body = format!("{reason}\n\n{body}");
    }
    let dialog = ConfirmDialog::new("⚿", tone, heading, &body);
    let rows: Vec<&adw::PasswordEntryRow> = if create {
        vec![&first, &second]
    } else {
        vec![&first]
    };
    dialog.add_extra(&fields(&rows));
    if create {
        dialog.add_extra(&strength_bar(&first));
    }
    dialog.set_error(error.as_deref());
    let remember = adw::SwitchRow::builder()
        .title("Bu bilgisayarda hatırla")
        .subtitle("GNOME Anahtarlığı'nda saklanır; oturum açınca sorulmaz")
        .active(true)
        .build();
    let plain = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["dialog-plain"])
        .build();
    plain.append(&remember);
    dialog.add_after(&plain);
    // "Kasasız devam et" varsa "Vazgeç"in yerini alır; Esc yine vazgeçer.
    match &skip_label {
        Some(skip) => dialog.add_response(SKIP, skip, Look::Plain),
        None => dialog.add_response(CANCEL, "Vazgeç", Look::Plain),
    }
    dialog.add_response(OK, ok_label, Look::Primary);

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

    dialog.set_focus(Some(&first));
    let present_on = parent.clone();
    dialog.connect_response(move |_, response| match response {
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
                    Err(e) => show(parent, vault, create, reason, skip, Some(e), on_done),
                }
            });
        }
        SKIP => on_done(Outcome::Skipped),
        _ => on_done(Outcome::Cancelled),
    });
    dialog.present(Some(&present_on));
}

/// Ana parolayı değiştirir (kasa açıkken). Şu anki parola da sorulur;
/// yanlışsa pencere hatayla yeniden açılır. `on_changed` yalnızca başarıda.
pub fn change_password(
    parent: &impl IsA<gtk::Widget>,
    vault: &VaultService,
    on_changed: impl Fn() + 'static,
) {
    show_change(
        parent.clone().upcast(),
        vault.clone(),
        None,
        Rc::new(on_changed),
    );
}

fn show_change(
    parent: gtk::Widget,
    vault: VaultService,
    error: Option<String>,
    on_changed: Rc<dyn Fn()>,
) {
    let current = password_row("Şu anki ana parola");
    let first = password_row("Yeni ana parola");
    let second = password_row("Yeni ana parola (tekrar)");
    let dialog = ConfirmDialog::new(
        "✎",
        Tone::Neutral,
        "Ana parolayı değiştir",
        &format!("Kasa yeni parolayla yeniden şifrelenir. En az {MIN_PASSWORD_CHARS} karakter."),
    );
    dialog.add_extra(&fields(&[&current, &first, &second]));
    dialog.set_error(error.as_deref());
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    dialog.add_response(OK, "Değiştir", Look::Primary);
    dialog.set_response_enabled(OK, false);
    for row in [&current, &first, &second] {
        row.connect_changed(glib::clone!(
            #[weak]
            dialog,
            #[weak]
            current,
            #[weak]
            first,
            #[weak]
            second,
            move |_| {
                let a = first.text();
                dialog.set_response_enabled(
                    OK,
                    !current.text().is_empty()
                        && a.chars().count() >= MIN_PASSWORD_CHARS
                        && a == second.text(),
                );
            }
        ));
    }
    dialog.set_focus(Some(&current));
    let present_on = parent.clone();
    dialog.connect_response(move |_, response| {
        if response != OK {
            return;
        }
        let old = Secret::new(current.text().as_str());
        let password = Secret::new(first.text().as_str());
        for row in [&current, &first, &second] {
            row.set_text("");
        }
        let (parent, vault, on_changed) = (parent.clone(), vault.clone(), on_changed.clone());
        glib::spawn_future_local(async move {
            match vault.change_password(old, password).await {
                Ok(()) => on_changed(),
                Err(e) => show_change(parent, vault, Some(e), on_changed),
            }
        });
    });
    dialog.present(Some(&present_on));
}

/// Kasayı yedekler (ADR 0018): kaydedilecek yer sorulur, kasa dosyası olduğu
/// gibi (şifreli) kopyalanır. `on_result` başarıda yedeğin yolunu alır.
pub fn backup(
    parent: &impl IsA<gtk::Widget>,
    vault: &VaultService,
    on_result: impl FnOnce(Result<std::path::PathBuf, String>) + 'static,
) {
    if !vault.exists() {
        on_result(Err("Henüz kasa yok".into()));
        return;
    }
    let date = glib::DateTime::now_local()
        .and_then(|d| d.format("%Y-%m-%d"))
        .map(|d| format!("-{d}"))
        .unwrap_or_default();
    let dialog = gtk::FileDialog::builder()
        .title("Kasayı yedekle")
        .accept_label("Yedekle")
        .initial_name(format!("sshalperen-kasa{date}.bin"))
        .modal(true)
        .build();
    let root = parent.root().and_downcast::<gtk::Window>();
    let vault = vault.clone();
    dialog.save(root.as_ref(), gtk::gio::Cancellable::NONE, move |result| {
        let Some(path) = result.ok().and_then(|f| f.path()) else {
            return;
        };
        glib::spawn_future_local(async move {
            let result = vault.backup(path.clone()).await.map(|()| path);
            on_result(result);
        });
    });
}

/// Yedekten geri yükler (ADR 0018 eki): dosya seçilir, yedeğin ana parolası
/// sorulur (yanlışsa pencere hatayla yeniden açılır). Mevcut kasa
/// `vault.bin.onceki` olarak saklanır. `on_restored` yalnızca başarıda.
pub fn restore(
    parent: &impl IsA<gtk::Widget>,
    vault: &VaultService,
    on_restored: impl Fn() + 'static,
) {
    let dialog = gtk::FileDialog::builder()
        .title("Kasa yedeğini seç")
        .accept_label("Seç")
        .modal(true)
        .build();
    let root = parent.root().and_downcast::<gtk::Window>();
    let parent: gtk::Widget = parent.clone().upcast();
    let vault = vault.clone();
    let on_restored: Rc<dyn Fn()> = Rc::new(on_restored);
    dialog.open(root.as_ref(), gtk::gio::Cancellable::NONE, move |result| {
        if let Some(path) = result.ok().and_then(|f| f.path()) {
            show_restore(parent, vault, path, None, on_restored);
        }
    });
}

fn show_restore(
    parent: gtk::Widget,
    vault: VaultService,
    path: std::path::PathBuf,
    error: Option<String>,
    on_restored: Rc<dyn Fn()>,
) {
    let password = password_row("Yedeğin ana parolası");
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let body = if vault.exists() {
        format!(
            "“{name}” kasanın yerine geçer. Şu anki kasa silinmez, \
             vault.bin.onceki olarak saklanır."
        )
    } else {
        format!("Kasa “{name}” yedeğinden oluşturulur.")
    };
    let dialog = ConfirmDialog::new("⇧", Tone::Warn, "Yedekten geri yükle", &body);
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
        let (parent, vault, path, on_restored) = (
            parent.clone(),
            vault.clone(),
            path.clone(),
            on_restored.clone(),
        );
        glib::spawn_future_local(async move {
            match vault.restore(path.clone(), secret).await {
                Ok(()) => on_restored(),
                Err(e) => show_restore(parent, vault, path, Some(e), on_restored),
            }
        });
    });
    dialog.present(Some(&present_on));
}
