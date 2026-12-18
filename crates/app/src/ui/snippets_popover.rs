//! Başlıktaki parçacık menüsü (ADR 0015). Düzen
//! `resources/ui/snippets-popover.ui`.
//!
//! Satırlar her açılışta (ve parçacıklar değişince) yeniden kurulur; arama
//! adda ve komutta geçer. Seçilen parçacık `chosen` sinyaliyle pencereye
//! gider; nereye yazılacağına (odaktaki bölme, yayın açıksa hepsi) pencere
//! karar verir.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use gtk::glib;
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::model::SnippetService;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/alperen_cpu/SshAlperen/ui/snippets-popover.ui")]
    pub struct SnippetsPopover {
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub empty_label: TemplateChild<gtk::Label>,
        pub service: OnceCell<SnippetService>,
        /// Satır sırasındaki parçacık kimlikleri.
        pub ids: RefCell<Vec<u32>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SnippetsPopover {
        const NAME: &'static str = "SshAlperenSnippetsPopover";
        type Type = super::SnippetsPopover;
        type ParentType = gtk::Popover;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SnippetsPopover {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("chosen")
                        .param_types([u32::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for SnippetsPopover {}
    impl PopoverImpl for SnippetsPopover {}
}

glib::wrapper! {
    pub struct SnippetsPopover(ObjectSubclass<imp::SnippetsPopover>)
        @extends gtk::Popover, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native,
            gtk::ShortcutManager;
}

impl SnippetsPopover {
    pub fn new(service: &SnippetService) -> Self {
        let popover: Self = glib::Object::new();
        let imp = popover.imp();
        let _ = imp.service.set(service.clone());
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak]
            popover,
            move |_| popover.rebuild()
        ));
        // Enter: ilk sonuç.
        imp.search_entry.connect_activate(glib::clone!(
            #[weak]
            popover,
            move |_| {
                let first = popover.imp().ids.borrow().first().copied();
                if let Some(id) = first {
                    popover.choose(id);
                }
            }
        ));
        imp.list.connect_row_activated(glib::clone!(
            #[weak]
            popover,
            move |_, row| {
                let id = usize::try_from(row.index())
                    .ok()
                    .and_then(|i| popover.imp().ids.borrow().get(i).copied());
                if let Some(id) = id {
                    popover.choose(id);
                }
            }
        ));
        service.connect_changed(glib::clone!(
            #[weak]
            popover,
            move |_| popover.rebuild()
        ));
        popover.connect_show(|popover| {
            popover.imp().search_entry.set_text("");
            popover.rebuild();
            popover.imp().search_entry.grab_focus();
        });
        popover
    }

    pub fn connect_chosen<F: Fn(&Self, u32) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "chosen",
            false,
            glib::closure_local!(move |popover: &Self, id: u32| f(popover, id)),
        )
    }

    fn choose(&self, id: u32) {
        self.popdown();
        self.emit_by_name::<()>("chosen", &[&id]);
    }

    fn rebuild(&self) {
        let imp = self.imp();
        let Some(service) = imp.service.get() else {
            return;
        };
        while let Some(row) = imp.list.row_at_index(0) {
            imp.list.remove(&row);
        }
        let query = imp.search_entry.text().to_lowercase();
        let all = service.get().snippets();
        let found: Vec<_> = all
            .iter()
            .filter(|s| {
                query.is_empty()
                    || s.name().to_lowercase().contains(&query)
                    || s.command().to_lowercase().contains(&query)
            })
            .collect();
        for (index, snippet) in found.iter().enumerate() {
            let name = gtk::Label::builder()
                .label(snippet.name())
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["snippet-pop-name"])
                .build();
            // Ne olacağı: Enter da basılır mı, yalnızca yazılır mı.
            let hint = gtk::Label::builder()
                .label(if snippet.runs() {
                    "↵ çalıştırır"
                } else {
                    "yalnızca yazar"
                })
                .css_classes(["snippet-pop-hint"])
                .build();
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            top.append(&name);
            top.append(&hint);
            let command = gtk::Label::builder()
                .label(snippet.command().lines().next().unwrap_or_default())
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["snippet-pop-command"])
                .build();
            let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
            text.append(&top);
            text.append(&command);
            let row = gtk::ListBoxRow::builder()
                .child(&text)
                .tooltip_text(snippet.command())
                .build();
            // İlk satır Enter'ın seçeceği satırdır (tuvalde yeşil).
            if index == 0 {
                row.add_css_class("default-row");
            }
            imp.list.append(&row);
        }
        imp.ids.replace(found.iter().map(|s| s.id()).collect());
        if found.is_empty() {
            imp.empty_label.set_label(if all.is_empty() {
                "Henüz parçacık yok. Sık yazdığın komutları “Parçacıkları yönet” ile ekle."
            } else {
                "Eşleşen parçacık yok."
            });
            imp.stack.set_visible_child_name("empty");
        } else {
            imp.stack.set_visible_child_name("list");
        }
    }
}
