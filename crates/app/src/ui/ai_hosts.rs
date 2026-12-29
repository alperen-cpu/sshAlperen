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
        #[template_child]
        pub select_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub select_all: TemplateChild<gtk::Button>,
        pub settings: OnceCell<SettingsService>,
        /// Aramaya uyan hostlar.
        pub shown: OnceCell<gtk::FilterListModel>,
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
            move |_, _, _, _| dialog.refresh()
        ));
        let _ = imp.shown.set(filtered.clone());
        dialog.refresh();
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
        imp.select_all.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| dialog.toggle_all()
        ));
        dialog.set_focus(Some(&*imp.search_entry));
        dialog
    }

    /// Listede görünen (aramaya uyan) hostlar.
    fn shown_hosts(&self) -> Vec<HostItem> {
        let Some(model) = self.imp().shown.get() else {
            return Vec::new();
        };
        model
            .iter::<glib::Object>()
            .filter_map(|o| {
                let object = o.ok()?.downcast::<glib::BoxedAnyObject>().ok()?;
                let host = object.try_borrow::<HostItem>().ok()?.clone();
                Some(host)
            })
            .collect()
    }

    /// Sayacı, düğmeyi ve boş liste yazısını günceller.
    fn refresh(&self) {
        let imp = self.imp();
        let hosts = self.shown_hosts();
        let ai = self.settings().get().ai;
        let allowed = hosts.iter().filter(|h| ai.is_allowed(&h.key)).count();
        imp.stack
            .set_visible_child_name(if hosts.is_empty() { "empty" } else { "list" });
        imp.select_bar.set_visible(!hosts.is_empty());
        imp.count_label
            .set_label(&format!("{} hosttan {allowed} izinli", hosts.len()));
        imp.select_all.set_label(if allowed == hosts.len() {
            "Tümünü kaldır"
        } else {
            "Tümünü seç"
        });
    }

    /// Görünen hostların hepsine izin verir; hepsi izinliyse kaldırır.
    /// Aramayla gizlenen hostlar değişmez.
    fn toggle_all(&self) {
        let hosts = self.shown_hosts();
        let ai = self.settings().get().ai;
        let allow = !hosts.iter().all(|h| ai.is_allowed(&h.key));
        self.settings().update(|s| {
            for host in &hosts {
                s.ai.set_allowed(&host.key, allow);
            }
        });
        // Satırlar işaretlerini ayardan yeniden okur.
        self.imp().list_view.set_factory(Some(&self.factory()));
        self.refresh();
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
                    .hexpand(true)
                    .build();
                let root = gtk::ToggleButton::builder()
                    .label("Root")
                    .valign(gtk::Align::Center)
                    .tooltip_text("Kasadaki parolayla root'a geçmeyi isteyebilsin")
                    .css_classes(["ai-root"])
                    .build();
                root.connect_toggled(glib::clone!(
                    #[weak]
                    dialog,
                    #[weak]
                    row,
                    move |root| {
                        if let Some(host) = host_of(&row) {
                            let on = root.is_active();
                            dialog
                                .settings()
                                .update(|s| s.ai.set_root_allowed(&host.key, on));
                        }
                    }
                ));
                check.connect_toggled(glib::clone!(
                    #[weak]
                    dialog,
                    #[weak]
                    row,
                    #[weak]
                    root,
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
                        // İzin kalkınca root da kalkar.
                        root.set_sensitive(on);
                        root.set_active(dialog.settings().get().ai.is_root_allowed(&host.key));
                        dialog.refresh();
                    }
                ));
                let line = gtk::Box::builder().spacing(8).margin_end(8).build();
                line.append(&check);
                line.append(&root);
                row.set_activatable(false);
                row.set_child(Some(&line));
            }
        ));
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_, row| {
                let Some(row) = row.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let line = row.child();
                let check = line.as_ref().and_then(gtk::Widget::first_child);
                let root = line.as_ref().and_then(gtk::Widget::last_child);
                let (Some(host), Some(check), Some(root)) = (
                    host_of(row),
                    check.and_downcast::<gtk::CheckButton>(),
                    root.and_downcast::<gtk::ToggleButton>(),
                ) else {
                    return;
                };
                if let Some(label) = check.child().and_downcast::<gtk::Label>() {
                    label.set_label(&format!("{}  ·  {}", host.label, host.subtitle));
                }
                let ai = dialog.settings().get().ai;
                check.set_active(ai.is_allowed(&host.key));
                root.set_sensitive(ai.is_allowed(&host.key));
                root.set_active(ai.is_root_allowed(&host.key));
            }
        ));
        factory
    }
}
