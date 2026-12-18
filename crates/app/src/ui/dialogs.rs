//! Küçük, tekrar kullanılan soru pencereleri (ad sor, onay al).

use adw::prelude::*;

const OK: &str = "ok";
const CANCEL: &str = "cancel";

/// Bir ad sorar (`NameDialog`). `valid` girilen metin için onay düğmesini
/// açar/kapar; onaylanınca `on_ok` girilen metinle çağrılır.
pub fn ask_name(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    ok_label: &str,
    initial: &str,
    valid: impl Fn(&str) -> bool + 'static,
    on_ok: impl Fn(String) + 'static,
) {
    super::name_dialog::NameDialog::new(heading, body, ok_label, initial, valid, on_ok)
        .present(Some(parent));
}

/// Geri alınamaz bir işlem için onay ister.
pub fn confirm(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    action_label: &str,
    on_confirm: impl Fn() + 'static,
) {
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .default_response(CANCEL)
        .close_response(CANCEL)
        .build();
    dialog.add_responses(&[(CANCEL, "Vazgeç"), (OK, action_label)]);
    dialog.set_response_appearance(OK, adw::ResponseAppearance::Destructive);
    dialog.connect_response(Some(OK), move |_, _| on_confirm());
    dialog.present(Some(parent));
}
