//! Host ekleme/düzenleme paneli; ana sayfada sağdan kayarak açılır (Termius
//! gibi). Düzen `resources/ui/host-editor.ui`. Kapatılınca `closed`, config
//! hostu uygulamaya aktarılınca `open-saved` sinyali verir; paneli yerleştiren
//! `HomePage`dir.
//!
//! - Yeni host ve kayıtlı host: tüm alanlar düzenlenir; kayıt `hosts.toml`a
//!   gider (ADR 0005). Parola ve anahtarlıktan seçilen anahtar şifreli kasaya
//!   yazılır (ADR 0007); kasa kilitliyse bu alanlar yerine kilit açma görünür.
//!   Anahtar parolası: anahtarlıktaki anahtarda anahtarın kendisine, anahtar
//!   dosyasında hostun kasa kaydına yazılır.
//! - `~/.ssh/config` hostu: bağlantı bilgileri salt okunur gösterilir
//!   (ADR 0004); grup, etiket ve favori değişir. "Uygulamaya aktar" ile
//!   kayıtlı hosta dönüştürülüp tamamen düzenlenebilir.
//! - Doğrulama `domain::HostDraft::validate` ve ad tiplerinin işidir; pencere
//!   hatalı alanı işaretler ve Kaydet düğmesini kapatır.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{
    Connection, Destination, DraftField, GroupName, HostDraft, HostEntry, HostKey, HostMeta, KeyId,
    SavedId, Secret, SessionSpec, TagName, format_tags, parse_tags,
};
use gtk::glib::subclass::Signal;
use gtk::{gio, glib};

use super::host_card::{os_badge, tag_color_class};
use super::{dialogs, vault_ui};
use crate::model::{LibraryService, VaultService};

/// Neyin düzenlendiği.
#[derive(Debug, Clone)]
pub enum EditTarget {
    /// Yeni host; grubun içinden açıldıysa o grup önceden seçilir.
    New(Option<GroupName>),
    Saved(SavedId),
    Config(HostEntry),
}

impl EditTarget {
    fn key(&self) -> Option<HostKey> {
        match self {
            EditTarget::New(_) => None,
            EditTarget::Saved(id) => Some(HostKey::Saved(*id)),
            EditTarget::Config(entry) => Some(HostKey::Config(entry.alias.clone())),
        }
    }
}

/// Formun doğrulanmış hali.
struct Valid {
    /// Config hostlarında `None` (bağlantı bilgisi değişmez).
    connection: Option<Connection>,
    meta: HostMeta,
    /// Kasa açıksa kasaya yazılacaklar; kilitliyse `None` (dokunulmaz).
    secrets: Option<Secrets>,
}

struct Secrets {
    password: Option<Secret>,
    key: Option<KeyId>,
    /// Seçili anahtarın (anahtarlık ya da dosya) parolası.
    key_passphrase: Option<Secret>,
}

/// Anahtar seçimi.
#[derive(Debug, Clone, PartialEq, Eq)]
enum KeyChoice {
    None,
    Vault(KeyId),
    /// Diskteki anahtar dosyası (yol).
    File,
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/host-editor.ui")]
    pub struct HostEditor {
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub avatar_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub connection_group: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub error_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub error_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub config_note_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub config_name_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub config_name_value: TemplateChild<gtk::Label>,
        #[template_child]
        pub config_address_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub config_address_value: TemplateChild<gtk::Label>,
        #[template_child]
        pub config_userport_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub config_userport_value: TemplateChild<gtk::Label>,
        #[template_child]
        pub address_line_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub preview_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub label_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub hostname_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub user_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub port_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub preview_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub preview_caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub auth_group: TemplateChild<gtk::Box>,
        #[template_child]
        pub method_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub method_password: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub method_vault: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub method_file: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub vault_locked_row: TemplateChild<gtk::Box>,
        #[template_child]
        pub vault_unlock_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub password_row: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub key_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub key_passphrase_row: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub import_group: TemplateChild<gtk::Box>,
        #[template_child]
        pub import_row: TemplateChild<gtk::Button>,
        #[template_child]
        pub identity_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub identity_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub jump_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub group_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub new_group_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub tags_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub forwards_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub forwards_note: TemplateChild<gtk::Label>,
        #[template_child]
        pub tags_preview_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub tags_preview: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub favorite_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub danger_group: TemplateChild<gtk::Box>,
        #[template_child]
        pub delete_row: TemplateChild<gtk::Button>,
        /// Etiket çiplerinin sonundaki "ekle, Enter" girişi (koddan kurulur).
        pub tag_input: OnceCell<gtk::Text>,

        pub library: OnceCell<LibraryService>,
        pub vault: OnceCell<VaultService>,
        pub target: OnceCell<EditTarget>,
        /// "Kopyasını oluştur": yeni host bu hostun bilgileriyle doldurulur
        /// (bağlantı, etiketler, yönlendirmeler, kasadaki parola/anahtar).
        pub copy_of: OnceCell<EditTarget>,
        /// "Anahtarlık" yönteminde anahtar seçeneklerindeki kasa anahtarları.
        pub vault_keys: RefCell<Vec<KeyId>>,
        /// Kimlik alanları kasadan dolduruldu mu (kilit açıkken bir kez).
        pub secrets_filled: Cell<bool>,
        /// Grup seçeneklerindeki gruplar (ilk seçenek "Grupsuz", son seçenek "Yeni grup…").
        pub groups: RefCell<Vec<GroupName>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HostEditor {
        const NAME: &'static str = "SshAlperenHostEditor";
        type Type = super::HostEditor;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HostEditor {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    // Panel kapanmak istiyor (kaydedildi, vazgeçildi, silindi).
                    Signal::builder("closed").build(),
                    // Config hostu aktarıldı: bu kayıtlı host düzenlenmeli.
                    Signal::builder("open-saved")
                        .param_types([u64::static_type()])
                        .build(),
                ]
            })
        }
    }
    impl WidgetImpl for HostEditor {}
    impl BinImpl for HostEditor {}
}

glib::wrapper! {
    pub struct HostEditor(ObjectSubclass<imp::HostEditor>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl HostEditor {
    pub fn new(library: &LibraryService, vault: &VaultService, target: EditTarget) -> Self {
        Self::build(library, vault, target, None)
    }

    /// Yeni host, `source`un (kayıtlı ya da config hostu) kopyası olarak.
    pub fn new_copy(
        library: &LibraryService,
        vault: &VaultService,
        source: EditTarget,
        group: Option<GroupName>,
    ) -> Self {
        Self::build(library, vault, EditTarget::New(group), Some(source))
    }

    fn build(
        library: &LibraryService,
        vault: &VaultService,
        target: EditTarget,
        copy_of: Option<EditTarget>,
    ) -> Self {
        let editor: Self = glib::Object::new();
        let imp = editor.imp();
        let _ = imp.library.set(library.clone());
        let _ = imp.vault.set(vault.clone());
        if let Some(source) = copy_of {
            let _ = imp.copy_of.set(source);
        }
        editor.fill(&target);
        let _ = imp.target.set(target);
        editor.fill_secrets();
        editor.connect_signals();
        vault.connect_changed(glib::clone!(
            #[weak]
            editor,
            move |_| {
                editor.fill_secrets();
                editor.revalidate();
            }
        ));
        editor.revalidate();
        editor
    }

    fn vault(&self) -> &VaultService {
        self.imp().vault.get().expect("new() servisi ayarlar")
    }

    fn set_subtitle(&self, subtitle: &str) {
        let label = &self.imp().subtitle_label;
        label.set_label(subtitle);
        label.set_visible(!subtitle.is_empty());
    }

    fn set_title(&self, title: &str) {
        self.imp().title_label.set_label(title);
    }

    /// Paneli kapatır (ana sayfa gizler).
    pub fn close(&self) {
        self.emit_by_name::<()>("closed", &[]);
    }

    pub fn connect_closed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("closed", false, glib::closure_local!(move |e: &Self| f(e)))
    }

    pub fn connect_open_saved<F: Fn(&Self, SavedId) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "open-saved",
            false,
            glib::closure_local!(move |e: &Self, id: u64| f(e, id)),
        )
    }

    /// Yeni host formunu yazılan adresle doldurur ("Bu adresi host olarak
    /// kaydet"). Adres `Destination::parse_address`'ten geçmiştir.
    pub fn prefill(&self, dest: &Destination) {
        let Destination::Address { user, host, port } = dest else {
            return;
        };
        let imp = self.imp();
        imp.label_row.set_text(host.as_str());
        imp.hostname_row.set_text(host.as_str());
        imp.user_row
            .set_text(user.as_ref().map(|u| u.as_str()).unwrap_or(""));
        imp.port_row
            .set_text(&port.map(|p| p.to_string()).unwrap_or_default());
    }

    /// İlk alana odaklanır (panel açılınca).
    pub fn focus_first(&self) {
        let imp = self.imp();
        if imp.label_row.is_editable() {
            imp.label_row.grab_focus();
        } else {
            self.tag_input().grab_focus();
        }
    }

    /// Kimlik doğrulama alanları: kasa kilitliyse kilit açma satırı; açıksa
    /// parola ve anahtar seçimi (kasadaki değerlerle, bir kez doldurulur).
    fn fill_secrets(&self) {
        let imp = self.imp();
        let vault = self.vault();
        let data = vault.data();
        imp.vault_locked_row
            .set_visible(data.is_none() && vault.is_available());
        imp.vault_unlock_button.set_label(if vault.exists() {
            "Kilidi aç"
        } else {
            "Kasa oluştur"
        });
        imp.password_row.set_visible(data.is_some());
        imp.method_row.set_visible(data.is_some());
        let Some(data) = data else {
            imp.secrets_filled.set(false);
            self.update_method_rows();
            return;
        };
        if imp.secrets_filled.replace(true) {
            return;
        }
        self.load_key_options(&data);

        let credential = self
            .secrets_key()
            .and_then(|k| data.credential(&k).cloned());
        if let Some(password) = credential.as_ref().and_then(|c| c.password.as_ref()) {
            imp.password_row.set_text(password.expose());
        }
        let choice = match credential.and_then(|c| c.key) {
            Some(id) => KeyChoice::Vault(id),
            None if !imp.identity_row.text().trim().is_empty() => KeyChoice::File,
            None => KeyChoice::None,
        };
        self.set_key_choice(&choice);
        self.refresh_passphrase_row();
    }

    /// Anahtar seçenekleri: Yok, anahtarlıktaki anahtarlar, Anahtar dosyası.
    fn load_key_options(&self, data: &domain::VaultData) {
        let imp = self.imp();
        let keys: Vec<(KeyId, String)> = data
            .keys()
            .iter()
            .map(|k| (k.id.clone(), format!("{} · {}", k.label(), k.algorithm)))
            .collect();
        let mut labels: Vec<String> = keys.iter().map(|(_, l)| l.clone()).collect();
        if labels.is_empty() {
            labels.push("Anahtarlıkta anahtar yok".to_string());
        }
        imp.key_row.set_sensitive(!keys.is_empty());
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        imp.key_row.set_model(Some(&gtk::StringList::new(&labels)));
        imp.vault_keys
            .replace(keys.into_iter().map(|(id, _)| id).collect());
    }

    /// Anahtar parolası satırı: seçili anahtarın kayıtlı parolasıyla doldurulur.
    fn refresh_passphrase_row(&self) {
        let imp = self.imp();
        let row = &imp.key_passphrase_row;
        let Some(data) = self.vault().data().filter(|_| imp.method_row.is_visible()) else {
            row.set_visible(false);
            return;
        };
        let saved = match self.key_choice() {
            KeyChoice::None => {
                row.set_visible(false);
                row.set_text("");
                return;
            }
            KeyChoice::Vault(id) => {
                row.set_title("Anahtar parolası (anahtarlıktaki anahtara kaydedilir)");
                data.key(&id).and_then(|k| k.passphrase.clone())
            }
            KeyChoice::File => {
                row.set_title("Anahtar dosyasının parolası (varsa; bu hosta kaydedilir)");
                self.secrets_key()
                    .and_then(|k| data.credential(&k).and_then(|c| c.key_passphrase.clone()))
            }
        };
        row.set_text(saved.as_ref().map_or("", Secret::expose));
        row.set_visible(true);
    }

    /// Seçili yöntem ve anahtar. Kasa kilitliyken yöntem seçilemez: yalnızca
    /// anahtar dosyası alanı vardır.
    fn key_choice(&self) -> KeyChoice {
        let imp = self.imp();
        if !imp.method_row.is_visible() || imp.method_file.is_active() {
            return KeyChoice::File;
        }
        if !imp.method_vault.is_active() {
            return KeyChoice::None;
        }
        let keys = imp.vault_keys.borrow();
        usize::try_from(imp.key_row.selected())
            .ok()
            .and_then(|i| keys.get(i).cloned())
            .map_or(KeyChoice::None, KeyChoice::Vault)
    }

    fn set_key_choice(&self, choice: &KeyChoice) {
        let imp = self.imp();
        match choice {
            KeyChoice::None => imp.method_password.set_active(true),
            KeyChoice::File => imp.method_file.set_active(true),
            KeyChoice::Vault(id) => {
                let keys = imp.vault_keys.borrow().clone();
                let index = keys.iter().position(|k| k == id).unwrap_or(0);
                imp.key_row.set_selected(u32::try_from(index).unwrap_or(0));
                imp.method_vault.set_active(true);
            }
        }
        self.update_method_rows();
    }

    /// Yönteme göre satırlar: anahtar listesi yalnızca "Anahtarlık"ta, yol
    /// alanı "Dosya"da (kasa kilitliyken her zaman).
    fn update_method_rows(&self) {
        let imp = self.imp();
        let unlocked = imp.method_row.is_visible();
        imp.key_row
            .set_visible(unlocked && imp.method_vault.is_active());
        imp.identity_row
            .set_visible(matches!(self.key_choice(), KeyChoice::File));
        imp.password_row
            .set_title(if imp.method_password.is_active() {
                "Parola"
            } else {
                "Parola (anahtar olmazsa denenir)"
            });
    }

    fn library(&self) -> &LibraryService {
        self.imp().library.get().expect("new() servisi ayarlar")
    }

    fn target(&self) -> &EditTarget {
        self.imp().target.get().expect("new() hedefi ayarlar")
    }

    /// Kasadaki parola/anahtarın okunacağı host: düzenlenen ya da kopyalanan.
    fn secrets_key(&self) -> Option<HostKey> {
        self.target()
            .key()
            .or_else(|| self.imp().copy_of.get().and_then(EditTarget::key))
    }

    /// Alanları hedefe göre doldurur.
    fn fill(&self, target: &EditTarget) {
        let imp = self.imp();
        let lib = self.library().get();
        let copy_of = imp.copy_of.get();
        let meta = match (target, copy_of.and_then(EditTarget::key)) {
            // Kopya: etiketler, yönlendirmeler, grup; favori ve işletim sistemi
            // (adres değişecek) alınmaz.
            (EditTarget::New(group), Some(source)) => {
                let old = lib.meta(&source);
                let mut meta = HostMeta::new(false, group.clone(), old.tags());
                meta.set_forwards(&old.forwards());
                meta
            }
            (EditTarget::New(group), None) => HostMeta::new(false, group.clone(), Vec::new()),
            (other, _) => other.key().map(|k| lib.meta(&k)).unwrap_or_default(),
        };

        let os = meta.os().map(|os| format!("{os} · ")).unwrap_or_default();
        if let Some(kind) = meta.os() {
            let (letter, class) = os_badge(Some(kind));
            super::host_card::fill_avatar(
                &imp.avatar_box,
                letter,
                Some(&super::host_card::os_icon_name(kind)),
                18,
            );
            imp.avatar_box.add_css_class(class);
            imp.avatar_box.set_visible(true);
        }
        match target {
            EditTarget::New(_) => {
                self.set_title("Yeni host");
                match copy_of {
                    Some(EditTarget::Saved(id)) => {
                        if let Some(draft) = lib.saved(*id).map(|h| h.draft()) {
                            self.set_subtitle(&format!("“{}” hostunun kopyası", draft.label));
                            imp.label_row.set_text(&format!("{} kopya", draft.label));
                            imp.hostname_row.set_text(&draft.hostname);
                            imp.user_row.set_text(&draft.user);
                            imp.port_row.set_text(&draft.port);
                            imp.identity_row.set_text(&draft.identity);
                            imp.jump_row.set_text(&draft.jump);
                        }
                    }
                    Some(EditTarget::Config(entry)) => {
                        let alias = entry.alias.as_str();
                        self.set_subtitle(&format!("“{alias}” hostunun kopyası"));
                        imp.label_row.set_text(&format!("{alias} kopya"));
                        imp.hostname_row
                            .set_text(entry.hostname.as_deref().unwrap_or(alias));
                        imp.user_row.set_text(entry.user.as_deref().unwrap_or(""));
                        imp.port_row
                            .set_text(&entry.port.map(|p| p.to_string()).unwrap_or_default());
                        imp.identity_row
                            .set_text(entry.identity_file.as_deref().unwrap_or(""));
                        imp.jump_row
                            .set_text(entry.proxy_jump.as_deref().unwrap_or(""));
                    }
                    _ => {}
                }
            }
            EditTarget::Saved(id) => {
                self.set_title("Hostu düzenle");
                if let Some(draft) = lib.saved(*id).map(|h| h.draft()) {
                    imp.label_row.set_text(&draft.label);
                    imp.hostname_row.set_text(&draft.hostname);
                    imp.user_row.set_text(&draft.user);
                    imp.port_row.set_text(&draft.port);
                    imp.identity_row.set_text(&draft.identity);
                    imp.jump_row.set_text(&draft.jump);
                }
                imp.danger_group.set_visible(true);
                self.set_subtitle(&format!("{os}uygulamada kayıtlı"));
            }
            EditTarget::Config(entry) => {
                self.set_title(entry.alias.as_str());
                let line = entry
                    .line
                    .map(|n| format!(" · satır {n}"))
                    .unwrap_or_default();
                self.set_subtitle(&format!("{os}~/.ssh/config{line}"));
                imp.config_note_row.set_visible(true);
                imp.label_row.set_text(entry.alias.as_str());
                imp.hostname_row
                    .set_text(entry.hostname.as_deref().unwrap_or(entry.alias.as_str()));
                imp.user_row.set_text(entry.user.as_deref().unwrap_or(""));
                imp.port_row
                    .set_text(&entry.port.map(|p| p.to_string()).unwrap_or_default());
                for row in self.connection_rows() {
                    row.set_editable(false);
                }
                // Tuvaldeki gibi salt okunur üç satır; düzenleme alanları ve
                // önizleme gizlenir (değerleri yine yukarıda doldurulur).
                imp.config_name_value.set_label(entry.alias.as_str());
                imp.config_address_value
                    .set_label(entry.hostname.as_deref().unwrap_or(entry.alias.as_str()));
                imp.config_userport_value.set_label(&format!(
                    "{} · {}",
                    entry.user.as_deref().unwrap_or("—"),
                    entry.port.unwrap_or(22)
                ));
                for row in [
                    &imp.config_name_row,
                    &imp.config_address_row,
                    &imp.config_userport_row,
                ] {
                    row.set_visible(true);
                }
                imp.label_row.set_visible(false);
                imp.address_line_row.set_visible(false);
                imp.preview_row.set_visible(false);
                imp.auth_group.set_visible(false);
                imp.import_group.set_visible(true);
            }
        }

        // Grup seçenekleri: Grupsuz, mevcut gruplar, Yeni grup…
        let groups = lib.groups();
        let mut labels = vec!["Grupsuz".to_string()];
        labels.extend(groups.iter().map(ToString::to_string));
        labels.push("Yeni grup…".to_string());
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        imp.group_row
            .set_model(Some(&gtk::StringList::new(&labels)));
        let selected = meta
            .group()
            .and_then(|g| groups.iter().position(|x| x.same_as(&g)))
            .map_or(0, |i| i + 1);
        imp.group_row
            .set_selected(u32::try_from(selected).unwrap_or(0));
        imp.groups.replace(groups);

        imp.tags_row.set_text(&format_tags(&meta.tags()));
        imp.forwards_row
            .set_text(&domain::forward::format_list(&meta.forwards()));
        imp.favorite_row.set_active(meta.favorite);
    }

    fn connection_rows(&self) -> [adw::EntryRow; 4] {
        let imp = self.imp();
        [
            imp.label_row.get(),
            imp.hostname_row.get(),
            imp.user_row.get(),
            imp.port_row.get(),
        ]
    }

    /// Anahtar dosyası seçici; `~/.ssh` içinden açılır. Yalnızca yol yazılır.
    fn choose_identity(&self) {
        let dialog = gtk::FileDialog::builder()
            .title("Anahtar dosyası seç")
            .modal(true)
            .build();
        if let Some(home) = glib::home_dir().to_str() {
            let ssh = gio::File::for_path(format!("{home}/.ssh"));
            dialog.set_initial_folder(Some(&ssh));
        }
        let root = self.root().and_downcast::<gtk::Window>();
        dialog.open(
            root.as_ref(),
            None::<&gio::Cancellable>,
            glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |result| {
                    let Some(path) = result.ok().and_then(|f| f.path()) else {
                        return;
                    };
                    // Ev dizinindeki yol ~/ ile yazılır (başka makinede de anlamlı).
                    let path = path.to_string_lossy().to_string();
                    let home = glib::home_dir().to_string_lossy().to_string();
                    let shown = match path.strip_prefix(&format!("{home}/")) {
                        Some(rest) => format!("~/{rest}"),
                        None => path,
                    };
                    editor.imp().identity_row.set_text(&shown);
                }
            ),
        );
    }

    fn connect_signals(&self) {
        let imp = self.imp();
        // Adres satırındaki alanların doğal genişliği küçük tutulur; yoksa
        // GtkText'in geniş doğal boyu port sütununu büyütür (tuvalde 1fr 1fr 84px).
        for (row, chars) in [
            (&imp.hostname_row, 4),
            (&imp.user_row, 4),
            (&imp.port_row, 5),
        ] {
            if let Some(text) = row.delegate().and_downcast::<gtk::Text>() {
                text.set_width_chars(chars);
                text.set_max_width_chars(chars);
            }
        }
        let rows = self.connection_rows().into_iter().chain([
            imp.identity_row.get(),
            imp.jump_row.get(),
            imp.new_group_row.get(),
            imp.tags_row.get(),
            imp.forwards_row.get(),
        ]);
        imp.identity_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.choose_identity()
        ));
        for row in rows {
            row.connect_changed(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| {
                    editor.revalidate();
                }
            ));
            row.connect_entry_activated(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| editor.save()
            ));
        }
        imp.group_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                let new_group = editor.is_new_group_selected();
                editor.imp().new_group_row.set_visible(new_group);
                if new_group {
                    editor.imp().new_group_row.grab_focus();
                }
                editor.revalidate();
            }
        ));
        imp.key_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                editor.refresh_passphrase_row();
                editor.revalidate();
            }
        ));
        for button in [&imp.method_password, &imp.method_vault, &imp.method_file] {
            button.connect_toggled(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |b| {
                    // Grup içinde her geçişte iki düğme değişir; yalnızca açılanda çalış.
                    if b.is_active() {
                        editor.update_method_rows();
                        editor.refresh_passphrase_row();
                        editor.revalidate();
                    }
                }
            ));
        }
        imp.vault_unlock_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| vault_ui::unlock(&editor, editor.vault(), None, None, |_| {})
        ));
        imp.import_row.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.import_config()
        ));
        imp.cancel_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                editor.close();
            }
        ));
        imp.save_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.save()
        ));
        imp.delete_row.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.ask_delete()
        ));
    }

    fn is_new_group_selected(&self) -> bool {
        let groups = self.imp().groups.borrow().len();
        usize::try_from(self.imp().group_row.selected()).ok() == Some(groups + 1)
    }

    /// Formu okur ve doğrular; hatalı alanları işaretler.
    fn read_form(&self) -> Option<Valid> {
        let imp = self.imp();
        let mut ok = true;

        let connection = if matches!(self.target(), EditTarget::Config(_)) {
            None
        } else {
            let draft = HostDraft {
                label: imp.label_row.text().into(),
                hostname: imp.hostname_row.text().into(),
                user: imp.user_row.text().into(),
                port: imp.port_row.text().into(),
                // Anahtar dosyası yalnızca "Anahtar dosyası" seçiliyken geçerli.
                identity: match self.key_choice() {
                    KeyChoice::File => imp.identity_row.text().into(),
                    _ => String::new(),
                },
                jump: imp.jump_row.text().into(),
            };
            let result = draft.validate();
            let errors: Vec<DraftField> = match &result {
                Ok(_) => Vec::new(),
                Err(errors) => errors.iter().map(|(f, _)| *f).collect(),
            };
            // Boş adres için daha yazılmamış formu kırmızıya boyama.
            let pristine_hostname = draft.hostname.trim().is_empty();
            // İlk hatanın açıklaması bağlantı kutusunun içinde (tuvaldeki gibi).
            let message = match &result {
                Err(errors) => errors
                    .iter()
                    .find(|(f, _)| !(*f == DraftField::Hostname && pristine_hostname))
                    .map(|(f, e)| format!("{}: {e}", field_name(*f))),
                Ok(_) => None,
            };
            imp.error_row.set_visible(message.is_some());
            imp.error_label.set_label(message.as_deref().unwrap_or(""));
            for (row, field) in [
                (&imp.label_row, DraftField::Label),
                (&imp.hostname_row, DraftField::Hostname),
                (&imp.user_row, DraftField::User),
                (&imp.port_row, DraftField::Port),
                (&imp.identity_row, DraftField::Identity),
                (&imp.jump_row, DraftField::Jump),
            ] {
                let bad = errors.contains(&field)
                    && !(field == DraftField::Hostname && pristine_hostname);
                set_error(row, bad);
            }
            match result {
                Ok(c) => Some(c),
                Err(_) => {
                    ok = false;
                    None
                }
            }
        };

        let group = if self.is_new_group_selected() {
            let parsed = GroupName::new(&imp.new_group_row.text());
            set_error(
                &imp.new_group_row,
                parsed.is_err() && !imp.new_group_row.text().trim().is_empty(),
            );
            match parsed {
                Ok(g) => Some(g),
                Err(_) => {
                    ok = false;
                    None
                }
            }
        } else {
            set_error(&imp.new_group_row, false);
            usize::try_from(imp.group_row.selected())
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| imp.groups.borrow().get(i).cloned())
        };

        let tags: Vec<TagName> = match parse_tags(&imp.tags_row.text()) {
            Ok(tags) => {
                imp.tags_preview_row.remove_css_class("error");
                tags
            }
            Err(_) => {
                imp.tags_preview_row.add_css_class("error");
                ok = false;
                Vec::new()
            }
        };

        // Port yönlendirme (ADR 0022): altta her kuralın açıklaması ya da hata.
        let forwards = match domain::forward::parse_list(&imp.forwards_row.text()) {
            Ok(list) => {
                set_error(&imp.forwards_row, false);
                let lines: Vec<String> =
                    list.iter().map(|f| format!("• {}", f.describe())).collect();
                imp.forwards_note.set_label(&lines.join("\n"));
                imp.forwards_note.set_visible(!lines.is_empty());
                imp.forwards_note.remove_css_class("error");
                list
            }
            Err(e) => {
                set_error(&imp.forwards_row, true);
                imp.forwards_note.set_label(&e);
                imp.forwards_note.set_visible(true);
                imp.forwards_note.add_css_class("error");
                ok = false;
                Vec::new()
            }
        };

        let secrets = (imp.method_row.is_visible() && connection.is_some()).then(|| {
            let password = Secret::new(imp.password_row.text().as_str());
            let choice = self.key_choice();
            let key = match &choice {
                KeyChoice::Vault(id) => Some(id.clone()),
                _ => None,
            };
            let pass = Secret::new(imp.key_passphrase_row.text().as_str());
            Secrets {
                password: (!password.is_empty()).then_some(password),
                key,
                key_passphrase: (choice != KeyChoice::None && !pass.is_empty()).then_some(pass),
            }
        });
        ok.then(|| {
            let mut meta = HostMeta::new(imp.favorite_row.is_active(), group, tags);
            meta.set_forwards(&forwards);
            Valid {
                connection,
                meta,
                secrets,
            }
        })
    }

    fn revalidate(&self) -> bool {
        let form = self.read_form();
        let valid = form.is_some();
        self.imp().save_button.set_sensitive(valid);
        self.refresh_preview(form.as_ref());
        self.refresh_tag_chips();
        valid
    }

    /// Komut önizlemesi: form geçerliyken bağlanırken çalışacak komut.
    fn refresh_preview(&self, form: Option<&Valid>) {
        let imp = self.imp();
        let with_forwards = |mut spec: SessionSpec| {
            if let (SessionSpec::Ssh { forwards, .. }, Some(form)) = (&mut spec, form) {
                *forwards = form.meta.forwards();
            }
            spec.preview()
        };
        let text = match (self.target(), form) {
            (EditTarget::Config(entry), _) => {
                with_forwards(SessionSpec::ssh(Destination::Alias(entry.alias.clone())))
            }
            (
                _,
                Some(Valid {
                    connection: Some(conn),
                    ..
                }),
            ) => with_forwards(conn.session()),
            _ => "Adres geçerli olunca görünür".to_string(),
        };
        imp.preview_label.set_label(&text);
        // Kasadaki anahtar bağlanırken geçici dosyaya çıkarılıp `-i` ile eklenir;
        // önizlemede yoktur, açıklama bunu söyler.
        let vault_key = !matches!(self.target(), EditTarget::Config(_))
            && matches!(self.key_choice(), KeyChoice::Vault(_));
        imp.preview_caption.set_label(if vault_key {
            "Komut önizlemesi · anahtar -i ile eklenir"
        } else {
            "Komut önizlemesi"
        });
    }

    /// Etiket alanındaki etiketlerin çipleri (gri zemin, renkli nokta, ✕) ve
    /// sonunda "ekle, Enter" girişi. Model gizli `tags_row` metnidir.
    fn refresh_tag_chips(&self) {
        let imp = self.imp();
        let tags = parse_tags(&imp.tags_row.text()).unwrap_or_default();
        let input = self.tag_input();
        imp.tags_preview.remove_all();
        for tag in &tags {
            let chip = gtk::Box::builder()
                .spacing(5)
                .css_classes(["tag-chip", "editor-chip"])
                .build();
            chip.append(
                &gtk::Box::builder()
                    .valign(gtk::Align::Center)
                    .css_classes(["chip-dot", tag_color_class(tag.as_str())])
                    .build(),
            );
            chip.append(&gtk::Label::new(Some(tag.as_str())));
            let remove = gtk::Button::builder()
                .label("✕")
                .tooltip_text(format!("“{tag}” etiketini çıkar"))
                .css_classes(["tag-remove"])
                .build();
            let name = tag.clone();
            remove.connect_clicked(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| editor.remove_tag(&name)
            ));
            chip.append(&remove);
            imp.tags_preview.append(&chip);
        }
        imp.tags_preview.append(&input);
        // Çipler ve giriş kendi genişliğinde kalsın (FlowBox hücresi doldurmasın).
        let mut child = imp.tags_preview.first_child();
        while let Some(c) = child {
            c.set_halign(gtk::Align::Start);
            child = c.next_sibling();
        }
    }

    /// "ekle, Enter" girişi: Enter yazılan etiketleri ekler; boşken geri
    /// silme son etiketi çıkarır.
    fn tag_input(&self) -> gtk::Text {
        self.imp()
            .tag_input
            .get_or_init(|| {
                let input = gtk::Text::builder()
                    .placeholder_text("ekle, Enter")
                    .width_chars(10)
                    .css_classes(["tag-input"])
                    .build();
                input.connect_activate(glib::clone!(
                    #[weak(rename_to = editor)]
                    self,
                    move |input| {
                        let typed = input.text().to_string();
                        if typed.trim().is_empty() {
                            return;
                        }
                        let row = &editor.imp().tags_row;
                        let current = row.text().to_string();
                        let joined = if current.trim().is_empty() {
                            typed
                        } else {
                            format!("{current}, {typed}")
                        };
                        row.set_text(&joined);
                        input.set_text("");
                        input.grab_focus();
                    }
                ));
                let keys = gtk::EventControllerKey::new();
                keys.connect_key_pressed(glib::clone!(
                    #[weak(rename_to = editor)]
                    self,
                    #[weak]
                    input,
                    #[upgrade_or]
                    glib::Propagation::Proceed,
                    move |_, key, _, _| {
                        if key == gtk::gdk::Key::BackSpace && input.text().is_empty() {
                            let tags =
                                parse_tags(&editor.imp().tags_row.text()).unwrap_or_default();
                            if let Some(last) = tags.last() {
                                editor.remove_tag(last);
                                input.grab_focus();
                                return glib::Propagation::Stop;
                            }
                        }
                        glib::Propagation::Proceed
                    }
                ));
                input.add_controller(keys);
                input
            })
            .clone()
    }

    fn remove_tag(&self, name: &TagName) {
        let row = &self.imp().tags_row;
        let rest: Vec<TagName> = parse_tags(&row.text())
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t != name)
            .collect();
        row.set_text(&format_tags(&rest));
    }

    fn save(&self) {
        let Some(valid) = self.read_form() else {
            self.error_bell();
            return;
        };
        let target = self.target().clone();
        let saved_key: Rc<Cell<Option<SavedId>>> = Rc::default();
        let new_id = saved_key.clone();
        let has_secrets = valid
            .secrets
            .as_ref()
            .is_some_and(|s| s.password.is_some() || s.key.is_some() || s.key_passphrase.is_some());
        self.library()
            .update(move |lib| match (target, valid.connection) {
                (EditTarget::New(_), Some(conn)) => {
                    let mut meta = valid.meta;
                    meta.vault = has_secrets;
                    new_id.set(Some(lib.add_saved(conn, meta)));
                }
                (EditTarget::Saved(id), Some(conn)) => {
                    // İşletim sistemi otomatik algılanır: adres değişmediyse
                    // korunur, değiştiyse bir sonraki bağlantıda yeniden algılanır.
                    let key = HostKey::Saved(id);
                    let same_address = lib
                        .saved(id)
                        .and_then(|h| h.connection())
                        .is_some_and(|old| old.hostname == conn.hostname);
                    let old = lib.meta(&key);
                    let os = old.os().filter(|_| same_address);
                    lib.update_saved(id, conn);
                    let mut meta = valid.meta;
                    meta.set_os(os);
                    meta.vault = old.vault;
                    lib.set_meta(&key, meta);
                }
                (EditTarget::Config(entry), _) => {
                    let key = HostKey::Config(entry.alias);
                    let old = lib.meta(&key);
                    let mut meta = valid.meta;
                    meta.set_os(old.os());
                    meta.vault = old.vault;
                    lib.set_meta(&key, meta);
                }
                // read_form kayıtlı/yeni hostlar için bağlantıyı her zaman döner.
                (EditTarget::New(_) | EditTarget::Saved(_), None) => {}
            });

        // Kasa (açıksa): parola ve anahtar seçimi. Kartlardaki işaret kasa
        // değişince ana sayfada eşitlenir.
        let key = match self.target() {
            EditTarget::New(_) => saved_key.get().map(HostKey::Saved),
            other => other.key(),
        };
        if let (Some(key), Some(secrets)) = (key, valid.secrets) {
            let Secrets {
                password,
                key: key_id,
                key_passphrase,
            } = secrets;
            let result = self.vault().update(|v| match &key_id {
                // Anahtarlıktaki anahtarın parolası anahtarın kendisindedir.
                Some(id) => {
                    v.set_key_passphrase(id, key_passphrase);
                    v.set_credential(&key, password, key_id.clone(), None);
                }
                None => v.set_credential(&key, password, None, key_passphrase),
            });
            if let Err(e) = result {
                self.error_bell();
                tracing::warn!("kasaya yazılamadı: {e}");
            }
        }
        self.close();
    }

    /// Config hostunu uygulamaya aktarır ve kayıtlı hostun düzenleyicisini açar.
    fn import_config(&self) {
        let EditTarget::Config(entry) = self.target().clone() else {
            return;
        };
        let new_id: Rc<Cell<Option<SavedId>>> = Rc::default();
        let id_out = new_id.clone();
        self.library()
            .update(move |lib| id_out.set(lib.import_config(&entry)));
        let Some(id) = new_id.get() else {
            self.error_bell();
            return;
        };
        self.emit_by_name::<()>("open-saved", &[&id]);
    }

    fn ask_delete(&self) {
        let EditTarget::Saved(id) = *self.target() else {
            return;
        };
        let label = self.imp().label_row.text();
        let library = self.library().clone();
        let editor = self.downgrade();
        dialogs::confirm(
            self,
            "Host silinsin mi?",
            &format!("“{label}” uygulamadan silinecek."),
            "Sil",
            move || {
                library.update(|lib| lib.remove_saved(id));
                if let Some(editor) = editor.upgrade() {
                    editor.close();
                }
            },
        );
    }
}

/// Hata açıklamasında alanın adı.
fn field_name(field: DraftField) -> &'static str {
    match field {
        DraftField::Label => "Geçersiz ad",
        DraftField::Hostname => "Geçersiz adres",
        DraftField::User => "Geçersiz kullanıcı",
        DraftField::Port => "Geçersiz port",
        DraftField::Identity => "Geçersiz anahtar dosyası",
        DraftField::Jump => "Geçersiz ara sunucu",
    }
}

fn set_error(row: &adw::EntryRow, error: bool) {
    if error {
        row.add_css_class("error");
    } else {
        row.remove_css_class("error");
    }
}
