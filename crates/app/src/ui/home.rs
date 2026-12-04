//! Sabit "Hostlar" sekmesi. Düzen `resources/ui/home.ui` içindedir.
//!
//! Sayfa oturum açmaz; bağlanma isteğini `session-requested` sinyaliyle
//! pencereye bildirir. Kullanıcıya gösterilecek mesajlar `toast` sinyaliyle gider.

use std::cell::OnceCell;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::{Destination, SessionSpec};
use gtk::glib;
use gtk::glib::subclass::Signal;

use super::host_card::HostCard;
use crate::model::{HostObject, HostsService, SessionRequest};

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/home.ui")]
    pub struct HomePage {
        #[template_child]
        pub split_view: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub section_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub host_grid: TemplateChild<gtk::GridView>,
        #[template_child]
        pub empty_page: TemplateChild<adw::StatusPage>,

        pub hosts: OnceCell<HostsService>,
        pub filtered: OnceCell<gtk::FilterListModel>,
        pub filter: OnceCell<gtk::CustomFilter>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HomePage {
        const NAME: &'static str = "SshAlperenHomePage";
        type Type = super::HomePage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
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

impl HomePage {
    pub fn new(hosts: &HostsService) -> Self {
        let page: Self = glib::Object::new();
        let _ = page.imp().hosts.set(hosts.clone());
        page.setup_sections();
        page.setup_grid();
        page.setup_search();
        page.update_empty_state();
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

    fn request(&self, spec: SessionSpec) {
        self.emit_by_name::<()>("session-requested", &[&SessionRequest(spec)]);
    }

    fn toast(&self, msg: &str) {
        self.emit_by_name::<()>("toast", &[&msg.to_string()]);
    }

    fn setup_sections(&self) {
        let list = &self.imp().section_list;
        if let Some(first) = list.row_at_index(0) {
            list.select_row(Some(&first));
        }
    }

    fn setup_grid(&self) {
        let imp = self.imp();
        let hosts = imp.hosts.get().expect("new() servisi ayarlar").model();

        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[upgrade_or]
            true,
            move |obj| {
                let query = page.imp().search_entry.text();
                obj.downcast_ref::<HostObject>()
                    .is_some_and(|h| h.entry().matches(&query))
            }
        ));
        let filtered = gtk::FilterListModel::new(Some(hosts), Some(filter.clone()));
        filtered.connect_items_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, _, _, _| page.update_empty_state()
        ));

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                item.set_child(Some(&HostCard::default()));
            }
        });
        factory.connect_bind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let host = item.item().and_downcast::<HostObject>();
            let card = item.child().and_downcast::<HostCard>();
            if let (Some(host), Some(card)) = (host, card) {
                card.bind(host.entry());
            }
        });

        imp.host_grid
            .set_model(Some(&gtk::NoSelection::new(Some(filtered.clone()))));
        imp.host_grid.set_factory(Some(&factory));
        imp.host_grid.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, position| {
                if let Some(host) = page.filtered_host(position) {
                    page.request(SessionSpec::Ssh(Destination::Alias(
                        host.entry().alias.clone(),
                    )));
                }
            }
        ));

        let _ = imp.filtered.set(filtered);
        let _ = imp.filter.set(filter);
    }

    fn setup_search(&self) {
        let imp = self.imp();
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                if let Some(filter) = page.imp().filter.get() {
                    filter.changed(gtk::FilterChange::Different);
                }
                page.update_empty_state();
            }
        ));
        imp.search_entry.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.quick_connect()
        ));
    }

    fn filtered_host(&self, position: u32) -> Option<HostObject> {
        self.imp().filtered.get()?.item(position).and_downcast()
    }

    /// Arama kutusunda Enter: ilk eşleşen host'a, yoksa yazılan adrese bağlan.
    fn quick_connect(&self) {
        let entry = &self.imp().search_entry;
        let query = entry.text().trim().to_string();
        if query.is_empty() {
            return;
        }
        let spec = match self.filtered_host(0) {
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

    /// Izgara boşsa nedenini (hiç host yok / aramayla eşleşen yok) gösterir.
    fn update_empty_state(&self) {
        let imp = self.imp();
        let total = imp.hosts.get().map_or(0, |h| h.model().n_items());
        let visible = imp.filtered.get().map_or(0, |f| f.n_items());
        if visible > 0 {
            imp.content_stack.set_visible_child_name("hosts");
            return;
        }
        let query = imp.search_entry.text();
        if total == 0 {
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
}
