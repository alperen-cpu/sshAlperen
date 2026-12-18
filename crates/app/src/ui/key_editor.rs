//! Anahtarlıkta sağdan açılan anahtar paneli. Düzen `resources/ui/key-editor.ui`.
//!
//! Kipler ([`KeyEditTarget`]): yeni Ed25519 anahtar, metin olarak yapıştırma,
//! dosyadan içe aktarma, kasadaki anahtarı düzenleme (ad, parola, silme).
//! Anahtar `ssh-keygen` ile doğrulanır (`model::ssh_keys`); özel anahtar
//! yalnızca kasaya yazılır (ADR 0007). Hatalar panelin içinde gösterilir;
//! başarı mesajları `toast` sinyaliyle gider.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{HostKey, HostLabel, KeyId, Secret, VaultKey};
use gtk::glib;
use gtk::glib::subclass::Signal;

use super::dialogs;
use super::host_card::tag_color_class;
use crate::model::VaultService;
use crate::model::ssh_keys::KeyTools;

/// Hostun görünen adı (bilinmiyorsa `None`). Anahtar paneli host listesini
/// tutmaz; ana sayfa bu çözücüyü verir.
type NameFn = dyn Fn(&HostKey) -> Option<String>;

#[derive(Clone)]
pub struct HostNames(Rc<NameFn>);

impl HostNames {
    pub fn new(f: impl Fn(&HostKey) -> Option<String> + 'static) -> Self {
        Self(Rc::new(f))
    }

    fn name(&self, key: &HostKey) -> Option<String> {
        (self.0)(key)
    }
}

impl std::fmt::Debug for HostNames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostNames")
    }
}

/// Panelin ne için açıldığı.
#[derive(Debug, Clone)]
pub enum KeyEditTarget {
    Generate,
    Paste,
    /// Dosyadan okunmuş anahtar. `public`: yanındaki `.pub` (varsa).
    File {
        name: String,
        private: Secret,
        public: Option<String>,
    },
    Edit(KeyId),
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/key-editor.ui")]
    pub struct KeyEditor {
        #[template_child]
        pub title_widget: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub main_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub label_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub paste_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub private_text: TemplateChild<gtk::TextView>,
        #[template_child]
        pub details_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub fingerprint_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub public_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub copy_public_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub usage_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub usage_chips: TemplateChild<gtk::Box>,
        #[template_child]
        pub passphrase_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub passphrase_row: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub clear_passphrase_row: TemplateChild<adw::ButtonRow>,
        #[template_child]
        pub error_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub error_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub danger_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub delete_row: TemplateChild<adw::ButtonRow>,

        pub vault: OnceCell<VaultService>,
        pub tools: OnceCell<KeyTools>,
        pub target: OnceCell<KeyEditTarget>,
        /// Kullanan hostların görünen adı (ana sayfa verir).
        pub host_names: OnceCell<HostNames>,
        /// Dosyadan içe aktarmada: anahtar parolasız okunamıyor (eski biçim).
        pub needs_passphrase: Cell<bool>,
        /// `ssh-keygen` çalışıyor: kaydet düğmesi kapalı.
        pub busy: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for KeyEditor {
        const NAME: &'static str = "SshAlperenKeyEditor";
        type Type = super::KeyEditor;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for KeyEditor {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("closed").build(),
                    Signal::builder("toast")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }

        fn dispose(&self) {
            // Yapıştırılan anahtar ve parola panelde kalmasın.
            self.private_text.buffer().set_text("");
            self.passphrase_row.set_text("");
        }
    }

    impl WidgetImpl for KeyEditor {}
    impl BinImpl for KeyEditor {}
}

glib::wrapper! {
    pub struct KeyEditor(ObjectSubclass<imp::KeyEditor>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl KeyEditor {
    pub fn new(
        vault: &VaultService,
        tools: KeyTools,
        target: KeyEditTarget,
        host_names: HostNames,
    ) -> Self {
        let editor: Self = glib::Object::new();
        let imp = editor.imp();
        let _ = imp.vault.set(vault.clone());
        let _ = imp.tools.set(tools);
        let _ = imp.host_names.set(host_names);
        let _ = imp.target.set(target);
        editor.fill();
        editor.connect_handlers();
        editor
    }

    pub fn close(&self) {
        let imp = self.imp();
        imp.private_text.buffer().set_text("");
        imp.passphrase_row.set_text("");
        self.emit_by_name::<()>("closed", &[]);
    }

    pub fn connect_closed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure("closed", false, glib::closure_local!(move |e: &Self| f(e)))
    }

    pub fn connect_toast<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "toast",
            false,
            glib::closure_local!(move |e: &Self, msg: String| f(e, &msg)),
        )
    }

    pub fn focus_first(&self) {
        let imp = self.imp();
        match self.target() {
            KeyEditTarget::Paste => imp.private_text.grab_focus(),
            _ => imp.label_row.grab_focus(),
        };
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

    fn target(&self) -> &KeyEditTarget {
        self.imp().target.get().expect("new() hedefi ayarlar")
    }

    fn editing(&self) -> Option<VaultKey> {
        match self.target() {
            KeyEditTarget::Edit(id) => self.vault().data().and_then(|d| d.key(id).cloned()),
            _ => None,
        }
    }

    // --- Doldurma ---

    fn fill(&self) {
        let imp = self.imp();
        let title = &imp.title_widget;
        match self.target().clone() {
            KeyEditTarget::Generate => {
                title.set_title("Yeni SSH anahtarı");
                title.set_subtitle("Ed25519");
                imp.save_button.set_label("Oluştur");
                imp.main_group.set_description(Some(
                    "Ed25519 anahtar oluşturulur ve kasaya kaydedilir. Genel anahtar \
                     panoya kopyalanır; sunucunun ~/.ssh/authorized_keys dosyasına ekle.",
                ));
            }
            KeyEditTarget::Paste => {
                title.set_title("Anahtarı yapıştır");
                imp.save_button.set_label("Kasaya ekle");
                imp.paste_group.set_visible(true);
                self.show_passphrase_field(
                    "Anahtar parolalıysa buraya yaz; kasaya kaydedilir ve bağlanırken \
                     otomatik verilir. Parolasız anahtarda boş bırak.",
                );
            }
            KeyEditTarget::File { name, .. } => {
                title.set_title("Anahtarı içe aktar");
                title.set_subtitle(&name);
                imp.save_button.set_label("Kasaya ekle");
                imp.label_row.set_text(&name);
                self.inspect_file();
            }
            KeyEditTarget::Edit(_) => {
                let Some(key) = self.editing() else {
                    return;
                };
                title.set_title("Anahtarı düzenle");
                title.set_subtitle(key.label().as_str());
                imp.label_row.set_text(key.label().as_str());
                let users = self
                    .vault()
                    .data()
                    .map(|d| d.key_users(&key.id))
                    .unwrap_or_default();
                self.show_details(&key.algorithm, &key.fingerprint, &key.public_key);
                self.show_users(&users);
                let saved = key.passphrase.is_some();
                self.show_passphrase_field(if saved {
                    "Parola kasada kayıtlı ve bağlanırken otomatik verilir. Değiştirmek \
                     için yenisini yaz."
                } else {
                    "Anahtar oluşturulurken (ssh-keygen) belirlenen parola. Kaydedersen \
                     bağlanırken otomatik verilir; boşsa her bağlantıda terminalde sorulur. \
                     Parolasız anahtarda boş bırak."
                });
                if saved {
                    imp.passphrase_row.set_title("Yeni anahtar parolası");
                }
                imp.clear_passphrase_row.set_visible(saved);
                imp.danger_group.set_visible(true);
            }
        }
        if !matches!(self.target(), KeyEditTarget::Edit(_)) {
            imp.usage_row.set_visible(false);
        }
        self.validate();
    }

    /// Kullanan hostlar: renkli çipler (renk addan türetilir, etiketlerle aynı).
    fn show_users(&self, users: &[HostKey]) {
        let imp = self.imp();
        imp.usage_row.set_visible(true);
        while let Some(child) = imp.usage_chips.first_child() {
            imp.usage_chips.remove(&child);
        }
        imp.usage_row.set_subtitle(if users.is_empty() {
            "Hiçbir host kullanmıyor"
        } else {
            ""
        });
        imp.usage_chips.set_visible(!users.is_empty());
        // Satır sonunda yer dar: ilk üç host, kalanı "+N" çipinde.
        const SHOWN: usize = 3;
        let names = imp.host_names.get();
        let mut all = Vec::new();
        for host in users {
            let name = names
                .and_then(|f| f.name(host))
                .unwrap_or_else(|| match host {
                    HostKey::Config(alias) => alias.to_string(),
                    HostKey::Saved(id) => format!("Kayıtlı host {id}"),
                });
            all.push(name);
        }
        for name in all.iter().take(SHOWN) {
            let chip = gtk::Label::builder()
                .label(name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(16)
                .tooltip_text(name)
                .css_classes(["tag-chip", tag_color_class(name)])
                .build();
            imp.usage_chips.append(&chip);
        }
        if all.len() > SHOWN {
            let chip = gtk::Label::builder()
                .label(format!("+{}", all.len() - SHOWN))
                .tooltip_text(all[SHOWN..].join(", "))
                .css_classes(["tag-chip"])
                .build();
            imp.usage_chips.append(&chip);
        }
    }

    fn show_details(&self, algorithm: &str, fingerprint: &str, public: &str) {
        let imp = self.imp();
        imp.details_group.set_visible(true);
        imp.fingerprint_row.set_subtitle(&if algorithm.is_empty() {
            fingerprint.to_string()
        } else {
            format!("{algorithm} · {fingerprint}")
        });
        imp.public_row.set_visible(!public.is_empty());
        imp.public_row.set_subtitle(public);
    }

    fn show_passphrase_field(&self, description: &str) {
        let imp = self.imp();
        imp.passphrase_group.set_visible(true);
        imp.passphrase_group.set_description(Some(description));
    }

    /// Dosyadan gelen anahtarı hemen okur: parmak izi gösterilir, parolalıysa
    /// parola alanı açılır.
    fn inspect_file(&self) {
        let KeyEditTarget::File {
            private, public, ..
        } = self.target().clone()
        else {
            return;
        };
        self.set_busy(true);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            async move {
                let result = editor
                    .tools()
                    .inspect(&private, None, public.as_deref())
                    .await;
                editor.set_busy(false);
                match result {
                    Ok(info) => {
                        let public = info.public_key.or(public).unwrap_or_default();
                        match &info.fingerprint {
                            Some(fp) => {
                                editor.show_details(&fp.algorithm, &fp.fingerprint, &public)
                            }
                            None => editor.show_details(
                                "",
                                "Parolası girilince okunur (eski biçimde parolalı anahtar)",
                                &public,
                            ),
                        }
                        if info.encrypted {
                            editor
                                .imp()
                                .needs_passphrase
                                .set(info.fingerprint.is_none());
                            editor.show_passphrase_field(if info.fingerprint.is_none() {
                                "Bu anahtar parolalı ve eski biçimde: okumak için parolası gerekli. \
                                 Kasaya kaydedilir, bağlanırken otomatik verilir."
                            } else {
                                "Bu anahtar parolalı. Parolayı kaydedersen bağlanırken otomatik \
                                 verilir; boş bırakırsan her bağlantıda terminalde sorulur."
                            });
                        }
                    }
                    Err(e) => {
                        editor.show_error(&e);
                        editor.imp().save_button.set_sensitive(false);
                        return;
                    }
                }
                editor.validate();
            }
        ));
    }

    // --- Olaylar ---

    fn connect_handlers(&self) {
        let imp = self.imp();
        imp.cancel_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.close()
        ));
        imp.save_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.save()
        ));
        for row in [
            imp.label_row.upcast_ref::<gtk::Editable>(),
            imp.passphrase_row.upcast_ref(),
        ] {
            row.connect_changed(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| {
                    editor.clear_error();
                    editor.validate();
                }
            ));
        }
        imp.label_row.connect_entry_activated(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.save()
        ));
        imp.passphrase_row.connect_entry_activated(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.save()
        ));
        imp.private_text.buffer().connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                editor.clear_error();
                editor.validate();
            }
        ));
        imp.copy_public_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                let public = editor.imp().public_row.subtitle().unwrap_or_default();
                if !public.is_empty() {
                    editor.clipboard().set_text(&public);
                    editor.toast("Genel anahtar panoya kopyalandı");
                }
            }
        ));
        imp.clear_passphrase_row.connect_activated(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.clear_passphrase()
        ));
        imp.delete_row.connect_activated(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.ask_delete()
        ));
    }

    fn validate(&self) {
        let imp = self.imp();
        let label_ok = HostLabel::new(&imp.label_row.text()).is_ok();
        if label_ok || imp.label_row.text().is_empty() {
            imp.label_row.remove_css_class("error");
        } else {
            imp.label_row.add_css_class("error");
        }
        let content_ok = match self.target() {
            KeyEditTarget::Paste => {
                let buffer = imp.private_text.buffer();
                buffer.start_iter() != buffer.end_iter()
            }
            KeyEditTarget::File { .. } => {
                !(imp.needs_passphrase.get() && imp.passphrase_row.text().is_empty())
            }
            _ => true,
        };
        imp.save_button
            .set_sensitive(label_ok && content_ok && !imp.busy.get());
    }

    fn set_busy(&self, busy: bool) {
        self.imp().busy.set(busy);
        self.validate();
    }

    fn show_error(&self, msg: &str) {
        let imp = self.imp();
        imp.error_row.set_subtitle(msg);
        imp.error_group.set_visible(true);
        self.error_bell();
    }

    fn clear_error(&self) {
        self.imp().error_group.set_visible(false);
    }

    fn passphrase(&self) -> Option<Secret> {
        let pass = Secret::new(self.imp().passphrase_row.text().as_str());
        (!pass.is_empty()).then_some(pass)
    }

    // --- Kaydetme ---

    fn save(&self) {
        let imp = self.imp();
        if !imp.save_button.is_sensitive() {
            return;
        }
        let Ok(label) = HostLabel::new(&imp.label_row.text()) else {
            return;
        };
        self.clear_error();
        self.set_busy(true);
        let passphrase = self.passphrase();
        let pasted = match self.target() {
            KeyEditTarget::Paste => {
                let buffer = imp.private_text.buffer();
                let text = zeroize::Zeroizing::new(
                    buffer
                        .text(&buffer.start_iter(), &buffer.end_iter(), false)
                        .to_string(),
                );
                Some(Secret::new(
                    domain::keygen::normalize_private_key(&text).as_str(),
                ))
            }
            _ => None,
        };
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            async move {
                let result = match editor.target().clone() {
                    KeyEditTarget::Generate => match editor.tools().generate(&label).await {
                        Ok(private) => editor.add(label, private, None, None).await,
                        Err(e) => Err(e),
                    },
                    KeyEditTarget::Paste => {
                        let private = pasted.expect("yapıştırma kipinde metin okunur");
                        editor.add(label, private, passphrase, None).await
                    }
                    KeyEditTarget::File {
                        private, public, ..
                    } => editor.add(label, private, passphrase, public).await,
                    KeyEditTarget::Edit(id) => editor.save_edit(&id, label, passphrase).await,
                };
                editor.set_busy(false);
                match result {
                    Ok(()) => editor.close(),
                    Err(e) => editor.show_error(&e),
                }
            }
        ));
    }

    /// Anahtarı doğrular ve kasaya ekler; genel anahtar panoya kopyalanır.
    async fn add(
        &self,
        label: HostLabel,
        private: Secret,
        passphrase: Option<Secret>,
        fallback_public: Option<String>,
    ) -> Result<(), String> {
        let info = self
            .tools()
            .inspect(&private, passphrase.as_ref(), fallback_public.as_deref())
            .await?;
        let fp = info
            .fingerprint
            .ok_or("Bu anahtar parolalı ve eski biçimde; okumak için parolasını yukarıya yaz.")?;
        let id = KeyId::new(&glib::uuid_string_random()).map_err(|e| e.to_string())?;
        let public = info.public_key.or(fallback_public).unwrap_or_default();
        // Parolasız anahtara parola kaydedilmez.
        let passphrase = passphrase.filter(|_| info.encrypted);
        let key = VaultKey::new(
            id,
            label,
            fp.algorithm,
            fp.fingerprint,
            public.clone(),
            private,
            passphrase,
        );
        self.vault().update(move |v| v.add_key(key))?;
        if public.is_empty() {
            self.toast("Anahtar kasaya eklendi");
        } else {
            self.clipboard().set_text(&public);
            self.toast("Anahtar kasaya eklendi; genel anahtar panoya kopyalandı");
        }
        Ok(())
    }

    /// Ad ve (girildiyse) parola. Parola `ssh-keygen` ile doğrulanır;
    /// parolasız anahtarda kaydedilmez.
    async fn save_edit(
        &self,
        id: &KeyId,
        label: HostLabel,
        passphrase: Option<Secret>,
    ) -> Result<(), String> {
        let key = self.editing().ok_or("Anahtar kasada bulunamadı")?;
        let mut public = None;
        if let Some(pass) = &passphrase {
            let hint = (!key.public_key.is_empty()).then(|| key.public_key.clone());
            let info = self
                .tools()
                .inspect(&key.private_key, Some(pass), hint.as_deref())
                .await?;
            if !info.encrypted {
                return Err("Bu anahtarın parolası yok; parola alanını boş bırak.".into());
            }
            public = info.public_key;
        }
        let renamed = key.label() != label;
        if renamed || passphrase.is_some() {
            self.vault().update(|v| {
                if renamed {
                    v.rename_key(id, &label);
                }
                if let Some(pass) = passphrase {
                    v.set_key_passphrase(id, Some(pass));
                    if let Some(public) = public {
                        v.set_key_public(id, public);
                    }
                }
            })?;
            self.toast("Anahtar kaydedildi");
        }
        Ok(())
    }

    fn clear_passphrase(&self) {
        let KeyEditTarget::Edit(id) = self.target().clone() else {
            return;
        };
        match self.vault().update(|v| v.set_key_passphrase(&id, None)) {
            Ok(()) => {
                let imp = self.imp();
                imp.clear_passphrase_row.set_visible(false);
                imp.passphrase_row.set_title("Anahtar parolası");
                imp.passphrase_group.set_description(Some(
                    "Parola kaldırıldı; bağlanırken terminalde sorulur. Yeniden kaydetmek \
                     için buraya yaz.",
                ));
                self.toast("Anahtar parolası kasadan kaldırıldı");
            }
            Err(e) => self.show_error(&e),
        }
    }

    fn ask_delete(&self) {
        let Some(key) = self.editing() else {
            return;
        };
        let usage = self
            .vault()
            .data()
            .map(|d| d.key_usage(&key.id))
            .unwrap_or(0);
        let mut body = format!(
            "“{}” kasadan silinecek. Yedeğin yoksa geri getirilemez.",
            key.label()
        );
        if usage > 0 {
            body.push_str(&format!(
                " {usage} host bu anahtarı kullanıyor; o hostlarda anahtar seçimi kaldırılır."
            ));
        }
        let editor = self.downgrade();
        let vault = self.vault().clone();
        let id = key.id.clone();
        dialogs::confirm(self, "Anahtar silinsin mi?", &body, "Sil", move || {
            let id = id.clone();
            if vault.update(move |v| v.remove_key(&id)).is_ok()
                && let Some(editor) = editor.upgrade()
            {
                editor.close();
            }
        });
    }
}
