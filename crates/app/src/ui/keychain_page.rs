//! Anahtarlık ekranı (Termius'taki Keychain gibi): kasadaki SSH anahtarları.
//! Düzen `resources/ui/keychain-page.ui`; kasa kuralları ADR 0007.
//!
//! - Kasa kilitliyse yalnızca kilit açma (ilk kez: oluşturma) ekranı görünür.
//! - Anahtar üretme, içe aktarma ve düzenleme sağdan açılan panelde
//!   (`key_editor.rs`): `ssh-keygen` doğrular (`model::ssh_keys`), genel
//!   anahtar ve parmak izi çıkarılır; özel anahtar yalnızca kasaya yazılır.
//! - İçe aktarılan dosyaya dokunulmaz (silinmez, değiştirilmez).
//! - Kullanıcı mesajları `toast` sinyaliyle gider.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::KeyId;
use gtk::glib::subclass::Signal;
use gtk::{gio, glib};

use super::dialogs;
use super::key_card::KeyCard;
use super::key_editor::{HostNames, KeyEditTarget, KeyEditor};
use super::vault_ui;
use crate::model::VaultService;
use crate::model::ssh_keys::KeyTools;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/keychain-page.ui")]
    pub struct KeychainPage {
        #[template_child]
        pub editor_split: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub locked_icon: TemplateChild<gtk::Label>,
        #[template_child]
        pub locked_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub locked_description: TemplateChild<gtk::Label>,
        #[template_child]
        pub unlock_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub keys_flow: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub empty_status: TemplateChild<gtk::Box>,
        #[template_child]
        pub vault_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub add_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub disk_keys_strip: TemplateChild<gtk::Box>,
        #[template_child]
        pub disk_keys_label: TemplateChild<gtk::Label>,
        /// Şerit bu oturumda kapatıldı.
        pub disk_keys_dismissed: std::cell::Cell<bool>,

        pub vault: OnceCell<VaultService>,
        pub tools: OnceCell<KeyTools>,
        pub host_names: OnceCell<HostNames>,
        /// Panelde düzenlenen anahtar: kartı yeşil çerçeveyle belli olur.
        pub editing: RefCell<Option<KeyId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for KeychainPage {
        const NAME: &'static str = "SshAlperenKeychainPage";
        type Type = super::KeychainPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            install_actions(klass);
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for KeychainPage {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("toast")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for KeychainPage {}
    impl BinImpl for KeychainPage {}
}

glib::wrapper! {
    pub struct KeychainPage(ObjectSubclass<imp::KeychainPage>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn key_param(v: Option<&glib::Variant>) -> Option<KeyId> {
    v.and_then(|v| v.get::<String>())
        .and_then(|s| KeyId::new(&s).ok())
}

/// Yedek bildirimi: dosya adı (tam yol uzun olabilir).
pub(crate) fn backup_done(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("Kasa yedeklendi: {name} (açmak için o anki ana parola gerekir)")
}

fn install_actions(klass: &mut <imp::KeychainPage as ObjectSubclass>::Class) {
    klass.install_action("keychain.unlock", None, |page, _, _| page.unlock());
    klass.install_action("keychain.change-password", None, |page, _, _| {
        let target = page.clone();
        vault_ui::change_password(page, page.vault(), move || {
            target.toast("Ana parola değiştirildi");
        });
    });
    klass.install_action("keychain.restore", None, |page, _, _| {
        let target = page.clone();
        vault_ui::restore(page, page.vault(), move || {
            target.toast("Kasa yedekten geri yüklendi");
        });
    });
    klass.install_action("keychain.backup", None, |page, _, _| {
        let target = page.clone();
        vault_ui::backup(page, page.vault(), move |result| match result {
            Ok(path) => target.toast(&backup_done(&path)),
            Err(e) => target.toast(&format!("Kasa yedeklenemedi: {e}")),
        });
    });
    klass.install_action("keychain.forget-password", None, |page, _, _| {
        let page = page.clone();
        glib::spawn_future_local(async move {
            match page.vault().forget_remembered().await {
                Ok(()) => {
                    page.toast("Ana parola artık hatırlanmıyor; bir sonraki açılışta sorulacak")
                }
                Err(e) => page.toast(&format!("Anahtarlıktan silinemedi: {e}")),
            }
        });
    });
    klass.install_action("keychain.dismiss-disk-keys", None, |page, _, _| {
        page.imp().disk_keys_dismissed.set(true);
        page.imp().disk_keys_strip.set_visible(false);
    });
    klass.install_action("keychain.generate", None, |page, _, _| {
        page.open_editor(KeyEditTarget::Generate);
    });
    klass.install_action("keychain.import-file", None, |page, _, _| {
        page.import_file();
    });
    klass.install_action("keychain.import-text", None, |page, _, _| {
        page.open_editor(KeyEditTarget::Paste);
    });
    klass.install_action(
        super::key_card::actions::COPY_PUBLIC,
        Some(glib::VariantTy::STRING),
        |page, _, v| {
            if let Some(id) = key_param(v) {
                page.copy_public(&id);
            }
        },
    );
    klass.install_action(
        super::key_card::actions::EDIT,
        Some(glib::VariantTy::STRING),
        |page, _, v| {
            if let Some(id) = key_param(v) {
                page.open_editor(KeyEditTarget::Edit(id));
            }
        },
    );
    klass.install_action(
        super::key_card::actions::DELETE,
        Some(glib::VariantTy::STRING),
        |page, _, v| {
            if let Some(id) = key_param(v) {
                page.ask_delete(id);
            }
        },
    );
}

impl KeychainPage {
    pub fn new(vault: &VaultService, tools: KeyTools, host_names: HostNames) -> Self {
        let page: Self = glib::Object::new();
        let _ = page.imp().vault.set(vault.clone());
        let _ = page.imp().tools.set(tools);
        let _ = page.imp().host_names.set(host_names);
        vault.connect_changed(glib::clone!(
            #[weak]
            page,
            move |_| page.refresh()
        ));
        page.imp().keys_flow.connect_child_activated(glib::clone!(
            #[weak]
            page,
            move |_, child| {
                if let Some(id) = child
                    .child()
                    .and_downcast::<KeyCard>()
                    .and_then(|c| c.key_id())
                {
                    page.open_editor(KeyEditTarget::Edit(id));
                }
            }
        ));
        super::menus::style_button(&page.imp().vault_menu_button);
        super::menus::style_button(&page.imp().add_menu_button);
        page.refresh();
        page
    }

    pub fn connect_toast<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "toast",
            false,
            glib::closure_local!(move |page: &Self, msg: String| f(page, &msg)),
        )
    }

    fn toast(&self, msg: &str) {
        self.emit_by_name::<()>("toast", &[&msg.to_string()]);
    }

    fn vault(&self) -> &VaultService {
        self.imp().vault.get().expect("new() servisi ayarlar")
    }

    /// Diskteki anahtar dosyasını kullanan host sayısı (ADR 0026); 0: şerit gizli.
    pub fn set_disk_keys(&self, hosts: usize, files: usize) {
        let imp = self.imp();
        imp.disk_keys_strip
            .set_visible(hosts > 0 && !imp.disk_keys_dismissed.get());
        if hosts > 0 {
            let files = match files {
                1 => "bir dosyadan".to_string(),
                n => format!("{n} dosyadan"),
            };
            imp.disk_keys_label.set_label(&format!(
                "{hosts} host anahtarını diskteki {files} okuyor; bu anahtarlar yalnızca bu \
                 bilgisayarda. Kasaya alırsan şifreli kasada durur."
            ));
        }
    }

    pub(crate) fn tools(&self) -> &KeyTools {
        self.imp().tools.get().expect("new() araçları ayarlar")
    }

    fn update(&self, f: impl FnOnce(&mut domain::VaultData)) {
        if let Err(e) = self.vault().update(f) {
            self.toast(&e);
        }
    }

    fn refresh(&self) {
        let imp = self.imp();
        let vault = self.vault();
        let Some(data) = vault.data() else {
            // Tuvaldeki A: kilitliyse sarı, kasa yoksa yeşil kutucuk.
            let (tint, title, description, button) = if !vault.is_available() {
                (
                    "amber",
                    "Kasa kullanılamıyor",
                    "Ev dizini bulunamadı.",
                    None,
                )
            } else if vault.exists() {
                (
                    "amber",
                    "Anahtarlık kilitli",
                    "Anahtarlar ve kayıtlı parolalar şifreli kasada. Görmek için kilidi aç.",
                    Some("Kilidi aç"),
                )
            } else {
                (
                    "green",
                    "Kasa yok",
                    "Parola ve anahtarları saklamak için bir ana parola belirle. \
                     Argon2id ile korunur.",
                    Some("Kasa oluştur"),
                )
            };
            imp.locked_icon.set_css_classes(&["empty-icon", tint]);
            imp.locked_title.set_label(title);
            imp.locked_description.set_label(description);
            imp.unlock_button.set_visible(button.is_some());
            imp.unlock_button.set_label(button.unwrap_or_default());
            imp.stack.set_visible_child_name("locked");
            imp.editor_split.set_show_sidebar(false);
            return;
        };

        imp.keys_flow.remove_all();
        let keys = data.keys();
        for key in &keys {
            let card = KeyCard::default();
            card.bind(key, data.key_usage(&key.id));
            imp.keys_flow.append(&card);
        }
        self.mark_editing();
        imp.keys_flow.set_visible(!keys.is_empty());
        imp.empty_status.set_visible(keys.is_empty());
        imp.count_label
            .set_label(&format!("{} anahtar · şifreli kasada", keys.len()));
        imp.stack.set_visible_child_name("keys");
    }

    /// Düzenlenen anahtarın kartını işaretler (tuvalde seçili kart).
    fn mark_editing(&self) {
        let imp = self.imp();
        let editing = imp.editing.borrow().clone();
        let mut child = imp.keys_flow.first_child();
        while let Some(widget) = child {
            if let Some(card) = widget
                .downcast_ref::<gtk::FlowBoxChild>()
                .and_then(|c| c.child())
                .and_downcast::<KeyCard>()
            {
                let on = editing.is_some() && card.key_id() == editing;
                if on {
                    card.add_css_class("editing");
                } else {
                    card.remove_css_class("editing");
                }
            }
            child = widget.next_sibling();
        }
    }

    fn unlock(&self) {
        vault_ui::unlock(self, self.vault(), None, None, |_| {});
    }

    // --- Ekleme ve düzenleme: sağdan açılan panel ---

    /// Ekran görüntüsü için panel (`devtools`, `key-editor=`): yeni anahtar
    /// oluşturulmuş ya da yapıştırılan anahtar okunamamış hâli (tuvalde C, D).
    pub fn show_sample_editor(&self, kind: &str) {
        if !crate::devtools::screenshot_requested() {
            return;
        }
        match kind {
            "generate" => self
                .open_editor(KeyEditTarget::Generate)
                .run_sample("laptop-2026", None),
            "paste" => self.open_editor(KeyEditTarget::Paste).run_sample(
                "eski-sunucu-anahtari",
                Some(
                    "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n\
                     DEK-Info: AES-128-CBC,8F1C\n\nAAAA\n-----END RSA PRIVATE KEY-----\n",
                ),
            ),
            _ => {}
        }
    }

    fn open_editor(&self, target: KeyEditTarget) -> KeyEditor {
        let names = self
            .imp()
            .host_names
            .get()
            .cloned()
            .unwrap_or_else(|| HostNames::new(|_| None));
        self.imp().editing.replace(match &target {
            KeyEditTarget::Edit(id) => Some(id.clone()),
            _ => None,
        });
        self.mark_editing();
        let editor = KeyEditor::new(self.vault(), self.tools().clone(), target, names);
        editor.connect_closed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                page.imp().editor_split.set_show_sidebar(false);
                page.imp().editing.take();
                page.mark_editing();
            }
        ));
        editor.connect_toast(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, msg| page.toast(msg)
        ));
        let split = &self.imp().editor_split;
        split.set_sidebar(Some(&editor));
        split.set_show_sidebar(true);
        editor.focus_first();
        editor
    }

    fn import_file(&self) {
        let dialog = gtk::FileDialog::builder()
            .title("SSH özel anahtarını seç")
            .modal(true)
            .build();
        if let Ok(dir) = store::paths::ssh_dir() {
            dialog.set_initial_folder(Some(&gio::File::for_path(dir)));
        }
        let root = self.root().and_downcast::<gtk::Window>();
        dialog.open(
            root.as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |result| {
                    let Ok(file) = result else {
                        return;
                    };
                    let name = file
                        .basename()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    glib::spawn_future_local(async move {
                        match crate::model::ssh_keys::read_key_file(&file).await {
                            Ok((private, public)) => {
                                page.open_editor(KeyEditTarget::File {
                                    name,
                                    private,
                                    public,
                                });
                            }
                            Err(e) => page.toast(&e),
                        }
                    });
                }
            ),
        );
    }

    // --- Kart menüsü ---

    fn copy_public(&self, id: &KeyId) {
        let Some(key) = self.vault().data().and_then(|d| d.key(id).cloned()) else {
            return;
        };
        if key.public_key.is_empty() {
            return self.toast("Bu anahtarın genel anahtarı bilinmiyor (parolalı anahtar)");
        }
        self.clipboard().set_text(&key.public_key);
        self.toast("Genel anahtar panoya kopyalandı");
    }

    fn ask_delete(&self, id: KeyId) {
        let Some(data) = self.vault().data() else {
            return;
        };
        let Some(key) = data.key(&id) else {
            return;
        };
        let usage = data.key_usage(&id);
        let mut body = format!(
            "“{}” kasadan silinecek. Yedeğin yoksa geri getirilemez.",
            key.label()
        );
        if usage > 0 {
            body.push_str(&format!(
                " {usage} host bu anahtarı kullanıyor; o hostlarda anahtar seçimi kaldırılır."
            ));
        }
        let page = self.clone();
        dialogs::confirm(self, "Anahtar silinsin mi?", &body, "Sil", move || {
            page.update(|v| v.remove_key(&id));
        });
    }
}
