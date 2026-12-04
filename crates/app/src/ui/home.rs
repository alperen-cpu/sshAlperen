//! Sabit "Hostlar" sekmesi. Düzen `resources/ui/home.ui` içindedir.
//!
//! - Hostlar bölümlere ayrılır: Favoriler, gruplar (alfabetik), Diğer
//!   (`domain::Section`). Her host tek bir bölümde görünür.
//! - Host listesi `HostsService`ten, favori/grup bilgisi `LibraryService`ten
//!   gelir; ikisinden biri değişince bölümler yeniden kurulur.
//! - Sayfa oturum açmaz; isteği `session-requested` sinyaliyle pencereye
//!   bildirir. Kullanıcı mesajları `toast` sinyaliyle gider.
//!
//! Not: bölüm başına `GtkFlowBox` kullanılır (kartlar önceden oluşturulur).
//! Yüzlerce host için uygundur; binlerce host gerekirse tek bir
//! `GtkGridView` + bölüm başlıklarına geçilmelidir.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{Destination, GroupName, HostAlias, HostLibrary, Section, SessionSpec};
use gtk::glib;
use gtk::glib::subclass::Signal;

use super::host_card::{HostCard, actions};
use crate::model::{HostObject, HostsService, LibraryService, SessionRequest};

/// Ekrandaki bir bölüm: içindeki hostları süzen model ve kutusu.
#[derive(Debug)]
struct SectionView {
    container: gtk::Box,
    filter: gtk::CustomFilter,
    model: gtk::FilterListModel,
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/home.ui")]
    pub struct HomePage {
        #[template_child]
        pub section_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub sections_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub empty_page: TemplateChild<adw::StatusPage>,

        pub hosts: OnceCell<HostsService>,
        pub library: OnceCell<LibraryService>,
        pub(super) sections: RefCell<Vec<SectionView>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HomePage {
        const NAME: &'static str = "SshAlperenHomePage";
        type Type = super::HomePage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.install_action(
                actions::TOGGLE_FAVORITE,
                Some(glib::VariantTy::STRING),
                |page, _, param| {
                    if let Some(alias) = param.and_then(alias_from_variant) {
                        page.toggle_favorite(&alias);
                    }
                },
            );
            klass.install_action(
                actions::SET_GROUP,
                Some(glib::VariantTy::new("(ss)").expect("geçerli tip")),
                |page, _, param| {
                    let Some((alias, group)) = param.and_then(|v| v.get::<(String, String)>())
                    else {
                        return;
                    };
                    let Ok(alias) = HostAlias::new(alias) else {
                        return;
                    };
                    // Boş grup adı: gruptan çıkar.
                    let group = GroupName::new(&group).ok();
                    page.library().update(|lib| lib.set_group(&alias, group));
                },
            );
            klass.install_action(
                actions::NEW_GROUP,
                Some(glib::VariantTy::STRING),
                |page, _, param| {
                    if let Some(alias) = param.and_then(alias_from_variant) {
                        page.ask_new_group(alias);
                    }
                },
            );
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

fn alias_from_variant(v: &glib::Variant) -> Option<HostAlias> {
    v.get::<String>().and_then(|s| HostAlias::new(s).ok())
}

impl HomePage {
    pub fn new(hosts: &HostsService, library: &LibraryService) -> Self {
        let page: Self = glib::Object::new();
        let imp = page.imp();
        let _ = imp.hosts.set(hosts.clone());
        let _ = imp.library.set(library.clone());

        if let Some(first) = imp.section_list.row_at_index(0) {
            imp.section_list.select_row(Some(&first));
        }
        hosts.model().connect_items_changed(glib::clone!(
            #[weak]
            page,
            move |_, _, _, _| page.rebuild_sections()
        ));
        library.connect_changed(glib::clone!(
            #[weak]
            page,
            move |_| page.rebuild_sections()
        ));
        page.setup_search();
        page.rebuild_sections();
        page
    }

    pub fn focus_search(&self) {
        self.imp().search_entry.grab_focus();
    }

    pub fn connect_session_requested<F: Fn(&Self, SessionSpec) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "session-requested",
            false,
            glib::closure_local!(move |page: &Self, req: SessionRequest| f(page, req.0)),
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

    fn request(&self, spec: SessionSpec) {
        self.emit_by_name::<()>("session-requested", &[&SessionRequest(spec)]);
    }

    fn toast(&self, msg: &str) {
        self.emit_by_name::<()>("toast", &[&msg.to_string()]);
    }

    // --- Bölümler ---

    /// Bölümleri baştan kurar: hangi bölümlerin gerektiği host listesine ve
    /// favori/grup bilgisine bağlıdır.
    fn rebuild_sections(&self) {
        let imp = self.imp();
        let model = self.hosts().model();
        let library = Rc::new(self.library().get());
        let groups: Rc<[GroupName]> = library.groups().into();

        let mut needed = BTreeSet::new();
        for i in 0..model.n_items() {
            if let Some(host) = model.item(i).and_downcast::<HostObject>() {
                needed.insert(library.section(&host.entry().alias));
            }
        }

        let mut sections = imp.sections.borrow_mut();
        for old in sections.drain(..) {
            imp.sections_box.remove(&old.container);
        }
        for section in needed {
            let view = self.section_view(section, &model, &library, &groups);
            imp.sections_box.append(&view.container);
            sections.push(view);
        }
        drop(sections);
        self.update_visibility();
    }

    fn section_view(
        &self,
        section: Section,
        model: &gtk::gio::ListStore,
        library: &Rc<HostLibrary>,
        groups: &Rc<[GroupName]>,
    ) -> SectionView {
        let title = section.title();
        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[strong]
            library,
            #[upgrade_or]
            false,
            move |obj| {
                let query = page.imp().search_entry.text();
                obj.downcast_ref::<HostObject>().is_some_and(|h| {
                    library.section(&h.entry().alias) == section && h.entry().matches(&query)
                })
            }
        ));
        let filtered = gtk::FilterListModel::new(Some(model.clone()), Some(filter.clone()));

        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(true)
            .homogeneous(true)
            .min_children_per_line(1)
            .max_children_per_line(6)
            .column_spacing(12)
            .row_spacing(12)
            .css_classes(["host-grid"])
            .build();
        flow.bind_model(
            Some(&filtered),
            glib::clone!(
                #[strong]
                library,
                #[strong]
                groups,
                move |obj| {
                    let card = HostCard::default();
                    if let Some(host) = obj.downcast_ref::<HostObject>() {
                        card.bind(host.entry(), &library.meta(&host.entry().alias), &groups);
                    }
                    card.upcast()
                }
            ),
        );
        flow.connect_child_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[weak]
            filtered,
            move |_, child| {
                let host = u32::try_from(child.index())
                    .ok()
                    .and_then(|i| filtered.item(i))
                    .and_downcast::<HostObject>();
                if let Some(host) = host {
                    page.connect_to(&host);
                }
            }
        ));

        let header = gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["heading", "host-section-title"])
            .build();
        let container = gtk::Box::new(gtk::Orientation::Vertical, 6);
        container.append(&header);
        container.append(&flow);
        SectionView {
            container,
            filter,
            model: filtered,
        }
    }

    /// Boş bölümleri gizler; hiçbir şey görünmüyorsa boş durum ekranını gösterir.
    fn update_visibility(&self) {
        let imp = self.imp();
        let mut visible = 0;
        for view in imp.sections.borrow().iter() {
            let n = view.model.n_items();
            view.container.set_visible(n > 0);
            visible += n;
        }
        if visible > 0 {
            imp.content_stack.set_visible_child_name("hosts");
            return;
        }
        let query = imp.search_entry.text();
        if self.hosts().model().n_items() == 0 {
            imp.empty_page.set_title("Host yok");
            imp.empty_page.set_description(Some(
                "~/.ssh/config dosyasına Host ekle ya da yukarıya user@host yazıp Enter'a bas.",
            ));
        } else {
            imp.empty_page.set_title("Eşleşen host yok");
            imp.empty_page.set_description(Some(&format!(
                "Enter'a basarak doğrudan bağlan: {}",
                glib::markup_escape_text(query.trim())
            )));
        }
        imp.content_stack.set_visible_child_name("empty");
    }

    // --- Arama ve bağlanma ---

    fn setup_search(&self) {
        let imp = self.imp();
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                for view in page.imp().sections.borrow().iter() {
                    view.filter.changed(gtk::FilterChange::Different);
                }
                page.update_visibility();
            }
        ));
        imp.search_entry.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.quick_connect()
        ));
    }

    fn connect_to(&self, host: &HostObject) {
        self.request(SessionSpec::Ssh(Destination::Alias(
            host.entry().alias.clone(),
        )));
    }

    /// Ekranda görünen ilk host (bölüm sırasıyla).
    fn first_visible_host(&self) -> Option<HostObject> {
        self.imp()
            .sections
            .borrow()
            .iter()
            .find_map(|view| view.model.item(0).and_downcast::<HostObject>())
    }

    /// Arama kutusunda Enter: ilk görünen host'a, yoksa yazılan adrese bağlan.
    fn quick_connect(&self) {
        let entry = &self.imp().search_entry;
        let query = entry.text().trim().to_string();
        if query.is_empty() {
            return;
        }
        let spec = match self.first_visible_host() {
            Some(host) => SessionSpec::Ssh(Destination::Alias(host.entry().alias.clone())),
            None => match Destination::parse_address(&query) {
                Ok(dest) => SessionSpec::Ssh(dest),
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

    // --- Favori ve gruplar ---

    fn toggle_favorite(&self, alias: &HostAlias) {
        self.library().update(|lib| {
            let favorite = lib.is_favorite(alias);
            lib.set_favorite(alias, !favorite);
        });
    }

    /// Yeni grup adı sorar ve host'u o gruba taşır.
    fn ask_new_group(&self, alias: HostAlias) {
        const CREATE: &str = "create";
        let entry = gtk::Entry::builder()
            .placeholder_text("Grup adı")
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::builder()
            .heading("Yeni grup")
            .body(format!("{alias} bu gruba taşınacak."))
            .extra_child(&entry)
            .default_response(CREATE)
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Vazgeç"), (CREATE, "Oluştur")]);
        dialog.set_response_appearance(CREATE, adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled(CREATE, false);
        entry.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |entry| {
                dialog.set_response_enabled(CREATE, GroupName::new(&entry.text()).is_ok());
            }
        ));
        dialog.connect_response(
            Some(CREATE),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                #[weak]
                entry,
                move |_, _| {
                    if let Ok(group) = GroupName::new(&entry.text()) {
                        page.library()
                            .update(|lib| lib.set_group(&alias, Some(group)));
                    }
                }
            ),
        );
        dialog.present(Some(self));
        entry.grab_focus();
    }
}
