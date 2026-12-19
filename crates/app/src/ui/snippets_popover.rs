//! Başlıktaki parçacık menüsü (ADR 0015). Düzen
//! `resources/ui/snippets-popover.ui`.
//!
//! Satırlar her açılışta (ve parçacıklar değişince) yeniden kurulur; arama
//! adda ve komutta geçer. Kullanıcının parçacıklarından sonra hazır
//! parçacıklar (`domain::snippet_presets`) kategori kategori listelenir.
//! Seçilen parçacığın komutu ve "çalıştır" bayrağı `chosen` sinyaliyle
//! pencereye gider; değişkenleri sormak ve nereye yazılacağına (odaktaki
//! bölme, yayın açıksa hepsi) karar vermek pencerenin işidir.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use gtk::glib;
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use domain::snippet_presets;

use crate::model::SnippetService;

/// Seçilebilir satırın komutu ve "çalıştır" bayrağı.
type Choice = (String, bool);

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
        /// Satır sırasıyla (komut, çalıştır) (`None`: bölüm başlığı).
        pub inputs: RefCell<Vec<Option<Choice>>>,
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
                        .param_types([String::static_type(), bool::static_type()])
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
                let first = popover
                    .imp()
                    .inputs
                    .borrow()
                    .iter()
                    .flatten()
                    .next()
                    .cloned();
                if let Some(choice) = first {
                    popover.choose(choice);
                }
            }
        ));
        imp.list.connect_row_activated(glib::clone!(
            #[weak]
            popover,
            move |_, row| {
                let choice = usize::try_from(row.index())
                    .ok()
                    .and_then(|i| popover.imp().inputs.borrow().get(i).cloned().flatten());
                if let Some(choice) = choice {
                    popover.choose(choice);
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

    /// Seçilen parçacığın komutu ve Enter'ın da basılıp basılmayacağı.
    pub fn connect_chosen<F: Fn(&Self, String, bool) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "chosen",
            false,
            glib::closure_local!(move |popover: &Self, command: String, run: bool| f(
                popover, command, run
            )),
        )
    }

    fn choose(&self, (command, run): Choice) {
        self.popdown();
        self.emit_by_name::<()>("chosen", &[&command, &run]);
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
        let matches = |name: &str, command: &str| {
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || command.to_lowercase().contains(&query)
        };
        let library = service.get();
        let mut inputs: Vec<Option<Choice>> = Vec::new();
        let mine: Vec<_> = library
            .snippets()
            .into_iter()
            .filter(|s| matches(s.name(), s.command()))
            .collect();
        if !mine.is_empty() {
            self.append_section("Parçacıklarım", &mut inputs);
        }
        for snippet in &mine {
            self.append_item(
                snippet.name(),
                snippet.command(),
                snippet.runs(),
                &mut inputs,
            );
        }
        // Hazır parçacıklar: eklemeden doğrudan kullanılır; kütüphanede
        // aynı komut varsa yukarıda zaten görünür.
        for group in snippet_presets::GROUPS {
            let presets: Vec<_> = group
                .presets
                .iter()
                .filter(|p| !library.has_command(p.command) && matches(p.name, p.command))
                .collect();
            if presets.is_empty() {
                continue;
            }
            self.append_section(&format!("Hazır · {}", group.title), &mut inputs);
            for preset in presets {
                self.append_item(preset.name, preset.command, preset.run, &mut inputs);
            }
        }
        let any = inputs.iter().any(Option::is_some);
        imp.inputs.replace(inputs);
        if any {
            imp.stack.set_visible_child_name("list");
        } else {
            imp.empty_label.set_label("Eşleşen parçacık yok.");
            imp.stack.set_visible_child_name("empty");
        }
    }

    /// Bölüm başlığı (seçilemez satır).
    fn append_section(&self, title: &str, inputs: &mut Vec<Option<Choice>>) {
        let row = gtk::ListBoxRow::builder()
            .child(
                &gtk::Label::builder()
                    .label(title)
                    .xalign(0.0)
                    .css_classes(["snippet-pop-section"])
                    .build(),
            )
            .activatable(false)
            .selectable(false)
            .can_focus(false)
            .css_classes(["section-row"])
            .build();
        self.imp().list.append(&row);
        inputs.push(None);
    }

    fn append_item(&self, name: &str, command: &str, runs: bool, inputs: &mut Vec<Option<Choice>>) {
        let asks = !domain::snippet::variables(command).is_empty();
        let name = gtk::Label::builder()
            .label(name)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["snippet-pop-name"])
            .build();
        // Ne olacağı: Enter da basılır mı, yalnızca yazılır mı.
        let hint = gtk::Label::builder()
            .label(match (asks, runs) {
                (true, true) => "sorar · ↵ çalıştırır",
                (true, false) => "sorar · yazar",
                (false, true) => "↵ çalıştırır",
                (false, false) => "yalnızca yazar",
            })
            .css_classes(["snippet-pop-hint"])
            .build();
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.append(&name);
        top.append(&hint);
        let first_line = gtk::Label::builder()
            .label(command.lines().next().unwrap_or_default())
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["snippet-pop-command"])
            .build();
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.append(&top);
        text.append(&first_line);
        let row = gtk::ListBoxRow::builder()
            .child(&text)
            .tooltip_text(command)
            .build();
        // İlk seçilebilir satır Enter'ın seçeceği satırdır (tuvalde yeşil).
        if !inputs.iter().any(Option::is_some) {
            row.add_css_class("default-row");
        }
        self.imp().list.append(&row);
        inputs.push(Some((command.to_string(), runs)));
    }
}
