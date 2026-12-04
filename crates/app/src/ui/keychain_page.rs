//! Anahtarlık ekranı (Termius'taki Keychain gibi): kasadaki SSH anahtarları.
//! Düzen `resources/ui/keychain-page.ui`; kasa kuralları ADR 0007.
//!
//! - Kasa kilitliyse yalnızca kilit açma (ilk kez: oluşturma) ekranı görünür.
//! - Anahtar üretme/içe aktarma: `ssh-keygen` doğrular (`model::ssh_keys`),
//!   genel anahtar ve parmak izi çıkarılır; özel anahtar yalnızca kasaya yazılır.
//! - İçe aktarılan dosyaya dokunulmaz (silinmez, değiştirilmez).
//! - Kullanıcı mesajları `toast` sinyaliyle gider.

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{HostLabel, KeyId, Secret, VaultKey};
use gtk::glib::subclass::Signal;
use gtk::{gio, glib};

use super::dialogs;
use super::key_card::KeyCard;
use super::vault_ui;
use crate::model::VaultService;
use crate::model::ssh_keys::KeyTools;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/keychain-page.ui")]
    pub struct KeychainPage {
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub locked_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub unlock_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub keys_flow: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub empty_status: TemplateChild<adw::StatusPage>,

        pub vault: OnceCell<VaultService>,
        pub tools: OnceCell<KeyTools>,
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

fn install_actions(klass: &mut <imp::KeychainPage as ObjectSubclass>::Class) {
    klass.install_action("keychain.unlock", None, |page, _, _| page.unlock());
    klass.install_action("keychain.lock", None, |page, _, _| page.vault().lock());
    klass.install_action("keychain.change-password", None, |page, _, _| {
        let target = page.clone();
        vault_ui::change_password(page, page.vault(), move |result| match result {
            Ok(()) => target.toast("Ana parola değiştirildi"),
            Err(e) => target.toast(&e),
        });
    });
    klass.install_action("keychain.generate", None, |page, _, _| page.ask_generate());
    klass.install_action("keychain.import-file", None, |page, _, _| {
        page.import_file();
    });
    klass.install_action("keychain.import-text", None, |page, _, _| {
        page.ask_import_text();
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
        super::key_card::actions::RENAME,
        Some(glib::VariantTy::STRING),
        |page, _, v| {
            if let Some(id) = key_param(v) {
                page.ask_rename(id);
            }
        },
    );
    klass.install_action(
        super::key_card::actions::PASSPHRASE,
        Some(glib::VariantTy::STRING),
        |page, _, v| {
            if let Some(id) = key_param(v) {
                page.ask_passphrase(id);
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
    pub fn new(vault: &VaultService, tools: KeyTools) -> Self {
        let page: Self = glib::Object::new();
        let _ = page.imp().vault.set(vault.clone());
        let _ = page.imp().tools.set(tools);
        vault.connect_changed(glib::clone!(
            #[weak]
            page,
            move |_| page.refresh()
        ));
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

    fn tools(&self) -> &KeyTools {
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
            let (description, button) = if !vault.is_available() {
                ("Kasa kullanılamıyor: ev dizini bulunamadı.", None)
            } else if vault.exists() {
                (
                    "Anahtarlar ve kayıtlı parolalar şifreli kasada. Görmek için kilidi aç.",
                    Some("Kilidi aç"),
                )
            } else {
                (
                    "SSH anahtarlarını ve host parolalarını ana parolayla şifrelenmiş bir \
                     kasada sakla. Kasa yalnızca bu bilgisayarda durur.",
                    Some("Kasa oluştur"),
                )
            };
            imp.locked_page.set_description(Some(description));
            imp.unlock_button.set_visible(button.is_some());
            imp.unlock_button.set_label(button.unwrap_or_default());
            imp.stack.set_visible_child_name("locked");
            return;
        };

        imp.keys_flow.remove_all();
        let keys = data.keys();
        for key in &keys {
            let card = KeyCard::default();
            card.bind(key, data.key_usage(&key.id));
            imp.keys_flow.append(&card);
        }
        imp.keys_flow.set_visible(!keys.is_empty());
        imp.empty_status.set_visible(keys.is_empty());
        imp.count_label
            .set_label(&format!("{} anahtar", keys.len()));
        imp.stack.set_visible_child_name("keys");
    }

    fn unlock(&self) {
        vault_ui::unlock(self, self.vault(), None, None, |_| {});
    }

    // --- Ekleme ---

    /// Yeni Ed25519 anahtar: ad sorulur, üretilir, genel anahtar panoya kopyalanır.
    fn ask_generate(&self) {
        let page = self.clone();
        dialogs::ask_name(
            self,
            "Yeni SSH anahtarı",
            "Ed25519 anahtar oluşturulur ve kasaya kaydedilir. Genel anahtar panoya \
             kopyalanır; sunucunun ~/.ssh/authorized_keys dosyasına ekle.",
            "Oluştur",
            "",
            |s| HostLabel::new(s).is_ok(),
            move |name| {
                let Ok(label) = HostLabel::new(&name) else {
                    return;
                };
                let page = page.clone();
                glib::spawn_future_local(async move {
                    match page.tools().generate(&label).await {
                        Ok(private) => page.add_key(label, private, None, None).await,
                        Err(e) => page.toast(&e),
                    }
                });
            },
        );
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
                        match read_key_file(&file).await {
                            Ok((text, public)) => {
                                page.ask_label_and_passphrase(&name, text, public).await;
                            }
                            Err(e) => page.toast(&e),
                        }
                    });
                }
            ),
        );
    }

    /// Anahtarı metin olarak yapıştırma penceresi.
    fn ask_import_text(&self) {
        let text = gtk::TextView::builder()
            .monospace(true)
            .wrap_mode(gtk::WrapMode::Char)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&text)
            .min_content_height(160)
            .css_classes(["card"])
            .build();
        let dialog = adw::AlertDialog::builder()
            .heading("Anahtarı yapıştır")
            .body("OpenSSH özel anahtarının tamamını yapıştır (-----BEGIN OPENSSH PRIVATE KEY----- …).")
            .extra_child(&scroller)
            .default_response("ok")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Vazgeç"), ("ok", "Devam")]);
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        dialog.connect_response(
            Some("ok"),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                #[weak]
                text,
                move |_, _| {
                    let buffer = text.buffer();
                    let secret =
                        Secret::new(buffer.text(&buffer.start_iter(), &buffer.end_iter(), false));
                    buffer.set_text("");
                    glib::spawn_future_local(async move {
                        page.ask_label_and_passphrase("", secret, None).await;
                    });
                }
            ),
        );
        dialog.present(Some(self));
        text.grab_focus();
    }

    /// İçe aktarılan anahtar: doğrulanır, ad (ve şifreliyse parolası) sorulur.
    /// `public`: dosyanın yanındaki `.pub` (şifreli anahtarda genel anahtar için).
    async fn ask_label_and_passphrase(
        &self,
        suggested: &str,
        private: Secret,
        public: Option<String>,
    ) {
        let info = match self
            .tools()
            .inspect(&private, None, public.as_deref())
            .await
        {
            Ok(info) => info,
            Err(e) => return self.toast(&e),
        };
        // Eski biçimde şifreli anahtar parolasız okunamaz: parola zorunlu.
        let needs_pass = info.fingerprint.is_none();
        let name = adw::EntryRow::builder()
            .title("Ad")
            .text(suggested)
            .activates_default(true)
            .build();
        let passphrase = adw::PasswordEntryRow::builder()
            .title(if needs_pass {
                "Anahtar parolası"
            } else {
                "Anahtar parolası (boşsa her bağlantıda sorulur)"
            })
            .activates_default(true)
            .visible(info.encrypted)
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        list.append(&name);
        list.append(&passphrase);
        let body = match &info.fingerprint {
            Some(fp) if info.encrypted => format!(
                "{} · {}\nBu anahtar parolalı. Parolayı kaydedersen bağlanırken otomatik verilir.",
                fp.algorithm, fp.fingerprint
            ),
            Some(fp) => format!("{} · {}", fp.algorithm, fp.fingerprint),
            None => "Bu anahtar parolalı ve eski biçimde; okumak için parolası gerekli.".into(),
        };
        let dialog = adw::AlertDialog::builder()
            .heading("Anahtarı içe aktar")
            .body(body)
            .extra_child(&list)
            .default_response("ok")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Vazgeç"), ("ok", "Kasaya ekle")]);
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        let valid = glib::clone!(
            #[weak]
            name,
            #[weak]
            passphrase,
            #[upgrade_or]
            false,
            move || {
                HostLabel::new(&name.text()).is_ok()
                    && !(needs_pass && passphrase.text().is_empty())
            }
        );
        dialog.set_response_enabled("ok", valid());
        let valid = Rc::new(valid);
        name.connect_changed(glib::clone!(
            #[weak]
            dialog,
            #[strong]
            valid,
            move |_| dialog.set_response_enabled("ok", valid())
        ));
        passphrase.connect_changed(glib::clone!(
            #[weak]
            dialog,
            #[strong]
            valid,
            move |_| dialog.set_response_enabled("ok", valid())
        ));
        dialog.connect_response(
            Some("ok"),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                #[weak]
                name,
                #[weak]
                passphrase,
                move |_, _| {
                    let Ok(label) = HostLabel::new(&name.text()) else {
                        return;
                    };
                    let pass = Secret::new(passphrase.text().as_str());
                    passphrase.set_text("");
                    let pass = (!pass.is_empty()).then_some(pass);
                    let (private, public) = (private.clone(), public.clone());
                    glib::spawn_future_local(async move {
                        page.add_key(label, private, pass, public).await;
                    });
                }
            ),
        );
        dialog.present(Some(self));
        name.grab_focus();
    }

    async fn add_key(
        &self,
        label: HostLabel,
        private: Secret,
        passphrase: Option<Secret>,
        fallback_public: Option<String>,
    ) {
        let info = match self
            .tools()
            .inspect(&private, passphrase.as_ref(), fallback_public.as_deref())
            .await
        {
            Ok(info) => info,
            Err(e) => return self.toast(&e),
        };
        let Some(fp) = info.fingerprint else {
            return self.toast("Anahtar okunamadı; parolasını kontrol et");
        };
        let Ok(id) = KeyId::new(&glib::uuid_string_random()) else {
            return;
        };
        let public = info.public_key.or(fallback_public).unwrap_or_default();
        let key = VaultKey::new(
            id,
            label,
            fp.algorithm,
            fp.fingerprint,
            public.clone(),
            private,
            passphrase,
        );
        if self.vault().update(move |v| v.add_key(key)).is_err() {
            return;
        }
        if public.is_empty() {
            self.toast("Anahtar kasaya eklendi");
        } else {
            self.clipboard().set_text(&public);
            self.toast("Anahtar kasaya eklendi; genel anahtar panoya kopyalandı");
        }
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

    fn ask_rename(&self, id: KeyId) {
        let Some(key) = self.vault().data().and_then(|d| d.key(&id).cloned()) else {
            return;
        };
        let page = self.clone();
        let initial = key.label().to_string();
        dialogs::ask_name(
            self,
            "Anahtarı yeniden adlandır",
            "",
            "Kaydet",
            &initial,
            |s| HostLabel::new(s).is_ok(),
            move |name| {
                if let Ok(label) = HostLabel::new(&name) {
                    page.update(|v| v.rename_key(&id, &label));
                }
            },
        );
    }

    /// Şifreli anahtarın parolasını kaydeder ya da siler. Girilen parola
    /// `ssh-keygen` ile doğrulanır; parolasız anahtarda kaydedilmez.
    fn ask_passphrase(&self, id: KeyId) {
        let Some(key) = self.vault().data().and_then(|d| d.key(&id).cloned()) else {
            return;
        };
        let entry = adw::PasswordEntryRow::builder()
            .title("Anahtar parolası")
            .activates_default(true)
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        list.append(&entry);
        let saved = key.passphrase.is_some();
        let dialog = adw::AlertDialog::builder()
            .heading("Anahtar parolası")
            .body(if saved {
                "Bu anahtarın parolası kasada kayıtlı ve bağlanırken otomatik verilir. \
                 Değiştirmek için yenisini gir ya da kaydı kaldır."
            } else {
                "Anahtar oluşturulurken (ssh-keygen) belirlenen parolayı gir. Kasaya \
                 kaydedilir ve bağlanırken otomatik verilir; boş kalırsa her \
                 bağlantıda terminalde sorulur."
            })
            .extra_child(&list)
            .default_response("ok")
            .close_response("cancel")
            .build();
        dialog.add_response("cancel", "Vazgeç");
        if saved {
            dialog.add_response("clear", "Kaydı kaldır");
            dialog.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
        }
        dialog.add_response("ok", "Kaydet");
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("ok", false);
        entry.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |row| dialog.set_response_enabled("ok", !row.text().is_empty())
        ));
        let page = self.clone();
        let focus = entry.clone();
        dialog.connect_response(None, move |_, response| match response {
            "ok" => {
                let pass = Secret::new(entry.text().as_str());
                entry.set_text("");
                let (page, id, private, hint) = (
                    page.clone(),
                    id.clone(),
                    key.private_key.clone(),
                    (!key.public_key.is_empty()).then(|| key.public_key.clone()),
                );
                glib::spawn_future_local(async move {
                    match page
                        .tools()
                        .inspect(&private, Some(&pass), hint.as_deref())
                        .await
                    {
                        Ok(info) if !info.encrypted => {
                            page.toast("Bu anahtarın parolası yok; kaydedilmedi");
                        }
                        Ok(info) => {
                            let public = info.public_key;
                            page.update(|v| {
                                v.set_key_passphrase(&id, Some(pass));
                                if let Some(public) = public {
                                    v.set_key_public(&id, public);
                                }
                            });
                            page.toast("Anahtar parolası kaydedildi");
                        }
                        Err(e) => page.toast(&e),
                    }
                });
            }
            "clear" => {
                page.update(|v| v.set_key_passphrase(&id, None));
                page.toast("Anahtar parolası kasadan kaldırıldı");
            }
            _ => entry.set_text(""),
        });
        dialog.present(Some(self));
        focus.grab_focus();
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

/// Kullanıcının seçtiği anahtar dosyasını okur (en fazla 64 KiB); yanında
/// `.pub` varsa genel anahtarı da.
async fn read_key_file(file: &gio::File) -> Result<(Secret, Option<String>), String> {
    let info = file
        .query_info_future(
            gio::FILE_ATTRIBUTE_STANDARD_SIZE,
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
        )
        .await
        .map_err(|e| e.to_string())?;
    if usize::try_from(info.size()).map_or(true, |s| s > domain::keygen::MAX_KEY_LEN) {
        return Err("Dosya bir SSH anahtarı için çok büyük".into());
    }
    let (bytes, _) = file
        .load_contents_future()
        .await
        .map_err(|e| e.to_string())?;
    let bytes = zeroize::Zeroizing::new(bytes.to_vec());
    let private = std::str::from_utf8(&bytes)
        .map(Secret::new)
        .map_err(|_| "Dosya metin değil; SSH özel anahtarı seç".to_string())?;
    let public = match file.parent().zip(file.basename()) {
        Some((dir, name)) => {
            let mut pub_name = name.into_os_string();
            pub_name.push(".pub");
            dir.child(pub_name)
                .load_contents_future()
                .await
                .ok()
                .and_then(|(b, _)| String::from_utf8(b.to_vec()).ok())
                .and_then(|t| domain::keygen::parse_public_key(&t))
        }
        None => None,
    };
    Ok((private, public))
}
