//! Arayüz bileşenleri. Her bileşen kendi dosyasında, GObject alt sınıfı olarak;
//! düzeni `resources/ui/<ad>.ui` şablonunda.

mod ai_banner;
mod ai_hosts;
mod backup_ui;
mod batched;
mod columns_layout;
mod confirm_dialog;
mod dialogs;
mod file_pane;
mod group_card;
mod home;
mod host_card;
mod host_editor;
mod host_grid;
mod key_adoption;
mod key_card;
mod key_editor;
mod keychain_page;
mod logs_page;
mod menus;
mod name_dialog;
mod palette;
mod preferences;
mod search_layout;
mod session_group;
mod sftp_page;
mod snippet_presets_dialog;
mod snippets_page;
mod snippets_popover;
pub(crate) mod sync_intro;
mod sync_ui;
mod tab_strip;
mod terminal_page;
mod update_banner;
mod vault_ui;
mod window;

pub use window::Window;

/// Duman testi için (`devtools`): kasa kilitliyken açılamayan bileşenlerin
/// şablonlarını yükler; şablon kodla uyuşmazsa burada patlar.
pub(crate) fn load_hidden_templates() {
    let _ = gtk::glib::Object::new::<key_editor::KeyEditor>();
    let _ = gtk::glib::Object::new::<snippets_page::SnippetsPage>();
    let _ = gtk::glib::Object::new::<logs_page::LogsPage>();
    let _ = gtk::glib::Object::new::<name_dialog::NameDialog>();
    let _ = gtk::glib::Object::new::<snippet_presets_dialog::SnippetPresetsDialog>();
    let _ = gtk::glib::Object::new::<sync_intro::SyncIntro>();
    tracing::info!("gizli şablonlar yüklendi");
}
