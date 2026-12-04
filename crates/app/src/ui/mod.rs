//! Arayüz bileşenleri. Her bileşen kendi dosyasında, GObject alt sınıfı olarak;
//! düzeni `resources/ui/<ad>.ui` şablonunda.

mod home;
mod host_card;
mod palette;
mod preferences;
mod terminal_page;
mod window;

pub use window::Window;
