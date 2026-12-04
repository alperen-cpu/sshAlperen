//! Küçük, tekrar kullanılan soru pencereleri (ad sor, onay al).

use adw::prelude::*;
use gtk::glib;

const OK: &str = "ok";
const CANCEL: &str = "cancel";

/// Bir ad sorar. `valid` girilen metin için "Tamam" düğmesini açar/kapar;
/// onaylanınca `on_ok` girilen metinle çağrılır.
pub fn ask_name(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    ok_label: &str,
    initial: &str,
    valid: impl Fn(&str) -> bool + 'static,
    on_ok: impl Fn(String) + 'static,
) {
    let entry = gtk::Entry::builder()
        .text(initial)
        .activates_default(true)
        .build();
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .extra_child(&entry)
        .default_response(OK)
        .close_response(CANCEL)
        .build();
    dialog.add_responses(&[(CANCEL, "Vazgeç"), (OK, ok_label)]);
    dialog.set_response_appearance(OK, adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled(OK, valid(initial));
    entry.connect_changed(glib::clone!(
        #[weak]
        dialog,
        move |entry| dialog.set_response_enabled(OK, valid(&entry.text()))
    ));
    dialog.connect_response(
        Some(OK),
        glib::clone!(
            #[weak]
            entry,
            move |_, _| on_ok(entry.text().to_string())
        ),
    );
    dialog.present(Some(parent));
    entry.grab_focus();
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
