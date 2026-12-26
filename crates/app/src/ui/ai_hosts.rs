//! Yapay zekâya açılan hostların seçimi (ADR 0029). Düzen
//! `resources/ui/ai-hosts.ui`. İşaret değişince ayar hemen güncellenir;
//! listede izinliler başta durur.

use std::cell::{OnceCell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::HostItem;
use domain::library::prepare_query;
use gtk::{gio, glib, pango};

use crate::model::SettingsService;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/ai-hosts.ui")]
    pub struct AiHosts {
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub list_view: TemplateChild<gtk::ListView>,
        pub settings: OnceCell<SettingsService>,
        pub query: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AiHosts {
        const NAME: &'static str = "SshAlperenAiHosts";
        type Type = super::AiHosts;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for AiHosts {}
    impl WidgetImpl for AiHosts {}
    impl AdwDialogImpl for AiHosts {}
}

glib::wrapper! {
    pub struct AiHosts(ObjectSubclass<imp::AiHosts>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

/// Listedeki satırın hostu.
fn host_of(row: &gtk::ListItem) -> Option<HostItem> {
    let object = row.item().and_downcast::<glib::BoxedAnyObject>()?;
    let host = object.try_borrow::<HostItem>().ok()?.clone();
    Some(host)
}

impl AiHosts {
    pub fn new(settings: &SettingsService, mut hosts: Vec<HostItem>) -> Self {
        let dialog: Self = glib::Object::new();
        let imp = dialog.imp();
        let _ = imp.settings.set(settings.clone());
        let ai = settings.get().ai;
        hosts.sort_by_key(|h| (!ai.is_allowed(&h.key), h.label.to_lowercase()));

        let model: gio::ListStore = hosts.into_iter().map(glib::BoxedAnyObject::new).collect();
        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak]
            dialog,
            #[upgrade_or]
            true,
            move |object| {
                object
                    .downcast_ref::<glib::BoxedAnyObject>()
                    .and_then(|o| o.try_borrow::<HostItem>().ok())
                    .is_some_and(|h| h.matches_prepared(&dialog.imp().query.borrow()))
            }
        ));
        let filtered = gtk::FilterListModel::new(Some(model), Some(filter.clone()));
        filtered.connect_items_changed(glib::clone!(
            #[weak]
            dialog,
            move |model, _, _, _| dialog.show_list(model.n_items() > 0)
        ));
        dialog.show_list(filtered.n_items() > 0);
        imp.list_view.set_factory(Some(&dialog.factory()));
        imp.list_view
            .set_model(Some(&gtk::NoSelection::new(Some(filtered))));
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak]
            dialog,
            move |entry| {
                dialog.imp().query.replace(prepare_query(&entry.text()));
                filter.changed(gtk::FilterChange::Different);
            }
        ));
        dialog.set_focus(Some(&*imp.search_entry));
        dialog
    }

    fn show_list(&self, any: bool) {
        self.imp()
            .stack
            .set_visible_child_name(if any { "list" } else { "empty" });
    }

    fn settings(&self) -> &SettingsService {
        self.imp()
            .settings
            .get()
            .expect("AiHosts::new ayarları kurar")
    }

    fn factory(&self) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_, row| {
                let Some(row) = row.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let label = gtk::Label::builder()
                    .xalign(0.0)
                    .ellipsize(pango::EllipsizeMode::End)
                    .margin_start(8)
                    .build();
                let check = gtk::CheckButton::builder()
                    .child(&label)
                    .margin_top(6)
                    .margin_bottom(6)
                    .build();
                check.connect_toggled(glib::clone!(
                    #[weak]
                    dialog,
                    #[weak]
                    row,
                    move |check| {
                        let Some(host) = host_of(&row) else {
                            return;
                        };
                        // Satır yeniden kullanılırken de çalışır; ayar zaten
                        // aynıysa `update` bir şey yapmaz.
                        let on = check.is_active();
                        dialog
                            .settings()
                            .update(|s| s.ai.set_allowed(&host.key, on));
                    }
                ));
                row.set_activatable(false);
                row.set_child(Some(&check));
            }
        ));
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_, row| {
                let Some(row) = row.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let (Some(host), Some(check)) =
                    (host_of(row), row.child().and_downcast::<gtk::CheckButton>())
                else {
                    return;
                };
                if let Some(label) = check.child().and_downcast::<gtk::Label>() {
                    label.set_label(&format!("{}  ·  {}", host.label, host.subtitle));
                }
                check.set_active(dialog.settings().get().ai.is_allowed(&host.key));
            }
        ));
        factory
    }
}
