//! Host ekleme/düzenleme penceresi. Düzen `resources/ui/host-editor.ui`.
//!
//! - Yeni host ve kayıtlı host: tüm alanlar düzenlenir; kayıt `hosts.toml`a
//!   gider (ADR 0005). Parola/anahtar alanı yoktur (ADR 0003).
//! - `~/.ssh/config` hostu: bağlantı bilgileri salt okunur gösterilir
//!   (ADR 0004); yalnızca grup, etiket ve favori değişir.
//! - Doğrulama `domain::HostDraft::validate` ve ad tiplerinin işidir; pencere
//!   hatalı alanı işaretler ve Kaydet düğmesini kapatır.

use std::cell::{OnceCell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{
    Connection, DraftField, GroupName, HostDraft, HostEntry, HostKey, HostMeta, OsKind, SavedId,
    TagName, format_tags, parse_tags,
};
use gtk::{gio, glib};

use super::dialogs;
use crate::model::LibraryService;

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
        pub identity_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub identity_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub jump_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub os_row: TemplateChild<adw::ComboRow>,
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
        pub target: OnceCell<EditTarget>,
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
    pub fn new(library: &LibraryService, target: EditTarget) -> Self {
        let editor: Self = glib::Object::new();
        let imp = editor.imp();
        let _ = imp.library.set(library.clone());
        editor.fill(&target);
        let _ = imp.target.set(target);
        editor.connect_signals();
        editor.revalidate();
        editor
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
                     değiştirilir; burada yalnızca grup, etiket ve favori düzenlenir.",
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

        // İşletim sistemi: "Otomatik" + bilinen sistemler.
        let mut os_labels = vec!["Otomatik"];
        os_labels.extend(OsKind::ALL.iter().map(|k| k.label()));
        imp.os_row
            .set_model(Some(&gtk::StringList::new(&os_labels)));
        let os_index = meta
            .os()
            .and_then(|os| OsKind::ALL.iter().position(|k| *k == os))
            .map_or(0, |i| i + 1);
        imp.os_row
            .set_selected(u32::try_from(os_index).unwrap_or(0));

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
                identity: imp.identity_row.text().into(),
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

        let os = usize::try_from(imp.os_row.selected())
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| OsKind::ALL.get(i).copied());
        ok.then(|| {
            let mut meta = HostMeta::new(imp.favorite_row.is_active(), group, tags);
            meta.set_os(os);
            Valid { connection, meta }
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
        self.library()
            .update(move |lib| match (target, valid.connection) {
                (EditTarget::New(_), Some(conn)) => {
                    lib.add_saved(conn, valid.meta);
                }
                (EditTarget::Saved(id), Some(conn)) => {
                    lib.update_saved(id, conn);
                    lib.set_meta(&HostKey::Saved(id), valid.meta);
                }
                (EditTarget::Config(entry), _) => {
                    lib.set_meta(&HostKey::Config(entry.alias), valid.meta);
                }
                // read_form kayıtlı/yeni hostlar için bağlantıyı her zaman döner.
                (EditTarget::New(_) | EditTarget::Saved(_), None) => {}
            });
        self.close();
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
