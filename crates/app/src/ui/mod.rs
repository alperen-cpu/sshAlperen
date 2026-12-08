//! Arayüz bileşenleri. Her bileşen kendi dosyasında, GObject alt sınıfı olarak;
//! düzeni `resources/ui/<ad>.ui` şablonunda.

mod dialogs;
mod file_pane;
mod group_card;
mod home;
mod host_card;
mod host_editor;
mod key_card;
mod key_editor;
mod keychain_page;
mod palette;
mod preferences;
mod session_group;
mod sftp_page;
mod terminal_page;
mod vault_ui;
mod window;

pub use window::Window;

/// Duman testi için (`devtools`): kasa kilitliyken açılamayan bileşenlerin
/// şablonlarını yükler; şablon kodla uyuşmazsa burada patlar.
pub(crate) fn load_hidden_templates() {
    let _ = gtk::glib::Object::new::<key_editor::KeyEditor>();
    tracing::info!("gizli şablonlar yüklendi");
}
