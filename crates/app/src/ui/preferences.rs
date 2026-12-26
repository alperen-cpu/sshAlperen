//! Tercihler penceresi. Düzen `resources/ui/preferences.ui` içindedir.
//!
//! Solda bölüm listesi, sağda bütün bölümler tek sayfada: listeden seçince
//! sayfa o bölüme kayar, kaydırınca listede görünen bölüm seçili olur.
//!
//! Pencere ayarları kendisi tutmaz: açılışta `SettingsService`ten okur, her
//! değişikliği hemen `update()` ile servise iletir. Uygulama ve kayıt servisin işidir.

use std::cell::OnceCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::settings::{ColorScheme, SessionLogSettings, TerminalSettings, VaultSettings};
use gtk::{glib, pango};

use super::{sync_ui, vault_ui};
use crate::model::gdrive;
use crate::model::{SettingsService, SyncService, VaultService};

/// Kaydırma geçmişi düğmelerinin adımı.
const SCROLLBACK_STEP: u32 = 1000;

/// Renk şeması düğmelerinin sırası (`preferences.ui` ile aynı).
const COLOR_SCHEMES: [ColorScheme; 3] =
    [ColorScheme::System, ColorScheme::Light, ColorScheme::Dark];

/// Sistem yazı tipinden özel yazı tipine geçerken başlangıç değeri.
const DEFAULT_FONT: &str = "Monospace 11";

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/preferences.ui")]
    pub struct PreferencesDialog {
        #[template_child]
        pub not_persistent_banner: TemplateChild<gtk::Label>,
        #[template_child]
        pub section_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub version_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub scroller: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub sections: TemplateChild<gtk::Box>,
        #[template_child]
        pub appearance_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub terminal_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub hosts_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub vault_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub updates_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub ai_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub ai_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub ai_hosts_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub ai_setup_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub ai_copy_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub sync_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub sync_folder_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub sync_folder_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub sync_status_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub sync_now_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub sync_devices_row: TemplateChild<adw::ExpanderRow>,
        /// Bilgisayarlar listesinin satırları ve gösterilen liste.
        pub device_rows: std::cell::RefCell<Vec<adw::ActionRow>>,
        pub shown_peers: std::cell::RefCell<Option<Vec<crate::model::sync_service::Peer>>>,
        #[template_child]
        pub sync_conflicts_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub sync_conflicts_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub sync_off_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub sync_off_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub vault_state_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub vault_state_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub vault_password_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub vault_password_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub vault_remember_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub vault_forget_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub backup_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub backup_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub restore_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub auto_lock_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub confirm_paste_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub session_log_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub session_log_keep_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub session_log_open_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub scheme_system: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub scheme_light: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub scheme_dark: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub system_font_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub font_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub font_button: TemplateChild<gtk::FontDialogButton>,
        #[template_child]
        pub font_dialog: TemplateChild<gtk::FontDialog>,
        #[template_child]
        pub scrollback_less: TemplateChild<gtk::Button>,
        #[template_child]
        pub scrollback_entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub scrollback_more: TemplateChild<gtk::Button>,
        #[template_child]
        pub check_updates_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub reachability_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub share_connections_row: TemplateChild<adw::SwitchRow>,

        pub service: OnceCell<SettingsService>,
        pub vault: OnceCell<VaultService>,
        pub sync: OnceCell<SyncService>,
        pub scrollback: std::cell::Cell<u32>,
        /// Listeden seçilince kaydırma sürerken kaydırma olayı seçimi değiştirmesin.
        pub scrolling_to: std::cell::Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreferencesDialog {
        const NAME: &'static str = "SshAlperenPreferencesDialog";
        type Type = super::PreferencesDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for PreferencesDialog {}
    impl WidgetImpl for PreferencesDialog {}
    impl AdwDialogImpl for PreferencesDialog {}
}

glib::wrapper! {
    pub struct PreferencesDialog(ObjectSubclass<imp::PreferencesDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PreferencesDialog {
    pub fn new(service: &SettingsService, vault: &VaultService, sync: &SyncService) -> Self {
        let dialog: Self = glib::Object::new();
        let _ = dialog.imp().service.set(service.clone());
        let _ = dialog.imp().vault.set(vault.clone());
        let _ = dialog.imp().sync.set(sync.clone());
        dialog.setup_font_filter();
        dialog.setup_sections();
        // Önce mevcut değerler, sonra olay bağlama: yükleme değişiklik sayılmasın.
        dialog.load_values();
        dialog.connect_handlers();
        dialog.setup_vault();
        dialog.setup_sync();
        dialog
    }

    fn vault(&self) -> &VaultService {
        self.imp()
            .vault
            .get()
            .expect("PreferencesDialog::new kasayı ayarlar")
    }

    /// Bildirim, tercihlerin açıldığı pencerede gösterilir.
    fn toast(&self, msg: &str) {
        if let Some(win) = self.root().and_downcast::<super::window::Window>() {
            win.toast(msg);
        }
    }

    /// KASA bölümü: durum (oluştur / kilidi aç / kilitle), ana parola,
    /// anahtarlıkta hatırlanıyorsa "Unut".
    fn setup_vault(&self) {
        let imp = self.imp();
        self.vault().connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.sync_vault()
        ));
        imp.vault_state_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let vault = dialog.vault().clone();
                if vault.is_unlocked() {
                    vault.lock();
                } else {
                    vault_ui::unlock(&dialog, &vault, None, None, |_| {});
                }
            }
        ));
        imp.vault_password_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let target = dialog.clone();
                vault_ui::change_password(&dialog, dialog.vault(), move || {
                    target.toast("Ana parola değiştirildi");
                });
            }
        ));
        imp.vault_forget_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    dialog,
                    async move {
                        match dialog.vault().forget_remembered().await {
                            Ok(()) => {
                                dialog.toast(
                                    "Ana parola artık hatırlanmıyor; bir sonraki açılışta sorulacak",
                                );
                                dialog.sync_vault();
                            }
                            Err(e) => dialog.toast(&format!("Anahtarlıktan silinemedi: {e}")),
                        }
                    }
                ));
            }
        ));
        self.sync_vault();
    }

    fn sync_vault(&self) {
        let imp = self.imp();
        let vault = self.vault();
        let (state, button) = if !vault.is_available() {
            ("Bu ortamda kullanılamıyor", None)
        } else if !vault.exists() {
            ("Henüz oluşturulmadı", Some("Oluştur…"))
        } else if vault.is_unlocked() {
            ("Açık", Some("Kilitle"))
        } else {
            ("Kilitli", Some("Kilidi aç…"))
        };
        imp.vault_state_row.set_subtitle(state);
        imp.vault_state_button.set_visible(button.is_some());
        imp.vault_state_button.set_label(button.unwrap_or_default());
        imp.vault_password_row.set_sensitive(vault.is_unlocked());
        let remembered = vault.is_remembered();
        imp.vault_remember_row.set_subtitle(if remembered {
            "Ana parola GNOME Anahtarlığı'nda; oturum açınca sorulmaz"
        } else {
            "Hatırlanmıyor; kilidi açarken “Bu bilgisayarda hatırla”yı seç"
        });
        imp.vault_forget_button.set_visible(remembered);
    }

    fn sync(&self) -> &SyncService {
        self.imp()
            .sync
            .get()
            .expect("PreferencesDialog::new eşitlemeyi ayarlar")
    }

    /// EŞİTLEME bölümü (ADR 0027): klasör, durum ve "Şimdi eşitle", kapatma.
    fn setup_sync(&self) {
        let imp = self.imp();
        self.sync().connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.refresh_sync()
        ));
        self.vault().connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.refresh_sync()
        ));
        imp.sync_folder_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let owner = dialog.clone();
                sync_ui::enable(&dialog, dialog.sync(), move |result| {
                    owner.sync_finished(result);
                });
            }
        ));
        imp.sync_now_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                glib::spawn_future_local(async move {
                    let result = dialog.sync().sync_now().await;
                    dialog.sync_finished(result);
                });
            }
        ));
        imp.backup_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let target = dialog.clone();
                super::backup_ui::backup(&dialog, dialog.sync(), move |msg| target.toast(msg));
            }
        ));
        imp.restore_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let target = dialog.clone();
                super::backup_ui::restore(&dialog, dialog.sync(), dialog.vault(), move |msg| {
                    target.toast(msg);
                });
            }
        ));
        imp.sync_conflicts_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| sync_ui::conflicts(&dialog, dialog.sync())
        ));
        imp.sync_off_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let owner = dialog.clone();
                sync_ui::disable(&dialog, dialog.sync(), move || {
                    owner.toast("Eşitleme kapatıldı");
                });
            }
        ));
        self.refresh_sync();
    }

    fn sync_finished(&self, result: Result<crate::model::sync_service::Report, String>) {
        match result {
            Ok(report) if report.conflicts > 0 => self.toast(&format!(
                "Eşitlendi; {} değişikliğin yerine başka bilgisayarın daha yeni sürümü geçti",
                report.conflicts
            )),
            Ok(_) => self.toast("Eşitlendi"),
            // Hata durum satırında; yeni hatayı pencere de bildirir.
            Err(_) => {}
        }
    }

    fn refresh_sync(&self) {
        let imp = self.imp();
        let sync = self.sync();
        let settings = sync.sync_settings();
        let enabled = settings.is_enabled();
        let unlocked = self.vault().is_unlocked();
        imp.sync_folder_row
            .set_title(if settings.uses_drive() || !enabled {
                "Google Drive"
            } else {
                "Klasör"
            });
        imp.sync_folder_row
            .set_subtitle(&glib::markup_escape_text(&match (
                &settings.drive_account,
                &settings.folder,
            ) {
                (Some(account), _) if enabled => account.clone(),
                (None, Some(folder)) if enabled => folder.clone(),
                _ if gdrive::is_available() => {
                    "Kapalı — Google ile giriş yap; klasör seçmezsin".to_string()
                }
                _ => "Kapalı — Nextcloud ya da Syncthing klasörü seç".to_string(),
            }));
        imp.sync_folder_button
            .set_label(match (enabled, gdrive::is_available()) {
                (true, _) => "Değiştir…",
                (false, true) => "Google ile giriş yap",
                (false, false) => "Klasör seç…",
            });
        imp.sync_folder_button
            .set_sensitive(unlocked && !sync.is_running());
        imp.sync_status_row.set_visible(enabled);
        imp.sync_off_row.set_visible(enabled);
        imp.sync_devices_row.set_visible(enabled);
        // Genel yedek: eşitleme açıksa klasöre (konum sorulmaz), değilse dosyaya.
        imp.backup_row.set_subtitle(&if enabled {
            let last = settings
                .last_backup
                .map(|t| format!("Son yedek: {}", format_time(t)))
                .unwrap_or_else(|| "Henüz yedek yok".into());
            format!(
                "Hostlar, parçacıklar ve kasa her gün şifreli yedeklenir ({}; 3 gün \
                 saklanır, sonra silinir). {last}",
                sync.backup_place()
            )
        } else {
            "Hostlar, parçacıklar ve kasa tek şifreli dosyaya yedeklenir. Eşitleme \
             açılınca yedekler her gün Drive'a kendiliğinden alınır."
                .to_string()
        });
        imp.backup_button.set_label(if enabled {
            "Şimdi yedekle"
        } else {
            "Yedekle…"
        });
        imp.backup_button.set_sensitive(unlocked);
        imp.restore_button.set_sensitive(unlocked);
        self.refresh_devices();
        let conflicts = sync.conflict_count();
        imp.sync_conflicts_row.set_visible(enabled && conflicts > 0);
        imp.sync_conflicts_row.set_subtitle(&format!(
            "{conflicts} kayıtta başka bilgisayarın daha yeni sürümü geçerli oldu"
        ));
        imp.sync_conflicts_button.set_sensitive(unlocked);
        let status = if sync.is_running() {
            "Eşitleniyor…".to_string()
        } else if !unlocked {
            "Kasa kilitli; eşitlemek için kilidi aç".to_string()
        } else if let Some(problem) = sync.problem() {
            problem
        } else {
            match settings.last_sync {
                Some(at) => format!("Son eşitleme: {}", format_time(at)),
                None => "Henüz eşitlenmedi".to_string(),
            }
        };
        imp.sync_status_row
            .set_subtitle(&glib::markup_escape_text(&status));
        imp.sync_now_button
            .set_sensitive(enabled && unlocked && !sync.is_running());
        if !unlocked && !enabled {
            imp.sync_folder_row
                .set_subtitle("Kasa kilitli; eşitleme kasayı da taşıdığı için önce kilidi aç");
        }
    }

    /// "Bilgisayarlar": bu bilgisayar başlıkta, öbürleri son değişiklik
    /// anıyla; kullanılmayan bilgisayar listeden kaldırılabilir.
    fn refresh_devices(&self) {
        let imp = self.imp();
        let sync = self.sync();
        let peers = sync.peers();
        let own = sync.own_name();
        imp.sync_devices_row
            .set_subtitle(&glib::markup_escape_text(&match peers.len() {
                0 => format!("Bu bilgisayar: {own} · başka bilgisayar henüz yok"),
                n => format!("Bu bilgisayar: {own} · {n} bilgisayar daha"),
            }));
        if imp.shown_peers.borrow().as_ref() == Some(&peers) {
            return;
        }
        imp.shown_peers.replace(Some(peers.clone()));
        for row in imp.device_rows.take() {
            imp.sync_devices_row.remove(&row);
        }
        imp.sync_devices_row.set_enable_expansion(!peers.is_empty());
        let mut rows = Vec::new();
        for peer in peers {
            let when = if peer.written_at > 0 {
                format!("Son değişiklik: {}", format_time(peer.written_at))
            } else {
                "Son değişiklik bilinmiyor".to_string()
            };
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&peer.title()).as_str())
                .subtitle(&when)
                .build();
            let remove = gtk::Button::builder()
                .label("Kaldır")
                .valign(gtk::Align::Center)
                .css_classes(["prefs-button"])
                .tooltip_text("Artık kullanılmıyorsa listeden kaldır")
                .build();
            let device = peer.device.clone();
            let title = peer.title();
            remove.connect_clicked(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.ask_remove_peer(device.clone(), &title)
            ));
            row.add_suffix(&remove);
            imp.sync_devices_row.add_row(&row);
            rows.push(row);
        }
        imp.device_rows.replace(rows);
    }

    fn ask_remove_peer(&self, device: String, title: &str) {
        let confirm = super::confirm_dialog::ConfirmDialog::new(
            "⇄",
            super::confirm_dialog::Tone::Danger,
            &format!("{title} kaldırılsın mı?"),
            "Bu bilgisayarın eşitleme dosyası klasörden silinir; hostlar ve kasa \
             yerinde kalır. O bilgisayar hâlâ kullanılıyorsa bir sonraki \
             eşitlemesinde listeye geri gelir.",
        );
        confirm.add_response("cancel", "Vazgeç", super::confirm_dialog::Look::Plain);
        confirm.add_response("ok", "Kaldır", super::confirm_dialog::Look::Danger);
        confirm.connect_response(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_, response| {
                if response != "ok" {
                    return;
                }
                let device = device.clone();
                glib::spawn_future_local(async move {
                    if let Err(e) = dialog.sync().remove_peer(&device).await {
                        dialog.toast(&e);
                    }
                });
            }
        ));
        confirm.present(Some(self));
    }

    fn service(&self) -> &SettingsService {
        self.imp()
            .service
            .get()
            .expect("PreferencesDialog::new servisi ayarlar")
    }

    fn scheme_buttons(&self) -> [gtk::ToggleButton; 3] {
        let imp = self.imp();
        [
            imp.scheme_system.get(),
            imp.scheme_light.get(),
            imp.scheme_dark.get(),
        ]
    }

    fn groups(&self) -> [adw::PreferencesGroup; 7] {
        let imp = self.imp();
        [
            imp.appearance_group.get(),
            imp.terminal_group.get(),
            imp.hosts_group.get(),
            imp.vault_group.get(),
            imp.sync_group.get(),
            imp.ai_group.get(),
            imp.updates_group.get(),
        ]
    }

    /// Sol listedeki bölümler: tıklayınca o bölüme kayar; kaydırınca
    /// görünen bölüm seçilir.
    fn setup_sections(&self) {
        let imp = self.imp();
        imp.version_label
            .set_label(&format!("sshAlperen {}", env!("CARGO_PKG_VERSION")));
        // Tuvaldeki gibi simge karakterleri (groups() ile aynı sıra).
        let sections = [
            ("◐", "Görünüm"),
            ("⌨", "Terminal"),
            ("▤", "Hostlar"),
            ("⚿", "Kasa"),
            ("⇄", "Eşitleme ve yedek"),
            ("✦", "Yapay zekâ"),
            ("⇩", "Güncellemeler"),
        ];
        for (glyph, title) in sections {
            let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row_box.append(
                &gtk::Label::builder()
                    .label(glyph)
                    .css_classes(["nav-glyph"])
                    .build(),
            );
            row_box.append(&gtk::Label::new(Some(title)));
            let row = gtk::ListBoxRow::builder()
                .child(&row_box)
                .css_classes(["nav-row"])
                .build();
            imp.section_list.append(&row);
        }
        imp.section_list
            .select_row(imp.section_list.row_at_index(0).as_ref());
        imp.section_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_, row| dialog.scroll_to_section(row.index())
        ));
        imp.scroller
            .vadjustment()
            .connect_value_changed(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.sync_section()
            ));
    }

    /// Bölümün sayfadaki dikey konumu.
    fn section_y(&self, group: &adw::PreferencesGroup) -> f64 {
        group
            .compute_point(&*self.imp().sections, &gtk::graphene::Point::zero())
            .map_or(0.0, |p| f64::from(p.y()))
    }

    /// "Kasa" bölümünü gösterir (yerleşim bitince kaydırılır).
    pub fn show_vault_section(&self) {
        self.show_section(&self.imp().vault_group);
    }

    pub fn show_sync_section(&self) {
        self.show_section(&self.imp().sync_group);
    }

    pub fn show_ai_section(&self) {
        self.show_section(&self.imp().ai_group);
    }

    fn show_section(&self, group: &adw::PreferencesGroup) {
        let index = self
            .groups()
            .iter()
            .position(|g| g == group)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(0);
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move || {
                dialog.scroll_to_section(index);
                let list = &dialog.imp().section_list;
                list.select_row(list.row_at_index(index).as_ref());
            }
        ));
    }

    fn scroll_to_section(&self, index: i32) {
        let Some(group) = usize::try_from(index)
            .ok()
            .and_then(|i| self.groups().get(i).cloned())
        else {
            return;
        };
        let imp = self.imp();
        imp.scrolling_to.set(true);
        let adj = imp.scroller.vadjustment();
        let target = (self.section_y(&group) - 8.0).clamp(0.0, adj.upper() - adj.page_size());
        adj.set_value(target);
        imp.scrolling_to.set(false);
    }

    fn sync_section(&self) {
        let imp = self.imp();
        if imp.scrolling_to.get() {
            return;
        }
        let adj = imp.scroller.vadjustment();
        let groups = self.groups();
        // Sonuna gelindiyse son bölüm; yoksa üstü görünür alanın üstünde kalan son bölüm.
        let index = if adj.value() + adj.page_size() >= adj.upper() - 1.0 {
            groups.len() - 1
        } else {
            groups
                .iter()
                .rposition(|g| self.section_y(g) <= adj.value() + 24.0)
                .unwrap_or(0)
        };
        let row = imp
            .section_list
            .row_at_index(i32::try_from(index).unwrap_or(0));
        if imp.section_list.selected_row() != row {
            imp.section_list.select_row(row.as_ref());
        }
    }

    /// Yazı tipi seçicide yalnızca eş aralıklı yazı tipleri listelensin.
    fn setup_font_filter(&self) {
        let filter = gtk::CustomFilter::new(|obj| {
            if let Some(family) = obj.downcast_ref::<pango::FontFamily>() {
                family.is_monospace()
            } else if let Some(face) = obj.downcast_ref::<pango::FontFace>() {
                face.family().is_monospace()
            } else {
                true
            }
        });
        self.imp().font_dialog.set_filter(Some(&filter));
    }

    fn load_values(&self) {
        let imp = self.imp();
        let settings = self.service().get();

        imp.not_persistent_banner
            .set_visible(!self.service().is_persistent());

        let scheme_index = COLOR_SCHEMES
            .iter()
            .position(|s| *s == settings.appearance.color_scheme)
            .unwrap_or(0);
        if let Some(button) = self.scheme_buttons().get(scheme_index) {
            button.set_active(true);
        }

        let font = settings.terminal.font.as_deref();
        imp.system_font_row.set_active(font.is_none());
        imp.font_button
            .set_font_desc(&pango::FontDescription::from_string(
                font.unwrap_or(DEFAULT_FONT),
            ));
        imp.system_font_row
            .bind_property("active", &*imp.font_row, "sensitive")
            .invert_boolean()
            .sync_create()
            .build();

        self.show_scrollback(settings.terminal.scrollback_lines);

        imp.check_updates_row.set_active(settings.updates.check);
        imp.reachability_row.set_active(settings.hosts.reachability);
        imp.share_connections_row
            .set_active(settings.hosts.share_connections);
        imp.ai_row.set_active(settings.ai.enabled);
        for row in [&imp.ai_hosts_row, &imp.ai_setup_row] {
            imp.ai_row
                .bind_property("active", &**row, "sensitive")
                .sync_create()
                .build();
        }
        let auto_lock = VaultSettings::AUTO_LOCK_CHOICES
            .iter()
            .position(|m| *m == settings.vault.auto_lock_minutes)
            .unwrap_or(0);
        imp.auto_lock_row
            .set_selected(u32::try_from(auto_lock).unwrap_or(0));
        imp.confirm_paste_row
            .set_active(settings.terminal.confirm_multiline_paste);
        imp.session_log_row.set_active(settings.session_log.enabled);
        let keep = SessionLogSettings::CHOICES
            .iter()
            .position(|d| *d == settings.session_log.keep_days)
            .unwrap_or(1);
        imp.session_log_keep_row
            .set_selected(u32::try_from(keep).unwrap_or(1));
        imp.session_log_row
            .bind_property("active", &*imp.session_log_keep_row, "sensitive")
            .sync_create()
            .build();
    }

    /// Kayıt klasörünü dosya yöneticisinde açar (yoksa oluşturur, `0700`).
    fn open_session_logs(&self) {
        let dir = match store::session_logs::dir() {
            Ok(dir) => dir,
            Err(e) => {
                tracing::warn!("kayıt klasörü bulunamadı: {e}");
                return;
            }
        };
        if let Err(e) = store::secure_fs::ensure_private_dir(&dir) {
            tracing::warn!("kayıt klasörü hazırlanamadı: {e}");
            return;
        }
        let file = gtk::gio::File::for_path(&dir);
        let root = self.root().and_downcast::<gtk::Window>();
        gtk::FileLauncher::new(Some(&file)).launch(
            root.as_ref(),
            gtk::gio::Cancellable::NONE,
            |result| {
                if let Err(e) = result {
                    tracing::warn!("kayıt klasörü açılamadı: {e}");
                }
            },
        );
    }

    fn connect_handlers(&self) {
        let imp = self.imp();

        for (button, scheme) in self.scheme_buttons().into_iter().zip(COLOR_SCHEMES) {
            button.connect_toggled(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |button| {
                    if button.is_active() {
                        dialog
                            .service()
                            .update(|s| s.appearance.color_scheme = scheme);
                    }
                }
            ));
        }

        imp.system_font_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.store_font()
        ));
        imp.font_button.connect_font_desc_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.store_font()
        ));

        imp.check_updates_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let check = row.is_active();
                dialog.service().update(|s| s.updates.check = check);
            }
        ));

        imp.reachability_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let on = row.is_active();
                dialog.service().update(|s| s.hosts.reachability = on);
            }
        ));

        imp.share_connections_row
            .connect_active_notify(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |row| {
                    let on = row.is_active();
                    dialog.service().update(|s| s.hosts.share_connections = on);
                }
            ));

        imp.confirm_paste_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let on = row.is_active();
                dialog
                    .service()
                    .update(|s| s.terminal.confirm_multiline_paste = on);
            }
        ));
        imp.ai_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let on = row.is_active();
                dialog.service().update(|s| s.ai.enabled = on);
            }
        ));
        imp.ai_copy_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let Ok(program) = std::env::current_exe() else {
                    dialog.toast("Programın yeri bulunamadı");
                    return;
                };
                // Kullanıcı terminale yapıştırır; boşluklu yol da çalışsın.
                let program = glib::shell_quote(program);
                dialog.clipboard().set_text(&format!(
                    "claude mcp add --scope user sshalperen -- {} mcp",
                    program.to_string_lossy()
                ));
                dialog.toast("Komut kopyalandı; terminale yapıştır");
            }
        ));
        imp.session_log_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let on = row.is_active();
                dialog.service().update(|s| s.session_log.enabled = on);
            }
        ));
        imp.session_log_keep_row
            .connect_selected_notify(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |row| {
                    let days = usize::try_from(row.selected())
                        .ok()
                        .and_then(|i| SessionLogSettings::CHOICES.get(i).copied())
                        .unwrap_or(30);
                    dialog.service().update(|s| s.session_log.keep_days = days);
                }
            ));
        imp.session_log_open_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.open_session_logs()
        ));

        imp.auto_lock_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let minutes = usize::try_from(row.selected())
                    .ok()
                    .and_then(|i| VaultSettings::AUTO_LOCK_CHOICES.get(i).copied())
                    .unwrap_or(0);
                dialog
                    .service()
                    .update(|s| s.vault.auto_lock_minutes = minutes);
            }
        ));

        // − / + bin satır; kutuya yazılan sayı Enter'da ya da kutudan
        // çıkınca alınır.
        imp.scrollback_less.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let lines = dialog
                    .imp()
                    .scrollback
                    .get()
                    .saturating_sub(SCROLLBACK_STEP);
                dialog.set_scrollback(lines);
            }
        ));
        imp.scrollback_more.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let lines = dialog
                    .imp()
                    .scrollback
                    .get()
                    .saturating_add(SCROLLBACK_STEP);
                dialog.set_scrollback(lines);
            }
        ));
        imp.scrollback_entry.connect_activate(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.take_scrollback_entry()
        ));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.take_scrollback_entry()
        ));
        imp.scrollback_entry.add_controller(focus);
    }

    fn show_scrollback(&self, lines: u32) {
        let imp = self.imp();
        imp.scrollback.set(lines);
        imp.scrollback_entry.set_text(&lines.to_string());
        imp.scrollback_less.set_sensitive(lines > 0);
        imp.scrollback_more
            .set_sensitive(lines < TerminalSettings::MAX_SCROLLBACK);
    }

    fn set_scrollback(&self, lines: u32) {
        let lines = lines.min(TerminalSettings::MAX_SCROLLBACK);
        self.show_scrollback(lines);
        // Servis ayrıca sınırlar.
        self.service()
            .update(|s| s.terminal.scrollback_lines = lines);
    }

    /// Kutudaki sayı; sayı değilse eski değer geri yazılır.
    fn take_scrollback_entry(&self) {
        let imp = self.imp();
        match imp.scrollback_entry.text().trim().parse::<u32>() {
            Ok(lines) if lines != imp.scrollback.get() => self.set_scrollback(lines),
            _ => self.show_scrollback(imp.scrollback.get()),
        }
    }

    /// Anahtar ve yazı tipi seçicinin birleşik durumunu ayara yazar.
    fn store_font(&self) {
        let imp = self.imp();
        let font = if imp.system_font_row.is_active() {
            None
        } else {
            imp.font_button
                .font_desc()
                .map(|desc| desc.to_str().to_string())
        };
        self.service().update(|s| s.terminal.font = font);
    }
}

/// Unix saniyesini yerel saatle "22.12.2026 14:05" biçiminde yazar.
pub(crate) fn format_time(at: u64) -> String {
    i64::try_from(at)
        .ok()
        .and_then(|t| glib::DateTime::from_unix_local(t).ok())
        .and_then(|d| d.format("%d.%m.%Y %H:%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}
