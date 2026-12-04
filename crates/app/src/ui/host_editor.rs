//! Host ekleme/düzenleme penceresi. Düzen `resources/ui/host-editor.ui`.
//!
//! - Yeni host ve kayıtlı host: tüm alanlar düzenlenir; kayıt `hosts.toml`a
//!   gider (ADR 0005). Parola ve anahtarlıktan seçilen anahtar şifreli kasaya
//!   yazılır (ADR 0007); kasa kilitliyse bu alanlar yerine kilit açma görünür.
//! - `~/.ssh/config` hostu: bağlantı bilgileri salt okunur gösterilir
//!   (ADR 0004); grup, etiket ve favori değişir. "Uygulamaya aktar" ile
//!   kayıtlı hosta dönüştürülüp tamamen düzenlenebilir.
//! - Doğrulama `domain::HostDraft::validate` ve ad tiplerinin işidir; pencere
//!   hatalı alanı işaretler ve Kaydet düğmesini kapatır.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{
    Connection, DraftField, GroupName, HostDraft, HostEntry, HostKey, HostMeta, KeyId, SavedId,
    Secret, TagName, format_tags, parse_tags,
};
use gtk::{gio, glib};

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
    secrets: Option<(Option<Secret>, Option<KeyId>)>,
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
        pub cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub connection_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub label_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub hostname_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub user_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub port_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub auth_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub vault_locked_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub vault_unlock_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub password_row: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub key_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub import_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub import_row: TemplateChild<adw::ButtonRow>,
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
        pub favorite_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub danger_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub delete_row: TemplateChild<adw::ButtonRow>,

        pub library: OnceCell<LibraryService>,
        pub vault: OnceCell<VaultService>,
        pub target: OnceCell<EditTarget>,
        /// Anahtar seçeneklerindeki kasa anahtarları (ilk seçenek "Yok", son
        /// seçenek "Anahtar dosyası").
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
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HostEditor {}
    impl WidgetImpl for HostEditor {}
    impl AdwDialogImpl for HostEditor {}
}

glib::wrapper! {
    pub struct HostEditor(ObjectSubclass<imp::HostEditor>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl HostEditor {
    pub fn new(library: &LibraryService, vault: &VaultService, target: EditTarget) -> Self {
        let editor: Self = glib::Object::new();
        let imp = editor.imp();
        let _ = imp.library.set(library.clone());
        let _ = imp.vault.set(vault.clone());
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
        imp.key_row.set_visible(data.is_some());
        let Some(data) = data else {
            imp.secrets_filled.set(false);
            imp.identity_row.set_visible(true);
            return;
        };
        if imp.secrets_filled.replace(true) {
            return;
        }
        let keys: Vec<(KeyId, String)> = data
            .keys()
            .iter()
            .map(|k| (k.id.clone(), format!("{} · {}", k.label(), k.algorithm)))
            .collect();
        let mut labels = vec!["Yok".to_string()];
        labels.extend(keys.iter().map(|(_, l)| l.clone()));
        labels.push("Anahtar dosyası (yol)".to_string());
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        imp.key_row.set_model(Some(&gtk::StringList::new(&labels)));
        imp.vault_keys
            .replace(keys.into_iter().map(|(id, _)| id).collect());

        let credential = self
            .target()
            .key()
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
    }

    fn key_choice(&self) -> KeyChoice {
        let imp = self.imp();
        if !imp.key_row.is_visible() {
            return KeyChoice::File;
        }
        let keys = imp.vault_keys.borrow();
        match usize::try_from(imp.key_row.selected()).unwrap_or(0) {
            0 => KeyChoice::None,
            i if i == keys.len() + 1 => KeyChoice::File,
            i => keys
                .get(i - 1)
                .cloned()
                .map_or(KeyChoice::None, KeyChoice::Vault),
        }
    }

    fn set_key_choice(&self, choice: &KeyChoice) {
        let imp = self.imp();
        let keys = imp.vault_keys.borrow().clone();
        let index = match choice {
            KeyChoice::None => 0,
            KeyChoice::File => keys.len() + 1,
            KeyChoice::Vault(id) => keys.iter().position(|k| k == id).map_or(0, |i| i + 1),
        };
        imp.key_row.set_selected(u32::try_from(index).unwrap_or(0));
        imp.identity_row
            .set_visible(matches!(self.key_choice(), KeyChoice::File));
    }

    fn library(&self) -> &LibraryService {
        self.imp().library.get().expect("new() servisi ayarlar")
    }

    fn target(&self) -> &EditTarget {
        self.imp().target.get().expect("new() hedefi ayarlar")
    }

    /// Alanları hedefe göre doldurur.
    fn fill(&self, target: &EditTarget) {
        let imp = self.imp();
        let lib = self.library().get();
        let meta = match target {
            EditTarget::New(group) => HostMeta::new(false, group.clone(), Vec::new()),
            other => other.key().map(|k| lib.meta(&k)).unwrap_or_default(),
        };

        match target {
            EditTarget::New(_) => {
                self.set_title("Yeni host");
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
            }
            EditTarget::Config(entry) => {
                self.set_title("Hostu düzenle");
                imp.connection_group.set_description(Some(
                    "Bu host ~/.ssh/config dosyasından okunuyor. Bağlantı bilgileri orada \
                     değiştirilir ya da aşağıdan uygulamaya aktarılır; burada grup, etiket \
                     ve favori düzenlenir.",
                ));
                imp.label_row.set_text(entry.alias.as_str());
                imp.hostname_row
                    .set_text(entry.hostname.as_deref().unwrap_or(entry.alias.as_str()));
                imp.user_row.set_text(entry.user.as_deref().unwrap_or(""));
                imp.port_row
                    .set_text(&entry.port.map(|p| p.to_string()).unwrap_or_default());
                for row in self.connection_rows() {
                    row.set_editable(false);
                }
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
        let rows = self.connection_rows().into_iter().chain([
            imp.identity_row.get(),
            imp.jump_row.get(),
            imp.new_group_row.get(),
            imp.tags_row.get(),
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
                let file = matches!(editor.key_choice(), KeyChoice::File);
                editor.imp().identity_row.set_visible(file);
                editor.revalidate();
            }
        ));
        imp.vault_unlock_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| vault_ui::unlock(&editor, editor.vault(), None, None, |_| {})
        ));
        imp.import_row.connect_activated(glib::clone!(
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
        imp.delete_row.connect_activated(glib::clone!(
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
                set_error(&imp.tags_row, false);
                tags
            }
            Err(_) => {
                set_error(&imp.tags_row, true);
                ok = false;
                Vec::new()
            }
        };

        let secrets = (imp.key_row.is_visible() && connection.is_some()).then(|| {
            let password = Secret::new(imp.password_row.text().as_str());
            let key = match self.key_choice() {
                KeyChoice::Vault(id) => Some(id),
                _ => None,
            };
            ((!password.is_empty()).then_some(password), key)
        });
        ok.then(|| Valid {
            connection,
            meta: HostMeta::new(imp.favorite_row.is_active(), group, tags),
            secrets,
        })
    }

    fn revalidate(&self) -> bool {
        let valid = self.read_form().is_some();
        self.imp().save_button.set_sensitive(valid);
        valid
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
            .is_some_and(|(p, k)| p.is_some() || k.is_some());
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
        if let (Some(key), Some((password, key_id))) = (key, valid.secrets)
            && let Err(e) = self
                .vault()
                .update(|v| v.set_credential(&key, password, key_id))
        {
            self.error_bell();
            tracing::warn!("kasaya yazılamadı: {e}");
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
        let parent = self.root().map(|r| r.upcast::<gtk::Widget>());
        self.close();
        if let Some(parent) = parent {
            HostEditor::new(self.library(), self.vault(), EditTarget::Saved(id))
                .present(Some(&parent));
        }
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

fn set_error(row: &adw::EntryRow, error: bool) {
    if error {
        row.add_css_class("error");
    } else {
        row.remove_css_class("error");
    }
}
