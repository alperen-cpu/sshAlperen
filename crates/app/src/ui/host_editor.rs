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
    Connection, DraftField, GroupName, HostDraft, HostEntry, HostKey, HostMeta, KeyId, SavedId,
    Secret, TagName, format_tags, parse_tags,
};
use gtk::glib::subclass::Signal;
use gtk::{gio, glib};

use super::{dialogs, vault_ui};
use crate::model::ssh_keys::{self, KeyTools};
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
        pub title_widget: TemplateChild<adw::WindowTitle>,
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
        pub key_passphrase_row: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub key_warning_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub key_import_button: TemplateChild<gtk::Button>,
        pub tools: OnceCell<KeyTools>,
        /// İzin denetimi için bekleyen gecikme (yazarken her tuşta değil).
        pub perm_check: RefCell<Option<glib::SourceId>>,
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
    pub fn new(
        library: &LibraryService,
        vault: &VaultService,
        tools: KeyTools,
        target: EditTarget,
    ) -> Self {
        let editor: Self = glib::Object::new();
        let imp = editor.imp();
        let _ = imp.tools.set(tools);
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
                editor.schedule_permission_check();
            }
        ));
        editor.revalidate();
        editor.schedule_permission_check();
        editor
    }

    fn vault(&self) -> &VaultService {
        self.imp().vault.get().expect("new() servisi ayarlar")
    }

    fn set_title(&self, title: &str) {
        self.imp().title_widget.set_title(title);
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

    /// İlk alana odaklanır (panel açılınca).
    pub fn focus_first(&self) {
        let imp = self.imp();
        if imp.label_row.is_editable() {
            imp.label_row.grab_focus();
        } else {
            imp.tags_row.grab_focus();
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
        imp.key_row.set_visible(data.is_some());
        let Some(data) = data else {
            imp.secrets_filled.set(false);
            imp.identity_row.set_visible(true);
            imp.key_passphrase_row.set_visible(false);
            return;
        };
        if imp.secrets_filled.replace(true) {
            return;
        }
        self.load_key_options(&data);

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
        let mut labels = vec!["Yok".to_string()];
        labels.extend(keys.iter().map(|(_, l)| l.clone()));
        labels.push("Anahtar dosyası (yol)".to_string());
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        imp.key_row.set_model(Some(&gtk::StringList::new(&labels)));
        imp.vault_keys
            .replace(keys.into_iter().map(|(id, _)| id).collect());
    }

    /// Seçili anahtar dosyasının yolu (`~` açılmış); dosya seçili değilse `None`.
    fn identity_file(&self) -> Option<gio::File> {
        let imp = self.imp();
        if !imp.identity_row.is_visible() {
            return None;
        }
        let text = imp.identity_row.text();
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let path = match text.strip_prefix("~/") {
            Some(rest) => glib::home_dir().join(rest),
            None => std::path::PathBuf::from(text),
        };
        path.is_absolute().then(|| gio::File::for_path(path))
    }

    /// İzin denetimini kısa bir gecikmeyle çalıştırır.
    fn schedule_permission_check(&self) {
        if let Some(old) = self.imp().perm_check.take() {
            old.remove();
        }
        let id = glib::timeout_add_local_once(
            std::time::Duration::from_millis(300),
            glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move || {
                    editor.imp().perm_check.take();
                    glib::spawn_future_local(async move { editor.check_permissions().await });
                }
            ),
        );
        self.imp().perm_check.replace(Some(id));
    }

    /// Anahtar dosyası başkalarına açıksa uyarı gösterir; kasa açıksa
    /// "Anahtarlığa aktar" önerilir, değilse `chmod 600` anlatılır.
    async fn check_permissions(&self) {
        let imp = self.imp();
        let problem = match self.identity_file() {
            Some(file) => ssh_keys::file_problem(&file).await,
            None => None,
        };
        let row = &imp.key_warning_row;
        row.set_visible(problem.is_some());
        let Some(problem) = problem else {
            return;
        };
        let unlocked = self.vault().is_unlocked();
        imp.key_import_button.set_visible(unlocked);
        imp.key_import_button.set_sensitive(true);
        row.set_title(problem.title());
        row.set_subtitle(match (problem, unlocked) {
            (ssh_keys::KeyFileProblem::TooOpen, true) => {
                "ssh başkalarının okuyabildiği anahtarı kullanmaz. Anahtarlığa aktarırsan \
                 uygulama anahtarı güvenle verir (parolası varsa önce aşağıya yaz)."
            }
            (ssh_keys::KeyFileProblem::TooOpen, false) => {
                "ssh başkalarının okuyabildiği anahtarı kullanmaz. Terminalde \
                 «chmod 600 dosya» ile düzelt ya da kasanın kilidini açıp anahtarlığa aktar."
            }
            (ssh_keys::KeyFileProblem::WindowsLineEndings, true) => {
                "Satır sonları Windows biçiminde (\\r\\n); ssh bu dosyayı okuyamaz. \
                 Anahtarlığa aktarırsan uygulama düzeltir (parolası varsa önce aşağıya yaz)."
            }
            (ssh_keys::KeyFileProblem::WindowsLineEndings, false) => {
                "Satır sonları Windows biçiminde (\\r\\n); ssh bu dosyayı okuyamaz. \
                 Kasanın kilidini açıp anahtarlığa aktar ya da «dos2unix dosya» ile düzelt."
            }
        });
    }

    /// Anahtar dosyasını kasaya aktarır ve bu host için seçer.
    fn import_identity(&self) {
        let Some(file) = self.identity_file() else {
            return;
        };
        let imp = self.imp();
        imp.key_import_button.set_sensitive(false);
        let pass = Secret::new(imp.key_passphrase_row.text().as_str());
        let pass = (!pass.is_empty()).then_some(pass);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            async move {
                if let Err(e) = editor.import_identity_file(&file, pass).await {
                    let imp = editor.imp();
                    imp.key_warning_row.set_subtitle(&e);
                    imp.key_import_button.set_sensitive(true);
                    editor.error_bell();
                }
            }
        ));
    }

    async fn import_identity_file(
        &self,
        file: &gio::File,
        passphrase: Option<Secret>,
    ) -> Result<(), String> {
        let (private, public) = ssh_keys::read_key_file(file).await?;
        let tools = self.imp().tools.get().expect("new() araçları ayarlar");
        let info = tools
            .inspect(&private, passphrase.as_ref(), public.as_deref())
            .await?;
        let fp = info.fingerprint.ok_or(
            "Bu anahtar parolalı: önce aşağıdaki \"Anahtar dosyasının parolası\" alanına yaz.",
        )?;
        let label = file
            .basename()
            .and_then(|n| domain::HostLabel::new(&n.to_string_lossy()).ok())
            .or_else(|| domain::HostLabel::new("Anahtar").ok())
            .ok_or("Ad verilemedi")?;
        let id = KeyId::new(&glib::uuid_string_random()).map_err(|e| e.to_string())?;
        let key = domain::VaultKey::new(
            id.clone(),
            label,
            fp.algorithm,
            fp.fingerprint,
            info.public_key.or(public).unwrap_or_default(),
            private,
            passphrase.filter(|_| info.encrypted),
        );
        self.vault().update(|v| v.add_key(key))?;
        let data = self.vault().data().ok_or("Kasa kilitli")?;
        self.load_key_options(&data);
        self.set_key_choice(&KeyChoice::Vault(id));
        self.refresh_passphrase_row();
        self.imp().key_warning_row.set_visible(false);
        self.revalidate();
        Ok(())
    }

    /// Anahtar parolası satırı: seçili anahtarın kayıtlı parolasıyla doldurulur.
    fn refresh_passphrase_row(&self) {
        let imp = self.imp();
        let row = &imp.key_passphrase_row;
        let Some(data) = self.vault().data().filter(|_| imp.key_row.is_visible()) else {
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
                row.set_title("Anahtar parolası (varsa; anahtarlıktaki anahtara kaydedilir)");
                data.key(&id).and_then(|k| k.passphrase.clone())
            }
            KeyChoice::File => {
                row.set_title("Anahtar dosyasının parolası (varsa)");
                self.target()
                    .key()
                    .and_then(|k| data.credential(&k).and_then(|c| c.key_passphrase.clone()))
            }
        };
        row.set_text(saved.as_ref().map_or("", Secret::expose));
        row.set_visible(true);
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
        imp.identity_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.schedule_permission_check()
        ));
        imp.key_import_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.import_identity()
        ));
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
                editor.refresh_passphrase_row();
                editor.revalidate();
                editor.schedule_permission_check();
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

fn set_error(row: &adw::EntryRow, error: bool) {
    if error {
        row.add_css_class("error");
    } else {
        row.remove_css_class("error");
    }
}
