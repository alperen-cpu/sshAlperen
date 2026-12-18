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
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub label_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub new_passphrase_row: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub paste_box: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub private_text: TemplateChild<gtk::TextView>,
        #[template_child]
        pub details_section: TemplateChild<gtk::Label>,
        #[template_child]
        pub details_box: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub fingerprint_value: TemplateChild<gtk::Label>,
        #[template_child]
        pub public_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub public_value: TemplateChild<gtk::Label>,
        #[template_child]
        pub copy_public_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub usage_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub usage_chips: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub usage_empty: TemplateChild<gtk::Label>,
        #[template_child]
        pub passphrase_section: TemplateChild<gtk::Label>,
        #[template_child]
        pub passphrase_box: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub passphrase_row: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub clear_passphrase_row: TemplateChild<gtk::ListBoxRow>,
        #[template_child]
        pub note_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub success_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub error_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub error_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub caption_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub footer_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub delete_button: TemplateChild<gtk::Button>,

        pub vault: OnceCell<VaultService>,
        pub tools: OnceCell<KeyTools>,
        pub target: OnceCell<KeyEditTarget>,
        /// Kullanan hostların görünen adı (ana sayfa verir).
        pub host_names: OnceCell<HostNames>,
        /// Dosyadan içe aktarmada: anahtar parolasız okunamıyor (eski biçim).
        pub needs_passphrase: Cell<bool>,
        /// `ssh-keygen` çalışıyor: kaydet düğmesi kapalı.
        pub busy: Cell<bool>,
        /// Yeni anahtar oluşturuldu: ad değişene kadar yeniden oluşturulmaz.
        pub done: Cell<bool>,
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
            self.new_passphrase_row.set_text("");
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
        imp.new_passphrase_row.set_text("");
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
        // Düzenlemede odak verilmez: ad seçili açılıp yanlışlıkla silinmesin.
        match self.target() {
            KeyEditTarget::Paste => imp.private_text.grab_focus(),
            KeyEditTarget::Edit(_) => false,
            _ => imp.label_row.grab_focus(),
        };
    }

    /// Ekran görüntüsü için: alanları doldurup kaydeder (`devtools`).
    pub fn run_sample(&self, label: &str, private: Option<&str>) {
        let imp = self.imp();
        imp.label_row.set_text(label);
        match private {
            Some(text) => imp.private_text.buffer().set_text(text),
            // Yeni anahtar parolalı oluşturulur (askpass yolu da denenmiş olur).
            None => imp.new_passphrase_row.set_text("ornek-parola"),
        }
        self.save();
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
        match self.target().clone() {
            KeyEditTarget::Generate => {
                imp.title_label.set_label("Yeni SSH anahtarı");
                imp.save_button.set_label("Oluştur");
                imp.new_passphrase_row.set_visible(true);
                imp.new_passphrase_row.set_tooltip_text(Some(
                    "Boş bırakılabilir: kasa zaten şifreli. Verilirse anahtar bu parolayla \
                     şifrelenir; parola kasaya kaydedilir ve bağlanırken otomatik verilir.",
                ));
                self.set_caption(
                    "Tür: Ed25519. Özel anahtar yalnızca kasaya yazılır, diske düz dosya \
                     olarak çıkmaz.",
                );
            }
            KeyEditTarget::Paste => {
                imp.title_label.set_label("Anahtarı yapıştır");
                imp.save_button.set_label("Kasaya ekle");
                imp.paste_box.set_visible(true);
                imp.passphrase_box.set_visible(true);
                imp.passphrase_row.set_tooltip_text(Some(
                    "Parolalı anahtarlar için. Kasaya kaydedilir ve bağlanırken otomatik \
                     verilir; parolasız anahtarda boş bırak.",
                ));
            }
            KeyEditTarget::File { name, .. } => {
                imp.title_label.set_label("Anahtarı içe aktar");
                imp.save_button.set_label("Kasaya ekle");
                imp.label_row.set_text(&name);
                self.inspect_file();
            }
            KeyEditTarget::Edit(_) => {
                let Some(key) = self.editing() else {
                    return;
                };
                imp.title_label.set_label("Anahtarı düzenle");
                imp.label_row.set_text(key.label().as_str());
                let users = self
                    .vault()
                    .data()
                    .map(|d| d.key_users(&key.id))
                    .unwrap_or_default();
                self.show_details(&key.algorithm, &key.fingerprint, &key.public_key);
                self.show_users(&users);
                self.show_passphrase_section();
                // Kayıtlı parola alanda gizli durur (host panelindeki parola gibi);
                // göz düğmesiyle görülebilir.
                if let Some(pass) = &key.passphrase {
                    imp.passphrase_row.set_text(pass.expose());
                    imp.clear_passphrase_row.set_visible(true);
                } else {
                    self.set_note(
                        "Anahtar oluşturulurken (ssh-keygen) belirlenen parola. Kaydedersen \
                         bağlanırken otomatik verilir; boşsa her bağlantıda terminalde sorulur. \
                         Parolasız anahtarda boş bırak.",
                    );
                }
                imp.footer_label.set_visible(!key.public_key.is_empty());
                self.sync_footer();
                imp.delete_button.set_visible(true);
            }
        }
        imp.usage_row
            .set_visible(matches!(self.target(), KeyEditTarget::Edit(_)));
        self.validate();
    }

    /// "Genel anahtarı … ekle. Sunucuya yükle… YENİ": bağlantı `win.install-key`
    /// eylemini çalıştırır (ADR 0020). Rozet rengi temaya göre (markup CSS
    /// değişkeni okuyamaz).
    fn sync_footer(&self) {
        let badge = if adw::StyleManager::default().is_dark() {
            "#34d399"
        } else {
            "#0a7a5c"
        };
        self.imp().footer_label.set_markup(&format!(
            "Genel anahtarı sunucunun ~/.ssh/authorized_keys dosyasına ekle. \
             <a href=\"install\">Sunucuya yükle…</a> \
             <span size=\"small\" weight=\"bold\" foreground=\"{badge}\">YENİ</span>"
        ));
    }

    fn set_note(&self, text: &str) {
        let label = &self.imp().note_label;
        label.set_label(text);
        label.set_visible(!text.is_empty());
    }

    fn set_caption(&self, text: &str) {
        let label = &self.imp().caption_label;
        label.set_label(text);
        label.set_visible(!text.is_empty());
    }

    /// "ANAHTAR PAROLASI" başlığı ve kutusu.
    fn show_passphrase_section(&self) {
        let imp = self.imp();
        imp.passphrase_section.set_visible(true);
        imp.passphrase_box.set_visible(true);
    }

    /// Kullanan hostlar: gri çipler (tuvaldeki gibi), sığmayan alt satıra geçer.
    fn show_users(&self, users: &[HostKey]) {
        let imp = self.imp();
        imp.usage_chips.remove_all();
        imp.usage_chips.set_visible(!users.is_empty());
        imp.usage_empty.set_visible(users.is_empty());
        let names = imp.host_names.get();
        for host in users {
            let name = names
                .and_then(|f| f.name(host))
                .unwrap_or_else(|| match host {
                    HostKey::Config(alias) => alias.to_string(),
                    HostKey::Saved(id) => format!("Kayıtlı host {id}"),
                });
            let chip = gtk::Label::builder()
                .label(&name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(24)
                .tooltip_text(&name)
                .css_classes(["tag-chip", "card-chip"])
                .build();
            imp.usage_chips.append(&chip);
        }
    }

    fn show_details(&self, algorithm: &str, fingerprint: &str, public: &str) {
        let imp = self.imp();
        imp.details_section.set_visible(true);
        imp.details_box.set_visible(true);
        imp.fingerprint_value.set_label(&if algorithm.is_empty() {
            fingerprint.to_string()
        } else {
            format!(
                "{} · {fingerprint}",
                super::key_card::algorithm_name(algorithm).to_uppercase()
            )
        });
        imp.public_row.set_visible(!public.is_empty());
        imp.public_value.set_label(public);
        imp.public_value.set_tooltip_text(Some(public));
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
                            editor.show_passphrase_section();
                            editor.set_note(if info.fingerprint.is_none() {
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
        self.imp().footer_label.connect_activate_link(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            #[upgrade_or]
            glib::Propagation::Stop,
            move |_, uri| {
                if uri == "install"
                    && let KeyEditTarget::Edit(id) = editor.target().clone()
                {
                    let _ = editor.activate_action(
                        &format!("win.{}", crate::actions::win::INSTALL_KEY),
                        Some(&id.as_str().to_variant()),
                    );
                }
                glib::Propagation::Stop
            }
        ));
        adw::StyleManager::default().connect_dark_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.sync_footer()
        ));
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
            imp.new_passphrase_row.upcast_ref(),
        ] {
            row.connect_changed(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| editor.form_changed()
            ));
        }
        for row in [
            imp.label_row.upcast_ref::<adw::EntryRow>(),
            imp.passphrase_row.upcast_ref(),
            imp.new_passphrase_row.upcast_ref(),
        ] {
            row.connect_entry_activated(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| editor.save()
            ));
        }
        imp.private_text.buffer().connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.form_changed()
        ));
        imp.copy_public_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                let public = editor.imp().public_value.label();
                if !public.is_empty() {
                    editor.clipboard().set_text(&public);
                    editor.toast("Genel anahtar panoya kopyalandı");
                }
            }
        ));
        imp.passphrase_box.connect_row_activated(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_, row| {
                if row
                    == editor
                        .imp()
                        .clear_passphrase_row
                        .upcast_ref::<gtk::ListBoxRow>()
                {
                    editor.clear_passphrase();
                }
            }
        ));
        imp.delete_button.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.ask_delete()
        ));
    }

    fn form_changed(&self) {
        let imp = self.imp();
        if imp.done.replace(false) {
            imp.success_label.set_visible(false);
        }
        self.clear_error();
        self.validate();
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
            .set_sensitive(label_ok && content_ok && !imp.busy.get() && !imp.done.get());
    }

    fn set_busy(&self, busy: bool) {
        self.imp().busy.set(busy);
        self.validate();
    }

    fn show_error(&self, msg: &str) {
        let imp = self.imp();
        imp.error_label.set_label(msg);
        imp.error_box.set_visible(true);
        self.error_bell();
    }

    fn clear_error(&self) {
        self.imp().error_box.set_visible(false);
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
        let new_passphrase =
            Some(Secret::new(imp.new_passphrase_row.text().as_str())).filter(|p| !p.is_empty());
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
                let generating = matches!(editor.target(), KeyEditTarget::Generate);
                let result = match editor.target().clone() {
                    KeyEditTarget::Generate => {
                        match editor
                            .tools()
                            .generate(&label, new_passphrase.as_ref())
                            .await
                        {
                            Ok(private) => editor.add(label, private, new_passphrase, None).await,
                            Err(e) => Err(e),
                        }
                    }
                    KeyEditTarget::Paste => {
                        let private = pasted.expect("yapıştırma kipinde metin okunur");
                        editor.add(label, private, passphrase, None).await
                    }
                    KeyEditTarget::File {
                        private, public, ..
                    } => editor.add(label, private, passphrase, public).await,
                    KeyEditTarget::Edit(id) => editor
                        .save_edit(&id, label, passphrase)
                        .await
                        .map(|saved| saved.then_some("Anahtar kaydedildi")),
                };
                editor.set_busy(false);
                match result {
                    // Yeni anahtarda panel açık kalır, sonuç panelde yazar
                    // (tuvalde C); ad değişince yenisi oluşturulabilir.
                    Ok(Some(msg)) if generating => {
                        let imp = editor.imp();
                        imp.success_label.set_label(&format!("✓ {msg}"));
                        imp.success_label.set_visible(true);
                        imp.done.set(true);
                        editor.validate();
                    }
                    Ok(msg) => {
                        if let Some(msg) = msg {
                            editor.toast(msg);
                        }
                        editor.close();
                    }
                    Err(e) => editor.show_error(&e),
                }
            }
        ));
    }

    /// Anahtarı doğrular ve kasaya ekler; genel anahtar panoya kopyalanır.
    /// Dönen metin kullanıcıya gösterilecek sonuçtur.
    async fn add(
        &self,
        label: HostLabel,
        private: Secret,
        passphrase: Option<Secret>,
        fallback_public: Option<String>,
    ) -> Result<Option<&'static str>, String> {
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
            Ok(Some("Anahtar kasaya eklendi"))
        } else {
            self.clipboard().set_text(&public);
            Ok(Some(
                "Anahtar kasaya eklendi; genel anahtar panoya kopyalandı",
            ))
        }
    }

    /// Ad ve (değiştiyse) parola. Yeni parola `ssh-keygen` ile doğrulanır;
    /// parolasız anahtarda kaydedilmez. Boş alan kayıtlı parolayı silmez
    /// ("Kayıtlı parolayı kaldır" bunun için). Bir şey değiştiyse `true`.
    async fn save_edit(
        &self,
        id: &KeyId,
        label: HostLabel,
        passphrase: Option<Secret>,
    ) -> Result<bool, String> {
        let key = self.editing().ok_or("Anahtar kasada bulunamadı")?;
        let passphrase = passphrase.filter(|p| {
            key.passphrase
                .as_ref()
                .is_none_or(|saved| saved.expose() != p.expose())
        });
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
        if !renamed && passphrase.is_none() {
            return Ok(false);
        }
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
        Ok(true)
    }

    fn clear_passphrase(&self) {
        let KeyEditTarget::Edit(id) = self.target().clone() else {
            return;
        };
        match self.vault().update(|v| v.set_key_passphrase(&id, None)) {
            Ok(()) => {
                let imp = self.imp();
                imp.clear_passphrase_row.set_visible(false);
                imp.passphrase_row.set_text("");
                self.set_note(
                    "Parola kaldırıldı; bağlanırken terminalde sorulur. Yeniden kaydetmek \
                     için buraya yaz.",
                );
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
