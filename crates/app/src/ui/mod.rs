//! Arayüz bileşenleri. Her bileşen kendi dosyasında, GObject alt sınıfı olarak;
//! düzeni `resources/ui/<ad>.ui` şablonunda.

mod dialogs;
mod group_card;
mod home;
mod host_card;
mod host_editor;
mod key_card;
mod keychain_page;
mod palette;
mod preferences;
mod terminal_page;
mod vault_ui;
mod window;

pub use window::Window;
