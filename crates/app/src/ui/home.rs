//! Sabit "Hostlar" sekmesi. Düzen `resources/ui/home.ui` içindedir.
//!
//! - Gösterilen hostlar: `~/.ssh/config` hostları (`HostsService`) ve
//!   uygulamada kayıtlı hostlar (`LibraryService`); birleştirme
//!   `HostLibrary::items`, neyin görüneceği `domain::arrange` işidir.
//! - Solda görünümler: tüm hostlar, favoriler, son kullanılanlar, anahtarlık,
//!   etiketler. Gruplar Termius gibi "Tüm hostlar" ekranında kutucuktur;
//!   tıklanınca gruba girilir.
//! - Kartlar `HostGrid`te: yalnızca ekranda görünenler kurulur, kaydırdıkça
//!   yeniden kullanılır. Veri değişince liste yeniden hesaplanır ve ızgaraya
//!   verilir; ızgara yalnızca değişen satırları yeniden bağlar. Art arda
//!   gelen değişiklikler tek yenilemede birleşir.
//! - Seçim kipi: birden çok hostta toplu işlem (gruba taşı, etiket, favori, sil).
//! - Sayfa oturum açmaz; isteği `session-requested` sinyaliyle pencereye
//!   bildirir. Kullanıcı mesajları `toast` sinyaliyle gider.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::settings::HostView;
use domain::{
    Destination, GroupName, HostEntry, HostFilter, HostItem, HostKey, HostLibrary, SessionSpec,
    TagName, arrange,
};
use gtk::glib;
use gtk::glib::subclass::Signal;

use super::dialogs;
use super::group_card::group_menu;
use super::host_card::{action_item, actions, escape_mnemonic, tag_color_class};
use super::host_editor::{EditTarget, HostEditor};
use super::host_grid::{GridContent, HostGrid};
use super::key_editor::HostNames;
use super::keychain_page::KeychainPage;
use super::logs_page::LogsPage;
use super::snippets_page::SnippetsPage;
use crate::model::ssh_keys::KeyTools;
use crate::model::{
    HostObject, HostsService, LibraryService, SessionRequest, SettingsService, SnippetService,
    VaultService,
};

/// Kenar çubuğundaki bir satırın açtığı ekran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nav {
    Hosts(HostFilter),
    Keychain,
    Snippets,
    Logs,
}

/// Host ızgarası yerine açık olan yan ekran.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SidePage {
    #[default]
    None,
    Keychain,
    Snippets,
    Logs,
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/home.ui")]
    pub struct HomePage {
        #[template_child]
        pub nav_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub search_holder: TemplateChild<gtk::Box>,
        #[template_child]
        pub topbar: TemplateChild<gtk::Box>,
        #[template_child]
        pub split_view: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub search_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub new_host_button: TemplateChild<gtk::Box>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub back_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub group_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub new_more_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub page_header: TemplateChild<gtk::Box>,
        #[template_child]
        pub crumb_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub side_count_label: TemplateChild<gtk::Label>,
        /// Başlıktaki sayı metni (seçim sayısı eklenmeden).
        pub summary: RefCell<String>,
        #[template_child]
        pub title_swatch: TemplateChild<gtk::Box>,
        #[template_child]
        pub locked_strip: TemplateChild<gtk::Box>,
        /// Başlık karesine eklenen etiket rengi sınıfı.
        pub swatch_class: Cell<&'static str>,
        #[template_child]
        pub grid_view_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub list_view_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub selection_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub grid: TemplateChild<HostGrid>,
        #[template_child]
        pub selection_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub selection_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub bulk_group_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub empty_icon: TemplateChild<gtk::Label>,
        #[template_child]
        pub empty_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub empty_description: TemplateChild<gtk::Label>,
        #[template_child]
        pub empty_connect: TemplateChild<gtk::Button>,
        #[template_child]
        pub empty_address: TemplateChild<gtk::Label>,
        #[template_child]
        pub empty_save: TemplateChild<gtk::Button>,
        #[template_child]
        pub empty_first_actions: TemplateChild<gtk::Box>,
        #[template_child]
        pub empty_group_add: TemplateChild<gtk::Button>,
        #[template_child]
        pub editor_split: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub vault_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub vault_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub vault_subtitle: TemplateChild<gtk::Label>,

        pub hosts: OnceCell<HostsService>,
        pub library: OnceCell<LibraryService>,
        pub vault: OnceCell<VaultService>,
        pub settings: OnceCell<SettingsService>,
        /// Kartlardaki erişilebilirlik noktası (ADR 0014).
        pub reach: OnceCell<crate::model::ReachService>,
        pub keychain: OnceCell<KeychainPage>,
        pub snippets: OnceCell<SnippetsPage>,
        pub logs: OnceCell<LogsPage>,
        /// Anahtarlık ya da parçacık ekranı açık mı?
        pub side_page: Cell<SidePage>,
        /// Tüm hostlar (config + kayıtlı), ada göre sıralı.
        pub items: RefCell<Vec<HostItem>>,
        /// Ekranda görünen hostlar, sırasıyla (hızlı bağlanma için).
        pub visible: RefCell<Vec<HostItem>>,
        /// Kenar çubuğunda seçili görünüm.
        pub filter: RefCell<HostFilter>,
        /// Yenileme sırada mı? Art arda gelen değişiklikler tek yenilemede birleşir.
        pub refresh_pending: Cell<bool>,
        /// Kartların kurulduğu görünüm (ızgara/liste); ayar değişince karşılaştırılır.
        pub shown_view: Cell<HostView>,
        /// Kenar çubuğu satırlarının görünümleri (satır sırasıyla; başlık satırı `None`).
        pub nav_filters: RefCell<Vec<Option<Nav>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HomePage {
        const NAME: &'static str = "SshAlperenHomePage";
        type Type = super::HomePage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            HostGrid::ensure_type();
            klass.bind_template();
            install_actions(klass);
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HomePage {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("session-requested")
                        .param_types([SessionRequest::static_type()])
                        .build(),
                    Signal::builder("toast")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for HomePage {}
    impl BinImpl for HomePage {}
}

glib::wrapper! {
    pub struct HomePage(ObjectSubclass<imp::HomePage>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

// --- Eylemler (adlar: host_card::actions) ---

fn string_param(v: Option<&glib::Variant>) -> Option<String> {
    v?.get::<String>()
}

fn key_param(v: Option<&glib::Variant>) -> Option<HostKey> {
    HostKey::from_token(&string_param(v)?)
}

fn group_param(v: Option<&glib::Variant>) -> Option<GroupName> {
    GroupName::new(&string_param(v)?).ok()
}

fn tag_param(v: Option<&glib::Variant>) -> Option<TagName> {
    TagName::new(&string_param(v)?).ok()
}

fn install_actions(klass: &mut <imp::HomePage as ObjectSubclass>::Class) {
    let s = Some(glib::VariantTy::STRING);
    klass.install_action(actions::CONNECT, s, |page, _, p| {
        if let Some(key) = key_param(p) {
            page.connect_key(&key);
        }
    });
    klass.install_action(actions::CONNECT_SPLIT, s, |page, _, p| {
        if let Some(item) = key_param(p).and_then(|key| page.item(&key)) {
            page.request_split(item.session());
        }
    });
    klass.install_action(actions::EDIT, s, |page, _, p| {
        if let Some(key) = key_param(p) {
            page.edit_host(Some(key));
        }
    });
    klass.install_action(actions::DUPLICATE, s, |page, _, p| {
        if let Some(key) = key_param(p) {
            page.duplicate_host(&key);
        }
    });
    klass.install_action(actions::COPY_CONFIG, s, |page, _, p| {
        let Some(HostKey::Saved(id)) = key_param(p) else {
            return;
        };
        let block = page
            .library()
            .get()
            .saved(id)
            .and_then(domain::library::SavedHost::connection)
            .map(|c| c.config_block());
        if let Some(block) = block {
            page.clipboard().set_text(&block);
            page.toast("Config bloğu kopyalandı; ~/.ssh/config dosyana yapıştırabilirsin");
        }
    });
    klass.install_action(actions::TOGGLE_FAVORITE, s, |page, _, p| {
        if let Some(key) = key_param(p) {
            page.library().update(|lib| {
                let favorite = lib.is_favorite(&key);
                lib.set_favorite(&key, !favorite);
            });
        }
    });
    klass.install_action(
        actions::SET_GROUP,
        Some(glib::VariantTy::new("(ss)").expect("geçerli tip")),
        |page, _, p| {
            let Some((token, group)) = p.and_then(|v| v.get::<(String, String)>()) else {
                return;
            };
            let Some(key) = HostKey::from_token(&token) else {
                return;
            };
            // Boş grup adı: gruptan çıkar.
            let group = GroupName::new(&group).ok();
            page.library().update(|lib| lib.set_group(&key, group));
        },
    );
    klass.install_action(actions::MOVE_TO_NEW_GROUP, s, |page, _, p| {
        if let Some(key) = key_param(p) {
            page.ask_new_group(Some(key));
        }
    });
    klass.install_action(actions::DELETE_HOST, s, |page, _, p| {
        if let Some(key) = key_param(p) {
            page.ask_delete_host(key);
        }
    });
    klass.install_action(actions::NEW_GROUP, None, |page, _, _| {
        page.ask_new_group(None);
    });
    klass.install_action(actions::UNLOCK_VAULT, None, |page, _, _| {
        super::vault_ui::unlock(page, page.vault(), None, None, |_| {});
    });
    klass.install_action(actions::SAVE_ADDRESS, None, |page, _, _| {
        page.save_address();
    });
    klass.install_action(actions::NEW_KEY, None, |page, _, _| {
        page.show_keychain();
        if let Some(keychain) = page.imp().keychain.get() {
            let _ = keychain.activate_action("keychain.generate", None);
        }
    });
    klass.install_action(actions::NEW_SNIPPET, None, |page, _, _| {
        page.show_snippets();
        if let Some(snippets) = page.imp().snippets.get() {
            snippets.edit(0);
        }
    });
    klass.install_action(actions::NEW_HOST_IN_GROUP, s, |page, _, p| {
        if let Some(group) = group_param(p) {
            page.open_editor(EditTarget::New(Some(group)));
        }
    });
    klass.install_action(actions::RENAME_GROUP, s, |page, _, p| {
        if let Some(group) = group_param(p) {
            page.ask_rename_group(group);
        }
    });
    klass.install_action(actions::DELETE_GROUP, s, |page, _, p| {
        if let Some(group) = group_param(p) {
            page.ask_delete_group(group);
        }
    });
    klass.install_action(actions::SELECT_ALL, None, |page, _, _| {
        // Seçim kipinde değilken "tümünü seç" önce kipi açar.
        page.imp().selection_button.set_active(true);
        page.imp().grid.toggle_select_all();
    });
    klass.install_action(actions::ADOPT_KEYS, None, |page, _, _| page.adopt_keys());
    klass.install_action(actions::SELECTION_DONE, None, |page, _, _| {
        page.imp().selection_button.set_active(false);
    });
    klass.install_action(actions::BULK_GROUP, s, |page, _, p| {
        // Boş ad: gruptan çıkar.
        if let Some(name) = string_param(p) {
            page.bulk_set_group(GroupName::new(&name).ok());
        }
    });
    klass.install_action(actions::BULK_NEW_GROUP, None, |page, _, _| {
        page.ask_bulk_new_group();
    });
    klass.install_action(actions::BULK_TAG, None, |page, _, _| page.ask_bulk_tag());
    klass.install_action(actions::BULK_FAVORITE, None, |page, _, _| {
        page.bulk_toggle_favorite();
    });
    klass.install_action(actions::BULK_DELETE, None, |page, _, _| {
        page.ask_bulk_delete();
    });
    klass.install_action(actions::RENAME_TAG, s, |page, _, p| {
        if let Some(tag) = tag_param(p) {
            page.ask_rename_tag(tag);
        }
    });
    klass.install_action(actions::DELETE_TAG, s, |page, _, p| {
        if let Some(tag) = tag_param(p) {
            page.ask_delete_tag(tag);
        }
    });
}

impl HomePage {
    pub fn new(
        hosts: &HostsService,
        library: &LibraryService,
        vault: &VaultService,
        settings: &SettingsService,
        snippets: &SnippetService,
        tools: KeyTools,
    ) -> Self {
        let page: Self = glib::Object::new();
        let imp = page.imp();
        let _ = imp.hosts.set(hosts.clone());
        let _ = imp.library.set(library.clone());
        let _ = imp.vault.set(vault.clone());
        let _ = imp.settings.set(settings.clone());

        // Anahtar panelindeki "Kullanan hostlar" çipleri için host adları.
        let weak = page.downgrade();
        let host_names = HostNames::new(move |key| {
            weak.upgrade()
                .and_then(|page| page.item(key))
                .map(|item| item.label)
        });
        let keychain = KeychainPage::new(vault, tools, host_names);
        keychain.connect_toast(glib::clone!(
            #[weak]
            page,
            move |_, msg| page.toast(msg)
        ));
        imp.content_stack.add_named(&keychain, Some("keychain"));
        let _ = imp.keychain.set(keychain);
        let snippets_page = SnippetsPage::new(snippets);
        imp.content_stack
            .add_named(&snippets_page, Some("snippets"));
        let _ = imp.snippets.set(snippets_page);
        let logs_page = LogsPage::new(settings);
        logs_page.connect_toast(glib::clone!(
            #[weak]
            page,
            move |_, msg| page.toast(msg)
        ));
        logs_page.reload();
        imp.content_stack.add_named(&logs_page, Some("logs"));
        let _ = imp.logs.set(logs_page);
        snippets.connect_changed(glib::clone!(
            #[weak]
            page,
            move |_| page.rebuild_nav()
        ));
        vault.connect_changed(glib::clone!(
            #[weak]
            page,
            move |vault| {
                // Kartlardaki "kasada kimlik var" bilgisi kasayla tutarlı kalsın.
                if let Some(data) = vault.data() {
                    page.library().update(|lib| {
                        lib.sync_vault_flags(|key| data.credential(key).is_some());
                    });
                }
                page.rebuild_nav();
                page.update_disk_keys_hint();
            }
        ));

        hosts.model().connect_items_changed(glib::clone!(
            #[weak]
            page,
            move |_, _, _, _| page.refresh()
        ));
        library.connect_changed(glib::clone!(
            #[weak]
            page,
            move |_| page.refresh()
        ));
        imp.nav_list.connect_row_activated(glib::clone!(
            #[weak]
            page,
            move |_, row| page.on_nav_activated(row)
        ));
        imp.back_button.connect_clicked(glib::clone!(
            #[weak]
            page,
            move |_| page.show(HostFilter::All)
        ));
        // Geri düğmesine bırakılan host gruptan çıkar.
        page.accept_host_drops(&*imp.back_button, |lib, key| lib.set_group(key, None));
        page.setup_search();
        page.setup_view_toggle();
        page.setup_grid();
        page.setup_selection();
        // İlk kurulum da birleştirilen yenilemeyle: pencere hemen ardından
        // `~/.ssh/config`i okur; ekran iki kez (önce yalnız kayıtlı hostlarla)
        // kurulmasın.
        page.refresh();
        page
    }

    /// Erişilebilirlik sonuçlarını kartlarda gösterir; ekrandaki hostlar
    /// servise bildirilir (her yenilemede).
    pub fn follow_reach(&self, reach: &crate::model::ReachService) {
        let _ = self.imp().reach.set(reach.clone());
        let source = reach.clone();
        self.imp()
            .grid
            .set_reach_source(move |key| source.state(key));
        reach.connect_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.imp().grid.refresh_cards()
        ));
    }

    /// Izgara/liste düğmeleri ayarı değiştirir; ayar değişince (bu pencereden
    /// ya da başka yerden) içerik yeniden kurulur.
    fn setup_view_toggle(&self) {
        let imp = self.imp();
        let settings = self.settings();
        self.sync_view_toggle();
        imp.list_view_button.connect_toggled(glib::clone!(
            #[weak]
            settings,
            move |button| {
                let view = if button.is_active() {
                    HostView::List
                } else {
                    HostView::Grid
                };
                if settings.get().appearance.host_view != view {
                    settings.update(|s| s.appearance.host_view = view);
                }
            }
        ));
        settings.connect_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                // Ayarların çoğu (yazı tipi, tema…) bu ekranı ilgilendirmez.
                page.sync_view_toggle();
                if page.host_view() != page.imp().shown_view.get() {
                    page.rebuild_content();
                }
            }
        ));
    }

    fn sync_view_toggle(&self) {
        let list = self.host_view() == HostView::List;
        let imp = self.imp();
        if imp.list_view_button.is_active() != list {
            imp.list_view_button.set_active(list);
            imp.grid_view_button.set_active(!list);
        }
    }

    fn host_view(&self) -> HostView {
        self.settings().get().appearance.host_view
    }

    pub fn focus_search(&self) {
        self.imp().search_entry.grab_focus();
    }

    /// `split`: son oturum sekmesinde yan bölmede açılsın.
    pub fn connect_session_requested<F: Fn(&Self, SessionSpec, bool) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "session-requested",
            false,
            glib::closure_local!(move |page: &Self, req: SessionRequest| f(
                page, req.spec, req.split
            )),
        )
    }

    pub fn connect_toast<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "toast",
            false,
            glib::closure_local!(move |page: &Self, msg: String| f(page, &msg)),
        )
    }

    fn hosts(&self) -> &HostsService {
        self.imp().hosts.get().expect("new() servisi ayarlar")
    }

    fn library(&self) -> &LibraryService {
        self.imp().library.get().expect("new() servisi ayarlar")
    }

    fn vault(&self) -> &VaultService {
        self.imp().vault.get().expect("new() servisi ayarlar")
    }

    fn settings(&self) -> &SettingsService {
        self.imp().settings.get().expect("new() servisi ayarlar")
    }

    fn request(&self, spec: SessionSpec) {
        self.emit_by_name::<()>(
            "session-requested",
            &[&SessionRequest { spec, split: false }],
        );
    }

    fn request_split(&self, spec: SessionSpec) {
        self.emit_by_name::<()>(
            "session-requested",
            &[&SessionRequest { spec, split: true }],
        );
    }

    fn toast(&self, msg: &str) {
        self.emit_by_name::<()>("toast", &[&msg.to_string()]);
    }

    /// "Diskteki anahtarları kasaya al" (ADR 0026).
    pub(crate) fn adopt_keys(&self) {
        let Some(keychain) = self.imp().keychain.get() else {
            return;
        };
        let page = self.downgrade();
        super::key_adoption::start(
            self.upcast_ref(),
            self.library(),
            self.vault(),
            keychain.tools(),
            self.config_entries(),
            move |msg| {
                if let Some(page) = page.upgrade() {
                    page.toast(msg);
                }
            },
        );
    }

    /// Anahtarlık'taki "diskteki anahtarlar" şeridi: kasa açıkken, yolu
    /// olan ve kasadan anahtar seçilmemiş hostlar.
    fn update_disk_keys_hint(&self) {
        let Some(keychain) = self.imp().keychain.get() else {
            return;
        };
        let (hosts, files) = match self.vault().data() {
            Some(data) => {
                // Yalnızca bu bilgisayarda var olan dosyalar: olmayanı kasaya
                // almak mümkün değil, şerit boşuna görünmesin.
                let uses: Vec<_> = domain::key_adoption::disk_key_uses(
                    &self.library().get(),
                    &self.config_entries(),
                    &data,
                )
                .into_iter()
                .filter(|u| {
                    std::path::Path::new(&super::key_adoption::expand_home(&u.path)).is_file()
                })
                .collect();
                (uses.iter().map(|u| u.hosts.len()).sum(), uses.len())
            }
            None => (0, 0),
        };
        keychain.set_disk_keys(hosts, files);
    }

    fn config_entries(&self) -> Vec<HostEntry> {
        let model = self.hosts().model();
        (0..model.n_items())
            .filter_map(|i| model.item(i).and_downcast::<HostObject>())
            .map(|h| h.entry().clone())
            .collect()
    }

    /// Bir hostun oturumu (oturum geri açma; host silindiyse `None`).
    pub(crate) fn session_for(&self, key: &HostKey) -> Option<SessionSpec> {
        self.item(key).map(|i| i.session())
    }

    fn item(&self, key: &HostKey) -> Option<HostItem> {
        self.imp()
            .items
            .borrow()
            .iter()
            .find(|i| i.key == *key)
            .cloned()
    }

    /// Veriler değişti: yenilemeyi sıraya koyar. Kütüphane, kasa ve host
    /// listesi çoğu zaman art arda değişir (ör. kasa açılınca işaretler
    /// eşitlenir); hepsi ana döngünün bir sonraki boş anında tek yenilemede
    /// birleşir. Öncelik çizimden yüksek: yenileme bir sonraki kareye yetişir,
    /// eski içerik bir kare bile görünmez.
    fn refresh(&self) {
        if self.imp().refresh_pending.replace(true) {
            return;
        }
        let page = self.downgrade();
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if let Some(page) = page.upgrade() {
                page.imp().refresh_pending.set(false);
                page.refresh_now();
            }
            glib::ControlFlow::Break
        });
    }

    /// Listeyi, kenar çubuğunu ve ızgarayı hemen yeniden kurar.
    fn refresh_now(&self) {
        let items = self.library().get().items(&self.config_entries());
        if let Some(reach) = self.imp().reach.get() {
            reach.set_targets(
                items
                    .iter()
                    .filter_map(|i| i.probe.clone().map(|t| (i.key.clone(), t))),
            );
        }
        self.imp().items.replace(items);
        self.rebuild_nav();
        self.rebuild_content();
        self.update_disk_keys_hint();
    }

    // --- Kenar çubuğu ---

    /// Kenar çubuğunun altındaki kasa kartı: kasa yok / kilitli / açık.
    fn update_vault_card(&self) {
        let imp = self.imp();
        let vault = self.vault();
        let (icon, title, subtitle, state) = if !vault.is_available() {
            (
                "sshalperen-lock-symbolic",
                "Kasa yok",
                "Kullanılamıyor",
                "locked",
            )
        } else if !vault.exists() {
            (
                "sshalperen-lock-symbolic",
                "Kasa yok",
                "Oluşturmak için tıkla",
                "locked",
            )
        } else if vault.is_unlocked() {
            let subtitle = if vault.is_remembered() {
                "GNOME Anahtarlığı ile"
            } else {
                "Parolayla açıldı"
            };
            ("sshalperen-unlock-symbolic", "Kasa açık", subtitle, "open")
        } else {
            (
                "sshalperen-lock-symbolic",
                "Kasa kilitli",
                "Açmak için tıkla",
                "locked",
            )
        };
        imp.vault_icon.set_icon_name(Some(icon));
        imp.vault_title.set_label(title);
        imp.vault_subtitle.set_label(subtitle);
        for class in ["open", "locked"] {
            imp.vault_icon.remove_css_class(class);
        }
        imp.vault_icon.add_css_class(state);
    }

    /// Kasa kilitliyken ve ekrandaki hostlardan biri kasadaki parolayı ya da
    /// anahtarı kullanıyorsa içeriğin altında uyarı şeridi.
    fn update_locked_strip(&self) {
        let imp = self.imp();
        let vault = self.vault();
        let needed = vault.exists()
            && !vault.is_unlocked()
            && imp.visible.borrow().iter().any(|h| h.meta.vault);
        imp.locked_strip.set_visible(needed);
    }

    /// Kenar çubuğu: tüm hostlar, favoriler, etiketler. Gruplar burada değil,
    /// "Tüm hostlar" ekranında kutucuk olarak durur (Termius gibi).
    fn rebuild_nav(&self) {
        let imp = self.imp();
        let library = self.library().get();
        let items = imp.items.borrow();
        let mut rows: Vec<(gtk::ListBoxRow, Option<Nav>)> = Vec::new();
        let count = |f: &HostFilter| Some(f.count(&items));

        for (icon, filter) in [
            ("sshalperen-all-hosts-symbolic", HostFilter::All),
            ("sshalperen-favorites-symbolic", HostFilter::Favorites),
            ("sshalperen-recent-symbolic", HostFilter::Recent),
        ] {
            let row = nav_row(Icon::Name(icon), &filter.title(), count(&filter), None);
            rows.push((row, Some(Nav::Hosts(filter))));
        }
        // Kilitliyken anahtar sayısı bilinmez; sayı yerine boş bırakılır.
        let keys = self.vault().data().map(|d| d.keys().len());
        self.update_vault_card();
        self.update_locked_strip();
        let row = nav_row(
            Icon::Name("sshalperen-keychain-symbolic"),
            "Anahtarlık",
            keys,
            None,
        );
        rows.push((row, Some(Nav::Keychain)));
        let snippet_count = imp.snippets.get().map(SnippetsPage::count);
        let row = nav_row(
            Icon::Name("sshalperen-code-symbolic"),
            "Parçacıklar",
            snippet_count,
            None,
        );
        rows.push((row, Some(Nav::Snippets)));
        let log_count = imp.logs.get().and_then(LogsPage::count);
        let row = nav_row(
            Icon::Name("sshalperen-logs-symbolic"),
            "Oturum kayıtları",
            log_count,
            None,
        );
        rows.push((row, Some(Nav::Logs)));

        let tags = library.tags();
        if !tags.is_empty() {
            rows.push((nav_heading("ETİKETLER"), None));
        }
        for tag in tags {
            let target = tag.as_str().to_variant();
            let menu = gtk::gio::Menu::new();
            menu.append_item(&action_item(
                &super::menus::label("✎", "Yeniden adlandır…"),
                actions::RENAME_TAG,
                &target,
            ));
            menu.append_item(&action_item(
                &super::menus::label("✕", "Hostlardan kaldır…"),
                actions::DELETE_TAG,
                &target,
            ));
            super::menus::tag(&menu, &[super::menus::DANGER_LAST]);
            let filter = HostFilter::Tag(tag.clone());
            let color = tag_color_class(tag.as_str());
            let row = nav_row(Icon::Tag(color), tag.as_str(), count(&filter), Some(menu));
            rows.push((row, Some(Nav::Hosts(filter))));
        }
        drop(items);

        // Seçili görünüm artık yoksa (grup ya da etiket silindi) tüm hostlara dön.
        let current = imp.filter.borrow().clone();
        let exists = match &current {
            HostFilter::Group(g) => library.groups().iter().any(|x| x.same_as(g)),
            other => rows
                .iter()
                .any(|(_, f)| f.as_ref() == Some(&Nav::Hosts(other.clone()))),
        };
        if !exists {
            imp.filter.replace(HostFilter::All);
        }
        // Grubun içindeyken kenar çubuğunda "Tüm hostlar" seçili görünür.
        let shown = match &*imp.filter.borrow() {
            _ if imp.side_page.get() == SidePage::Keychain => Nav::Keychain,
            _ if imp.side_page.get() == SidePage::Snippets => Nav::Snippets,
            _ if imp.side_page.get() == SidePage::Logs => Nav::Logs,
            HostFilter::Group(_) => Nav::Hosts(HostFilter::All),
            other => Nav::Hosts(other.clone()),
        };
        let selected = rows
            .iter()
            .position(|(_, f)| f.as_ref() == Some(&shown))
            .unwrap_or(0);

        imp.nav_list.remove_all();
        let mut filters = Vec::with_capacity(rows.len());
        for (i, (row, filter)) in rows.into_iter().enumerate() {
            imp.nav_list.append(&row);
            if i == selected {
                imp.nav_list.select_row(Some(&row));
            }
            filters.push(filter);
        }
        // Kenar çubuğuna bırakılan host: Tüm hostlar → gruptan çıkar,
        // Favoriler → favori yap, etiket → etiketi ekle.
        for (i, filter) in filters.iter().enumerate() {
            let Some(row) = i32::try_from(i)
                .ok()
                .and_then(|i| imp.nav_list.row_at_index(i))
            else {
                continue;
            };
            match filter.clone() {
                Some(Nav::Hosts(HostFilter::All)) => self.accept_host_drops(&row, |lib, key| {
                    lib.set_group(key, None);
                }),
                Some(Nav::Hosts(HostFilter::Favorites)) => {
                    self.accept_host_drops(&row, |lib, key| {
                        lib.set_favorite(key, true);
                    });
                }
                Some(Nav::Hosts(HostFilter::Tag(tag))) => {
                    self.accept_host_drops(&row, move |lib, key| {
                        let mut tags = lib.meta(key).tags();
                        tags.push(tag.clone());
                        lib.set_tags(key, tags);
                    });
                }
                Some(
                    Nav::Hosts(HostFilter::Group(_) | HostFilter::Recent)
                    | Nav::Keychain
                    | Nav::Snippets
                    | Nav::Logs,
                )
                | None => {}
            }
        }
        imp.nav_filters.replace(filters);
    }

    /// `widget` üzerine host kartı bırakılınca `apply` kütüphaneye uygulanır.
    /// Bırakılan değer dışarıdan da gelebilir; yalnızca geçerli bir host
    /// kimliğiyse ve o host varsa kabul edilir.
    fn accept_host_drops(
        &self,
        widget: &impl IsA<gtk::Widget>,
        apply: impl Fn(&mut HostLibrary, &HostKey) + 'static,
    ) {
        let target = gtk::DropTarget::new(String::static_type(), gtk::gdk::DragAction::MOVE);
        target.connect_drop(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                let key = value
                    .get::<String>()
                    .ok()
                    .and_then(|t| HostKey::from_token(&t))
                    .filter(|k| page.item(k).is_some());
                match key {
                    Some(key) => {
                        page.library().update(|lib| apply(lib, &key));
                        true
                    }
                    None => false,
                }
            }
        ));
        widget.add_controller(target);
    }

    fn on_nav_activated(&self, row: &gtk::ListBoxRow) {
        let imp = self.imp();
        let nav = usize::try_from(row.index())
            .ok()
            .and_then(|i| imp.nav_filters.borrow().get(i).cloned().flatten());
        match nav {
            Some(Nav::Hosts(filter)) => self.show(filter),
            Some(Nav::Keychain) => self.show_keychain(),
            Some(Nav::Snippets) => self.show_snippets(),
            Some(Nav::Logs) => self.show_logs(),
            None => {}
        }
    }

    /// Bir görünüme geçer (kenar çubuğu, grup kutucuğu, geri düğmesi).
    fn show(&self, filter: HostFilter) {
        self.imp().side_page.set(SidePage::None);
        self.imp().filter.replace(filter);
        self.rebuild_nav();
        self.rebuild_content();
        self.imp().grid.scroll_to_top();
    }

    /// Anahtarlık ekranı: arama ve "Yeni host" gizlenir.
    pub fn show_keychain(&self) {
        self.show_side(SidePage::Keychain);
    }

    /// Ekran görüntüsü için anahtar paneli (`devtools`, `key-editor=`).
    pub fn show_sample_key_editor(&self, kind: &str) {
        self.show_keychain();
        if let Some(keychain) = self.imp().keychain.get() {
            keychain.show_sample_editor(kind);
        }
    }

    /// Ekran görüntüsü için anahtarlıkta arama (`devtools`, `keychain-search=`).
    pub fn show_sample_key_search(&self, text: &str) {
        self.show_keychain();
        if let Some(keychain) = self.imp().keychain.get() {
            keychain.set_search_text(text);
        }
    }

    /// Komut parçacıkları ekranı: arama ve "Yeni host" gizlenir.
    pub fn show_snippets(&self) {
        self.show_side(SidePage::Snippets);
    }

    /// Yeni bir oturum kaydı başladı: liste ve kenar çubuğundaki sayı.
    pub fn logs_changed(&self) {
        if let Some(logs) = self.imp().logs.get() {
            logs.refresh_list();
        }
        self.rebuild_nav();
    }

    /// Oturum kayıtları ekranı; her açılışta dizin yeniden okunur.
    pub fn show_logs(&self) {
        if let Some(logs) = self.imp().logs.get() {
            logs.reload();
        }
        self.show_side(SidePage::Logs);
    }

    fn show_side(&self, side: SidePage) {
        self.imp().side_page.set(side);
        self.rebuild_nav();
        self.rebuild_content();
    }

    // --- İçerik: gruplar ve hostlar ---

    fn rebuild_content(&self) {
        let started = std::time::Instant::now();
        self.build_content();
        tracing::debug!(ms = started.elapsed().as_millis(), "host ekranı kuruldu");
    }

    fn build_content(&self) {
        let imp = self.imp();
        let side = imp.side_page.get();
        imp.search_holder.set_visible(side == SidePage::None);
        imp.new_host_button.set_visible(side == SidePage::None);
        self.sync_topbar();
        match side {
            SidePage::Keychain => {
                imp.content_stack.set_visible_child_name("keychain");
                return;
            }
            SidePage::Snippets => {
                imp.content_stack.set_visible_child_name("snippets");
                return;
            }
            SidePage::Logs => {
                imp.content_stack.set_visible_child_name("logs");
                return;
            }
            SidePage::None => {}
        }
        let filter = imp.filter.borrow().clone();
        let query = imp.search_entry.text();
        let groups = self.library().get().groups();
        let items = imp.items.borrow();
        let listing = arrange(&items, &groups, &filter, &query);

        // Başlık: grubun içindeyken geri düğmesi ve grup menüsü.
        let in_group = match &filter {
            HostFilter::Group(g) => Some(g.clone()),
            _ => None,
        };
        imp.back_button.set_visible(in_group.is_some());
        imp.crumb_label.set_visible(in_group.is_some());
        imp.group_menu_button.set_visible(in_group.is_some());
        imp.count_label.set_visible(in_group.is_none());
        imp.side_count_label.set_visible(in_group.is_some());
        imp.search_entry
            .set_placeholder_text(Some(&match &in_group {
                Some(g) => format!("{g} içinde ara"),
                None => "Host ara ya da user@host yaz".to_string(),
            }));
        if let Some(g) = &in_group {
            imp.group_menu_button
                .set_menu_model(Some(&group_menu(g.as_str())));
            super::menus::style_button(&imp.group_menu_button);
        }
        imp.title_label.set_label(&filter.title());
        let swatch = match &filter {
            HostFilter::Tag(tag) => tag_color_class(tag.as_str()),
            _ => "",
        };
        let old = imp.swatch_class.replace(swatch);
        if !old.is_empty() {
            imp.title_swatch.remove_css_class(old);
        }
        if !swatch.is_empty() {
            imp.title_swatch.add_css_class(swatch);
        }
        imp.title_swatch.set_visible(!swatch.is_empty());
        let mut summary = format!("{} host", filter.count(&items));
        if matches!(filter, HostFilter::Tag(_)) {
            summary.push_str(" etiketli");
        }
        if filter == HostFilter::All {
            summary.push_str(&format!(
                " · {} grup · {} favori",
                groups.len(),
                HostFilter::Favorites.count(&items)
            ));
        }
        imp.summary.replace(summary);
        let no_items = items.is_empty();
        drop(items);
        self.update_count();

        let view = self.host_view();
        imp.shown_view.set(view);
        imp.grid.set_view(view);
        let listing_empty = listing.is_empty();
        // Bölüm başlığı (GRUPLAR/HOSTLAR) yoksa kartlar başlıktan biraz uzak.
        if listing.groups.is_empty() {
            imp.page_header.add_css_class("no-shelves");
        } else {
            imp.page_header.remove_css_class("no-shelves");
        }
        imp.visible.replace(listing.hosts.clone());
        imp.grid.set_content(GridContent {
            groups: listing.groups,
            hosts: listing.hosts,
            all_groups: groups.clone(),
        });
        imp.grid.prune_selection();
        self.update_locked_strip();

        imp.search_box.remove_css_class("address");
        if !listing_empty {
            imp.content_stack.set_visible_child_name("hosts");
            return;
        }
        // Etiketler düz metin gösterir: kullanıcının yazdığı yorumlanmaz.
        let query = query.trim();
        let address = (!query.is_empty())
            .then(|| Destination::parse_address(query).ok())
            .flatten();
        let first_run = query.is_empty() && no_items && groups.is_empty();
        let (icon, tone, title, description) = if !query.is_empty() {
            (
                "⌕",
                "",
                "Eşleşen host yok",
                if address.is_some() {
                    "Kayıtlı bir host değil, ama geçerli bir adres."
                } else {
                    "Başka bir ad, adres ya da etiket dene."
                },
            )
        } else if first_run {
            (
                "▤",
                "green",
                "Henüz host yok",
                "Yeni host ekle. ~/.ssh/config dosyandaki hostlar buraya kendiliğinden gelir; \
                 dosya değişince liste yenilenir.",
            )
        } else if in_group.is_some() {
            (
                "▭",
                "",
                "Bu grup boş",
                "Yeni host eklerken bu grubu seç ya da bir hostu buraya sürükle.",
            )
        } else if filter == HostFilter::Favorites {
            (
                "☆",
                "star",
                "Favori yok",
                "Kartlardaki yıldıza bas ya da hostu kenar çubuğundaki Favoriler'e sürükle.",
            )
        } else if filter == HostFilter::Recent {
            (
                "◷",
                "",
                "Henüz bağlantı yok",
                "En son bağlandığın 10 host burada görünür.",
            )
        } else {
            (
                "▤",
                "",
                "Burada host yok",
                "Hostun menüsündeki “Düzenle…” ile buraya ekleyebilirsin.",
            )
        };
        // Adres yazıldıysa arama kutusu adres yazısıyla (tuvaldeki gibi).
        if address.is_some() {
            imp.search_box.add_css_class("address");
        }
        imp.empty_icon.set_label(icon);
        for class in ["green", "star"] {
            imp.empty_icon.remove_css_class(class);
        }
        if !tone.is_empty() {
            imp.empty_icon.add_css_class(tone);
        }
        imp.empty_title.set_label(title);
        imp.empty_description.set_label(description);
        imp.empty_connect.set_visible(address.is_some());
        imp.empty_save.set_visible(address.is_some());
        if let Some(dest) = &address {
            imp.empty_address.set_label(&dest.display_name());
        }
        imp.empty_first_actions.set_visible(first_run);
        imp.empty_group_add
            .set_visible(in_group.is_some() && query.is_empty());
        imp.content_stack.set_visible_child_name("empty");
    }

    // --- Performans testi kancaları (perf.rs) ---

    pub(crate) fn perf_search(&self, text: &str) {
        self.imp().search_entry.set_text(text);
    }

    pub(crate) fn perf_show(&self, filter: HostFilter) {
        self.show(filter);
    }

    pub(crate) fn perf_grid(&self) -> HostGrid {
        self.imp().grid.clone()
    }

    /// Ekran görüntüsü için: sürüklenen seçim çerçevesi (ızgara koordinatı).
    pub(crate) fn show_sample_band(&self, from: (f64, f64), to: (f64, f64)) {
        self.imp().grid.show_sample_band(from, to);
    }

    pub(crate) fn perf_set_selection(&self, on: bool) {
        self.imp().selection_button.set_active(on);
    }

    pub(crate) fn perf_bulk_favorite(&self) {
        self.bulk_toggle_favorite();
    }

    // --- Izgara ve seçim ---

    fn setup_grid(&self) {
        let grid = &self.imp().grid;
        grid.connect_host_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, token| {
                if let Some(key) = HostKey::from_token(token) {
                    page.connect_key(&key);
                }
            }
        ));
        grid.connect_group_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, name| {
                if let Ok(group) = GroupName::new(name) {
                    page.show(HostFilter::Group(group));
                }
            }
        ));
        // Grup kartına bırakılan host o gruba taşınır. Değer dışarıdan da
        // gelebilir: yalnızca geçerli ve var olan bir hostsa kabul edilir.
        grid.connect_host_dropped(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, token, group| {
                let key = HostKey::from_token(token).filter(|k| page.item(k).is_some());
                if let (Some(key), Ok(group)) = (key, GroupName::new(group)) {
                    page.library()
                        .update(|lib| lib.set_group(&key, Some(group)));
                }
            }
        ));
        grid.connect_selection_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.sync_selection_bar()
        ));
        // Boş alandan sürükleyerek seçime başlandı.
        grid.connect_selection_requested(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.imp().selection_button.set_active(true)
        ));
    }

    /// Anahtarlık ve parçacıklarda üst çubuk yok (tuvaldeki gibi); kenar
    /// çubuğu gizliyse yine görünür ki geri açılabilsin.
    fn sync_topbar(&self) {
        let imp = self.imp();
        imp.topbar
            .set_visible(imp.side_page.get() == SidePage::None || !imp.split_view.shows_sidebar());
    }

    fn setup_selection(&self) {
        self.imp()
            .split_view
            .connect_show_sidebar_notify(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_| page.sync_topbar()
            ));
        super::menus::style_button(&self.imp().new_more_button);
        let imp = self.imp();
        imp.selection_button.connect_toggled(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |button| {
                let on = button.is_active();
                page.imp().grid.set_selection_mode(on);
                page.imp().selection_revealer.set_reveal_child(on);
                page.sync_selection_bar();
            }
        ));
        imp.bulk_group_button.set_create_popup_func(|button| {
            let page = button
                .ancestor(HomePage::static_type())
                .and_downcast::<HomePage>();
            if let Some(page) = page {
                button.set_menu_model(Some(&page.bulk_group_menu()));
                super::menus::style_button(button);
            }
        });
        self.sync_selection_bar();
    }

    /// Başlıktaki sayı; seçim kipinde seçili host sayısı da eklenir.
    fn update_count(&self) {
        let imp = self.imp();
        let mut text = imp.summary.borrow().clone();
        let n = imp.grid.selected().len() + imp.grid.selected_groups().len();
        if imp.selection_button.is_active() && n > 0 {
            text.push_str(&format!(" · {n} seçili"));
        }
        imp.count_label.set_label(&text);
        imp.side_count_label.set_label(&text);
    }

    /// Seçim çubuğundaki sayı ve düğmelerin etkinliği.
    fn sync_selection_bar(&self) {
        self.update_count();
        let selected = self.imp().grid.selected();
        let groups = self.imp().grid.selected_groups().len();
        let n = selected.len();
        self.imp().selection_label.set_label(&match (n, groups) {
            (0, 0) => "Host seçilmedi".to_string(),
            (n, 0) => format!("{n} host seçili"),
            (0, g) => format!("{g} grup seçili"),
            (n, g) => format!("{n} host, {g} grup seçili"),
        });
        for action in [
            actions::BULK_GROUP,
            actions::BULK_NEW_GROUP,
            actions::BULK_TAG,
            actions::BULK_FAVORITE,
        ] {
            self.action_set_enabled(action, n > 0);
        }
        self.imp().bulk_group_button.set_sensitive(n > 0);
        let deletable = groups > 0 || selected.iter().any(|i| matches!(i.key, HostKey::Saved(_)));
        self.action_set_enabled(actions::BULK_DELETE, deletable);
    }

    /// "Gruba taşı" menüsü: mevcut gruplar, yeni grup, gruptan çıkar.
    fn bulk_group_menu(&self) -> gtk::gio::Menu {
        let menu = gtk::gio::Menu::new();
        let existing = gtk::gio::Menu::new();
        // Grubun içindeyken o grup listelenmez (zaten orada).
        let current = match &*self.imp().filter.borrow() {
            HostFilter::Group(g) => Some(g.clone()),
            _ => None,
        };
        for group in self
            .library()
            .get()
            .groups()
            .into_iter()
            .filter(|g| Some(g) != current.as_ref())
        {
            existing.append_item(&action_item(
                &super::menus::label("▭", &escape_mnemonic(group.as_str())),
                actions::BULK_GROUP,
                &group.as_str().to_variant(),
            ));
        }
        menu.append_section(Some("TAŞI"), &existing);
        let manage = gtk::gio::Menu::new();
        manage.append(
            Some(&super::menus::label("+", "Yeni grup…")),
            Some(actions::BULK_NEW_GROUP),
        );
        manage.append_item(&action_item(
            &super::menus::label("↩", "Gruptan çıkar"),
            actions::BULK_GROUP,
            &"".to_variant(),
        ));
        menu.append_section(None, &manage);
        menu
    }

    fn selected_keys(&self) -> Vec<HostKey> {
        self.imp()
            .grid
            .selected()
            .into_iter()
            .map(|i| i.key)
            .collect()
    }

    fn bulk_set_group(&self, group: Option<GroupName>) {
        let keys = self.selected_keys();
        self.library()
            .update(|lib| lib.set_group_many(&keys, group));
    }

    fn ask_bulk_new_group(&self) {
        let n = self.selected_keys().len();
        let page = self.downgrade();
        dialogs::ask_name(
            self,
            "Yeni grup",
            &format!("Seçili {n} host bu gruba taşınacak."),
            "Oluştur",
            "",
            |s| GroupName::new(s).is_ok(),
            move |name| {
                if let (Some(page), Ok(group)) = (page.upgrade(), GroupName::new(&name)) {
                    page.bulk_set_group(Some(group));
                }
            },
        );
    }

    fn ask_bulk_tag(&self) {
        let n = self.selected_keys().len();
        let page = self.downgrade();
        dialogs::ask_name(
            self,
            "Etiket ekle",
            &format!("Etiket seçili {n} hosta eklenecek; mevcut etiketler kalır."),
            "Ekle",
            "",
            |s| TagName::new(s).is_ok(),
            move |name| {
                let (Some(page), Ok(tag)) = (page.upgrade(), TagName::new(&name)) else {
                    return;
                };
                let keys = page.selected_keys();
                page.library().update(|lib| lib.add_tag_many(&keys, &tag));
            },
        );
    }

    /// Seçilileri favori yapar; hepsi zaten favoriyse favorilerden çıkarır.
    fn bulk_toggle_favorite(&self) {
        let selected = self.imp().grid.selected();
        let favorite = !selected.iter().all(|i| i.meta.favorite);
        let keys: Vec<HostKey> = selected.into_iter().map(|i| i.key).collect();
        self.library()
            .update(|lib| lib.set_favorite_many(&keys, favorite));
    }

    /// Yalnızca uygulamada kayıtlı hostlar silinebilir; config hostlarına
    /// dokunulmaz (ADR 0004). Seçili gruplar silinir, içindeki hostlar
    /// grupsuz kalır (tek grup silmedeki gibi).
    fn ask_bulk_delete(&self) {
        let selected = self.imp().grid.selected();
        let groups = self.imp().grid.selected_groups();
        let ids: Vec<u64> = selected
            .iter()
            .filter_map(|i| match i.key {
                HostKey::Saved(id) => Some(id),
                HostKey::Config(_) => None,
            })
            .collect();
        if ids.is_empty() && groups.is_empty() {
            return;
        }
        let skipped = selected.len() - ids.len();
        let mut parts = Vec::new();
        if !ids.is_empty() {
            parts.push(format!("Uygulamada kayıtlı {} host silinecek.", ids.len()));
        }
        if !groups.is_empty() {
            parts.push(format!(
                "{} grup silinecek; içlerindeki hostlar grupsuz kalır, silinmez.",
                groups.len()
            ));
        }
        if skipped > 0 {
            parts.push(format!(
                "Seçimdeki {skipped} host ~/.ssh/config dosyasından geliyor; onlar silinmez."
            ));
        }
        let body = parts.join(" ");
        let title = if ids.is_empty() {
            "Gruplar silinsin mi?"
        } else {
            "Hostlar silinsin mi?"
        };
        let library = self.library().clone();
        dialogs::confirm(
            self,
            title,
            &body,
            "Sil",
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || {
                    library.update(|lib| {
                        for id in &ids {
                            lib.remove_saved(*id);
                        }
                        for group in &groups {
                            lib.delete_group(group);
                        }
                    });
                    // Tek silmedeki gibi: kasa açıksa kimlik bilgileri de gider.
                    if page.vault().is_unlocked() {
                        let _ = page.vault().update(|v| {
                            for id in &ids {
                                v.remove_credential(&HostKey::Saved(*id));
                            }
                        });
                    }
                }
            ),
        );
    }

    // --- Arama ve bağlanma ---

    fn setup_search(&self) {
        let imp = self.imp();
        imp.search_holder
            .set_layout_manager(Some(super::search_layout::SearchLayout::default()));
        // Kutunun boş yerine (simge, kısayol rozeti) tıklamak da yazmaya başlatır.
        let click = gtk::GestureClick::new();
        click.connect_released(glib::clone!(
            #[weak(rename_to = entry)]
            imp.search_entry,
            move |_, _, _, _| {
                entry.grab_focus();
            }
        ));
        imp.search_box.add_controller(click);
        imp.empty_connect.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.quick_connect()
        ));
        let imp = self.imp();
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                page.rebuild_content();
                page.imp().grid.scroll_to_top();
            }
        ));
        imp.search_entry.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.quick_connect()
        ));
    }

    fn connect_key(&self, key: &HostKey) {
        if let Some(item) = self.item(key) {
            self.request(item.session());
        }
    }

    /// Aramaya yazılan adresi yeni host formuna doldurur.
    fn save_address(&self) {
        let query = self.imp().search_entry.text().trim().to_string();
        let Ok(dest) = Destination::parse_address(&query) else {
            return;
        };
        let group = match &*self.imp().filter.borrow() {
            HostFilter::Group(g) => Some(g.clone()),
            _ => None,
        };
        let editor = self.open_editor(EditTarget::New(group));
        editor.prefill(&dest);
    }

    /// Arama kutusunda Enter: ilk görünen hosta, yoksa yazılan adrese bağlan.
    fn quick_connect(&self) {
        let entry = &self.imp().search_entry;
        let query = entry.text().trim().to_string();
        if query.is_empty() {
            return;
        }
        let first = self.imp().visible.borrow().first().cloned();
        let spec = match first {
            Some(item) => item.session(),
            None => match Destination::parse_address(&query) {
                Ok(dest) => SessionSpec::ssh(dest),
                Err(e) => {
                    entry.error_bell();
                    self.toast(&format!("Geçersiz adres: {e}"));
                    return;
                }
            },
        };
        entry.set_text("");
        self.request(spec);
    }

    // --- Host düzenleme ---

    /// Düzenleme penceresini açar; `None`: yeni host.
    pub fn edit_host(&self, key: Option<HostKey>) {
        let target = match key {
            None => EditTarget::New(match &*self.imp().filter.borrow() {
                HostFilter::Group(g) => Some(g.clone()),
                _ => None,
            }),
            Some(HostKey::Saved(id)) if self.library().get().saved(id).is_some() => {
                EditTarget::Saved(id)
            }
            Some(HostKey::Config(alias)) => {
                match self.config_entries().into_iter().find(|e| e.alias == alias) {
                    Some(entry) => EditTarget::Config(entry),
                    None => return self.toast(&format!("Host bulunamadı: {alias}")),
                }
            }
            Some(HostKey::Saved(_)) => return self.toast("Host bulunamadı"),
        };
        self.open_editor(target);
    }

    /// "Kopyasını oluştur…": hostun bilgileriyle dolu yeni host paneli
    /// (aynı grupta); kaydedilene kadar hiçbir şey eklenmez.
    pub fn duplicate_host(&self, key: &HostKey) {
        let source = match key {
            HostKey::Saved(id) if self.library().get().saved(*id).is_some() => {
                EditTarget::Saved(*id)
            }
            HostKey::Config(alias) => {
                match self
                    .config_entries()
                    .into_iter()
                    .find(|e| &e.alias == alias)
                {
                    Some(entry) => EditTarget::Config(entry),
                    None => return self.toast(&format!("Host bulunamadı: {alias}")),
                }
            }
            HostKey::Saved(_) => return self.toast("Host bulunamadı"),
        };
        let group = self.library().get().meta(key).group();
        let editor = HostEditor::new_copy(self.library(), self.vault(), source, group);
        self.show_editor(&editor);
    }

    /// Düzenleme panelini sağdan açar; açık bir panel varsa yerini alır.
    fn open_editor(&self, target: EditTarget) -> HostEditor {
        let editor = HostEditor::new(self.library(), self.vault(), target);
        self.show_editor(&editor);
        editor
    }

    fn show_editor(&self, editor: &HostEditor) {
        editor.connect_closed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.imp().editor_split.set_show_sidebar(false)
        ));
        editor.connect_open_saved(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, id| {
                page.open_editor(EditTarget::Saved(id));
            }
        ));
        let split = &self.imp().editor_split;
        split.set_sidebar(Some(editor));
        split.set_show_sidebar(true);
        editor.focus_first();
    }

    fn ask_delete_host(&self, key: HostKey) {
        let HostKey::Saved(id) = key else {
            return;
        };
        let Some(item) = self.item(&key) else {
            return;
        };
        let library = self.library().clone();
        dialogs::confirm(
            self,
            "Host silinsin mi?",
            &format!("“{}” uygulamadan silinecek.", item.label),
            "Sil",
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || {
                    library.update(|lib| lib.remove_saved(id));
                    // Kasa açıksa parolası/anahtar seçimi de silinir; kilitliyse
                    // kayıt kalır ama hiçbir hostla eşleşmez (numaralar yeniden
                    // kullanılmaz).
                    if page.vault().is_unlocked() {
                        let _ = page
                            .vault()
                            .update(|v| v.remove_credential(&HostKey::Saved(id)));
                    }
                }
            ),
        );
    }

    // --- Gruplar ve etiketler ---

    /// Yeni grup adı sorar; `key` verilirse host o gruba taşınır.
    fn ask_new_group(&self, key: Option<HostKey>) {
        let body = match key.as_ref().and_then(|k| self.item(k)) {
            Some(item) => format!("“{}” bu gruba taşınacak.", item.label),
            None => "Hostları sonra kart menüsünden ya da düzenleme panelinden taşıyabilirsin."
                .to_string(),
        };
        let library = self.library().clone();
        dialogs::ask_name(
            self,
            "Yeni grup",
            &body,
            "Oluştur",
            "",
            |s| GroupName::new(s).is_ok(),
            move |name| {
                let Ok(group) = GroupName::new(&name) else {
                    return;
                };
                library.update(|lib| match &key {
                    Some(key) => lib.set_group(key, Some(group)),
                    None => {
                        lib.add_group(&group);
                    }
                });
            },
        );
    }

    fn ask_rename_group(&self, group: GroupName) {
        let page = self.downgrade();
        let initial = group.to_string();
        dialogs::ask_name(
            self,
            "Grubu yeniden adlandır",
            "Aynı adda bir grup varsa ikisi birleşir.",
            "Adlandır",
            &initial,
            |s| GroupName::new(s).is_ok(),
            move |name| {
                let (Some(page), Ok(new)) = (page.upgrade(), GroupName::new(&name)) else {
                    return;
                };
                let follow = *page.imp().filter.borrow() == HostFilter::Group(group.clone());
                if follow {
                    page.imp().filter.replace(HostFilter::Group(new.clone()));
                }
                page.library().update(|lib| {
                    lib.rename_group(&group, &new);
                });
            },
        );
    }

    fn ask_delete_group(&self, group: GroupName) {
        let count = HostFilter::Group(group.clone()).count(&self.imp().items.borrow());
        let body = if count == 0 {
            format!("“{group}” grubu silinecek.")
        } else {
            format!(
                "“{group}” grubu silinecek. İçindeki {count} host grupsuz kalır; hostlar silinmez."
            )
        };
        let library = self.library().clone();
        dialogs::confirm(self, "Grup silinsin mi?", &body, "Sil", move || {
            library.update(|lib| lib.delete_group(&group));
        });
    }

    fn ask_rename_tag(&self, tag: TagName) {
        let page = self.downgrade();
        let initial = tag.to_string();
        dialogs::ask_name(
            self,
            "Etiketi yeniden adlandır",
            "Etiket tüm hostlarda değişir.",
            "Adlandır",
            &initial,
            |s| TagName::new(s).is_ok(),
            move |name| {
                let (Some(page), Ok(new)) = (page.upgrade(), TagName::new(&name)) else {
                    return;
                };
                let follow = *page.imp().filter.borrow() == HostFilter::Tag(tag.clone());
                if follow {
                    page.imp().filter.replace(HostFilter::Tag(new.clone()));
                }
                page.library().update(|lib| lib.rename_tag(&tag, &new));
            },
        );
    }

    fn ask_delete_tag(&self, tag: TagName) {
        let library = self.library().clone();
        dialogs::confirm(
            self,
            "Etiket kaldırılsın mı?",
            &format!("“#{tag}” etiketi tüm hostlardan kaldırılacak; hostlar silinmez."),
            "Kaldır",
            move || library.update(|lib| lib.delete_tag(&tag)),
        );
    }
}

// --- Kenar çubuğu satırları ---

enum Icon {
    Name(&'static str),
    /// Etiketler için renkli nokta (`host_card::tag_color_class`).
    Tag(&'static str),
}

fn nav_heading(text: &str) -> gtk::ListBoxRow {
    gtk::ListBoxRow::builder()
        .selectable(false)
        .activatable(false)
        .focusable(false)
        .css_classes(["nav-heading"])
        .child(&gtk::Label::builder().label(text).xalign(0.0).build())
        .build()
}

/// Bir görünüm satırı: simge, ad, sayı; grup/etiket satırlarında ⋯ menüsü
/// (sağ tıkla da açılır).
fn nav_row(
    icon: Icon,
    label: &str,
    count: Option<usize>,
    menu: Option<gtk::gio::Menu>,
) -> gtk::ListBoxRow {
    let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let icon: gtk::Widget = match icon {
        Icon::Name(name) => gtk::Image::from_icon_name(name).upcast(),
        Icon::Tag(color) => gtk::Box::builder()
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .css_classes(["tag-dot", color])
            .build()
            .upcast(),
    };
    row_box.append(&icon);
    row_box.append(
        &gtk::Label::builder()
            .label(label)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build(),
    );
    let count_label = gtk::Label::builder()
        .label(count.map(|c| c.to_string()).unwrap_or_default())
        .css_classes(["nav-count"])
        .build();
    let row = gtk::ListBoxRow::builder()
        .child(&row_box)
        .tooltip_text(label)
        .build();

    if let Some(menu) = menu {
        row.add_css_class("tag-row");
        // Tuvaldeki gibi: ⋯ yalnızca üzerine gelinince görünür ve sayının
        // önünde durur; görünmezken yer kaplamaz.
        let button = gtk::MenuButton::builder()
            .child(&gtk::Label::new(Some("⋯")))
            .menu_model(&menu)
            .tooltip_text("Etiket işlemleri")
            .valign(gtk::Align::Center)
            .visible(false)
            .css_classes(["flat", "nav-row-menu"])
            .build();
        super::menus::style_button(&button);
        row_box.append(&button);
        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter(glib::clone!(
            #[weak]
            button,
            move |_, _, _| button.set_visible(true)
        ));
        motion.connect_leave(glib::clone!(
            #[weak]
            button,
            move |_| {
                if !button.is_active() {
                    button.set_visible(false);
                }
            }
        ));
        row.add_controller(motion.clone());
        button.connect_active_notify(glib::clone!(
            #[weak]
            motion,
            move |button| {
                if !button.is_active() && !motion.contains_pointer() {
                    button.set_visible(false);
                }
            }
        ));
        let click = gtk::GestureClick::builder()
            .button(gtk::gdk::BUTTON_SECONDARY)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak]
            button,
            move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                button.set_visible(true);
                button.popup();
            }
        ));
        row.add_controller(click);
    }
    row_box.append(&count_label);
    row
}
