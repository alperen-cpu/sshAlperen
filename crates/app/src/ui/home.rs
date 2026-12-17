//! Sabit "Hostlar" sekmesi. Düzen `resources/ui/home.ui` içindedir.
//!
//! - Gösterilen hostlar: `~/.ssh/config` hostları (`HostsService`) ve
//!   uygulamada kayıtlı hostlar (`LibraryService`); birleştirme
//!   `HostLibrary::items`, neyin görüneceği `domain::arrange` işidir.
//! - Solda görünümler: tüm hostlar, favoriler, anahtarlık, etiketler. Gruplar Termius
//!   gibi "Tüm hostlar" ekranında kutucuktur; tıklanınca gruba girilir.
//! - Herhangi bir veri değişince kenar çubuğu ve ızgara baştan kurulur;
//!   art arda gelen değişiklikler tek yenilemede birleşir. Kart menüleri
//!   ancak açılırken kurulur (275 hostta yenileme ~10 sn → ~0,15 sn). Binlerce
//!   host gerekirse tek bir `GtkGridView` + bölüm başlıklarına geçilmelidir.
//! - Sayfa oturum açmaz; isteği `session-requested` sinyaliyle pencereye
//!   bildirir. Kullanıcı mesajları `toast` sinyaliyle gider.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::settings::HostView;
use domain::{
    Destination, GroupName, GroupSummary, HostEntry, HostFilter, HostItem, HostKey, HostLibrary,
    SessionSpec, TagName, arrange,
};
use gtk::glib;
use gtk::glib::subclass::Signal;

use super::dialogs;
use super::group_card::{GroupCard, group_menu};
use super::host_card::{HostCard, action_item, actions};
use super::host_editor::{EditTarget, HostEditor};
use super::keychain_page::KeychainPage;
use crate::model::ssh_keys::KeyTools;
use crate::model::{
    HostObject, HostsService, LibraryService, SessionRequest, SettingsService, VaultService,
};

/// Kenar çubuğundaki bir satırın açtığı ekran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nav {
    Hosts(HostFilter),
    Keychain,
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
        pub search_clamp: TemplateChild<adw::Clamp>,
        #[template_child]
        pub new_host_button: TemplateChild<adw::SplitButton>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub back_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub group_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub grid_view_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub list_view_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub shelves_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub empty_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub editor_split: TemplateChild<adw::OverlaySplitView>,

        pub hosts: OnceCell<HostsService>,
        pub library: OnceCell<LibraryService>,
        pub vault: OnceCell<VaultService>,
        pub settings: OnceCell<SettingsService>,
        pub keychain: OnceCell<KeychainPage>,
        /// Anahtarlık ekranı açık mı?
        pub showing_keychain: Cell<bool>,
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
        tools: KeyTools,
    ) -> Self {
        let page: Self = glib::Object::new();
        let imp = page.imp();
        let _ = imp.hosts.set(hosts.clone());
        let _ = imp.library.set(library.clone());
        let _ = imp.vault.set(vault.clone());
        let _ = imp.settings.set(settings.clone());

        let keychain = KeychainPage::new(vault, tools);
        keychain.connect_toast(glib::clone!(
            #[weak]
            page,
            move |_, msg| page.toast(msg)
        ));
        imp.content_stack.add_named(&keychain, Some("keychain"));
        let _ = imp.keychain.set(keychain);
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
        page.refresh_now();
        page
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

    fn config_entries(&self) -> Vec<HostEntry> {
        let model = self.hosts().model();
        (0..model.n_items())
            .filter_map(|i| model.item(i).and_downcast::<HostObject>())
            .map(|h| h.entry().clone())
            .collect()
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
    /// birleşir.
    fn refresh(&self) {
        if self.imp().refresh_pending.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move || {
                page.imp().refresh_pending.set(false);
                page.refresh_now();
            }
        ));
    }

    /// Listeyi, kenar çubuğunu ve ızgarayı hemen yeniden kurar.
    fn refresh_now(&self) {
        let items = self.library().get().items(&self.config_entries());
        self.imp().items.replace(items);
        self.rebuild_nav();
        self.rebuild_content();
    }

    // --- Kenar çubuğu ---

    /// Kenar çubuğu: tüm hostlar, favoriler, etiketler. Gruplar burada değil,
    /// "Tüm hostlar" ekranında kutucuk olarak durur (Termius gibi).
    fn rebuild_nav(&self) {
        let imp = self.imp();
        let library = self.library().get();
        let items = imp.items.borrow();
        let mut rows: Vec<(gtk::ListBoxRow, Option<Nav>)> = Vec::new();
        let count = |f: &HostFilter| Some(f.count(&items));

        for (icon, filter) in [
            ("network-server-symbolic", HostFilter::All),
            ("starred-symbolic", HostFilter::Favorites),
        ] {
            let row = nav_row(Icon::Name(icon), &filter.title(), count(&filter), None);
            rows.push((row, Some(Nav::Hosts(filter))));
        }
        // Kilitliyken anahtar sayısı bilinmez; sayı yerine boş bırakılır.
        let keys = self.vault().data().map(|d| d.keys().len());
        let row = nav_row(
            Icon::Name("sshalperen-key-symbolic"),
            "Anahtarlık",
            keys,
            None,
        );
        rows.push((row, Some(Nav::Keychain)));

        let tags = library.tags();
        if !tags.is_empty() {
            rows.push((nav_heading("ETİKETLER"), None));
        }
        for tag in tags {
            let target = tag.as_str().to_variant();
            let menu = gtk::gio::Menu::new();
            menu.append_item(&action_item(
                "Yeniden adlandır…",
                actions::RENAME_TAG,
                &target,
            ));
            menu.append_item(&action_item(
                "Hostlardan kaldır…",
                actions::DELETE_TAG,
                &target,
            ));
            let filter = HostFilter::Tag(tag.clone());
            let row = nav_row(Icon::Hash, tag.as_str(), count(&filter), Some(menu));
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
            _ if imp.showing_keychain.get() => Nav::Keychain,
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
                Some(Nav::Hosts(HostFilter::Group(_)) | Nav::Keychain) | None => {}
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
            None => {}
        }
    }

    /// Bir görünüme geçer (kenar çubuğu, grup kutucuğu, geri düğmesi).
    fn show(&self, filter: HostFilter) {
        self.imp().showing_keychain.set(false);
        self.imp().filter.replace(filter);
        self.rebuild_nav();
        self.rebuild_content();
    }

    /// Anahtarlık ekranı: arama ve "Yeni host" gizlenir.
    pub fn show_keychain(&self) {
        self.imp().showing_keychain.set(true);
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
        let keychain = imp.showing_keychain.get();
        imp.search_clamp.set_visible(!keychain);
        imp.new_host_button.set_visible(!keychain);
        if keychain {
            imp.content_stack.set_visible_child_name("keychain");
            return;
        }
        let filter = imp.filter.borrow().clone();
        let query = imp.search_entry.text();
        let groups = self.library().get().groups();
        let items = imp.items.borrow().clone();
        let listing = arrange(&items, &groups, &filter, &query);

        // Başlık: grubun içindeyken geri düğmesi ve grup menüsü.
        let in_group = match &filter {
            HostFilter::Group(g) => Some(g.clone()),
            _ => None,
        };
        imp.back_button.set_visible(in_group.is_some());
        imp.group_menu_button.set_visible(in_group.is_some());
        if let Some(g) = &in_group {
            imp.group_menu_button
                .set_menu_model(Some(&group_menu(g.as_str())));
        }
        imp.title_label.set_label(&filter.title());
        let mut summary = format!("{} host", filter.count(&items));
        if filter == HostFilter::All {
            summary.push_str(&format!(
                " · {} grup · {} favori",
                groups.len(),
                HostFilter::Favorites.count(&items)
            ));
        }
        imp.count_label.set_label(&summary);

        while let Some(child) = imp.shelves_box.first_child() {
            imp.shelves_box.remove(&child);
        }
        let show_headings = !listing.groups.is_empty();
        if !listing.groups.is_empty() {
            imp.shelves_box
                .append(&self.groups_view(listing.groups.clone()));
        }
        if !listing.hosts.is_empty() {
            let title = show_headings.then_some("Hostlar");
            imp.shelves_box
                .append(&self.hosts_view(title, listing.hosts.clone(), &groups));
        }
        imp.visible.replace(listing.hosts.clone());

        if !listing.is_empty() {
            imp.content_stack.set_visible_child_name("hosts");
            return;
        }
        // AdwStatusPage açıklaması Pango işaretlemesi yorumlar: kullanıcı metni kaçırılır.
        let query = query.trim();
        let (title, description) = if !query.is_empty() {
            (
                "Eşleşen host yok".to_string(),
                format!(
                    "Enter'a basarak doğrudan bağlan: {}",
                    glib::markup_escape_text(query)
                ),
            )
        } else if items.is_empty() && groups.is_empty() {
            (
                "Host yok".to_string(),
                "“Yeni host” ile ekle ya da ~/.ssh/config dosyana Host yaz. \
                 Yukarıya user@host yazıp Enter'a basarak da bağlanabilirsin."
                    .to_string(),
            )
        } else if in_group.is_some() {
            (
                "Bu grup boş".to_string(),
                "Yeni host eklerken bu grubu seç ya da bir hostun menüsünden “Gruba taşı”."
                    .to_string(),
            )
        } else {
            (
                format!("{}: boş", filter.title()),
                "Hostun menüsündeki “Düzenle…” ile buraya ekleyebilirsin.".to_string(),
            )
        };
        imp.empty_page.set_title(&title);
        imp.empty_page.set_description(Some(&description));
        imp.content_stack.set_visible_child_name("empty");
    }

    fn section(title: Option<&str>, flow: &gtk::FlowBox) -> gtk::Box {
        let container = gtk::Box::new(gtk::Orientation::Vertical, 10);
        if let Some(title) = title {
            container.append(
                &gtk::Label::builder()
                    .label(title)
                    .xalign(0.0)
                    .css_classes(["shelf-title"])
                    .build(),
            );
        }
        container.append(flow);
        container
    }

    fn flow_box() -> gtk::FlowBox {
        gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(true)
            .homogeneous(true)
            .min_children_per_line(1)
            .max_children_per_line(8)
            .column_spacing(14)
            .row_spacing(14)
            .css_classes(["host-grid"])
            .build()
    }

    fn groups_view(&self, groups: Vec<GroupSummary>) -> gtk::Box {
        let flow = Self::flow_box();
        for group in &groups {
            let card = GroupCard::default();
            card.bind(group);
            let name = group.name.clone();
            self.accept_host_drops(&card, move |lib, key| {
                lib.set_group(key, Some(name.clone()));
            });
            flow.insert(&card, -1);
        }
        flow.connect_child_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, child| {
                let group = usize::try_from(child.index())
                    .ok()
                    .and_then(|i| groups.get(i));
                if let Some(group) = group {
                    page.show(HostFilter::Group(group.name.clone()));
                }
            }
        ));
        Self::section(Some("Gruplar"), &flow)
    }

    fn hosts_view(
        &self,
        title: Option<&str>,
        items: Vec<HostItem>,
        groups: &[GroupName],
    ) -> gtk::Box {
        let flow = Self::flow_box();
        let view = self.host_view();
        self.imp().shown_view.set(view);
        let list = view == HostView::List;
        if list {
            flow.set_max_children_per_line(1);
            flow.set_row_spacing(8);
            flow.add_css_class("list");
        }
        for item in &items {
            let card = HostCard::default();
            if list {
                card.set_list_layout();
            }
            card.bind(item, groups);
            flow.insert(&card, -1);
        }
        flow.connect_child_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, child| {
                let item = usize::try_from(child.index())
                    .ok()
                    .and_then(|i| items.get(i));
                if let Some(item) = item {
                    page.request(item.session());
                }
            }
        ));
        Self::section(title, &flow)
    }

    // --- Arama ve bağlanma ---

    fn setup_search(&self) {
        let imp = self.imp();
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.rebuild_content()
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

    /// Düzenleme panelini sağdan açar; açık bir panel varsa yerini alır.
    fn open_editor(&self, target: EditTarget) {
        let editor = HostEditor::new(self.library(), self.vault(), target);
        editor.connect_closed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.imp().editor_split.set_show_sidebar(false)
        ));
        editor.connect_open_saved(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, id| page.open_editor(EditTarget::Saved(id))
        ));
        let split = &self.imp().editor_split;
        split.set_sidebar(Some(&editor));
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
            None => "Hostları sonra kart menüsünden ya da düzenleme penceresinden taşıyabilirsin."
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
            "Kaydet",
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
            "Kaydet",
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
    /// Etiketler için `#` işareti.
    Hash,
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
        Icon::Hash => gtk::Label::builder()
            .label("#")
            .width_chars(2)
            .css_classes(["nav-hash"])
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
    row_box.append(
        &gtk::Label::builder()
            .label(count.map(|c| c.to_string()).unwrap_or_default())
            .css_classes(["nav-count"])
            .build(),
    );
    let row = gtk::ListBoxRow::builder()
        .child(&row_box)
        .tooltip_text(label)
        .build();

    if let Some(menu) = menu {
        let button = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .menu_model(&menu)
            .tooltip_text("İşlemler")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular", "nav-row-menu"])
            .build();
        row_box.append(&button);
        let click = gtk::GestureClick::builder()
            .button(gtk::gdk::BUTTON_SECONDARY)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak]
            button,
            move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                button.popup();
            }
        ));
        row.add_controller(click);
    }
    row
}
