//! Küçük, tekrar kullanılan soru pencereleri (ad sor, onay al).

use adw::prelude::*;

use super::confirm_dialog::{ConfirmDialog, Look, Tone};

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

/// Geri alınamaz bir işlem için onay ister (kırmızı ✕ kutusu, kırmızı düğme).
pub fn confirm(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    action_label: &str,
    on_confirm: impl Fn() + 'static,
) {
    let dialog = ConfirmDialog::new("✕", Tone::Danger, heading, body);
    dialog.add_response(CANCEL, "Vazgeç", Look::Plain);
    dialog.add_response(OK, action_label, Look::Danger);
    dialog.connect_response(move |_, response| {
        if response == OK {
            on_confirm();
        }
    });
    dialog.present(Some(parent));
}
