//! Yalnızca geliştirme sürümünde çalışan yardımcılar.
//!
//! `SSHALPEREN_SCREENSHOT=<yol.png>`: pencere çizildikten kısa süre sonra
//! görüntüsünü PNG olarak kaydeder ve uygulamayı kapatır. Arayüz
//! değişikliklerini ekran başında olmadan görmek için (`make screenshot`).
//! Pencere içeriğini GTK'nın kendi çiziminden alır; ekranın geri kalanını
//! görmez. `SSHALPEREN_SCREENSHOT_ACTIONS=local-tab,edit-host=s:1`: görüntüden
//! önce bu pencere eylemlerini sırayla çalıştırır (`=` sonrası metin parametre;
//! `home.` önekli olanlar ana ekranın eylemleridir; `sftp-tab` SFTP sekmesine geçer, `sftp-demo=…` ve `dialog-demo=…` örnek durum; `update-banner=available` örnek
//! güncelleme şeridini gösterir; `nav=6` kenar çubuğunda o satırı seçer;
//! `activate=group-tile:0` o CSS sınıfındaki n. bileşeni etkinleştirir (menü
//! düğmesinde menüyü açar; açık menüler görüntüye çizilir);
//! `type=metin` arama kutusuna yazar; `find-text=metin` odaktaki bölmede
//! "Terminalde bul" (önce `delay=` ile çıktıyı bekle); `tab-title=ad` odaktaki
//! bölmeye ad verir; `snippet-presets` hazır
//! parçacıklar penceresi; `toast=restore` örnek bildirim gösterir;
//! `vault-demo` geçici ev dizininde boş bir kasa açar; `delay=ms` kalan
//! eylemleri o kadar bekletir; `keychain-search=metin` anahtarlıkta arar;
//! `sync-intro=adım` eşitleme tanıtımını gösterir;
//! `key-editor=generate` anahtar panelini
//! örnek doldurup kaydeder; `terminal-demo=exited` terminal durum ekranı; `late:home.new-group`
//! gibi önekli ana ekran eylemi pencere çizildikten sonra çalışır).
//!
//! `SSHALPEREN_SMOKE=1` (duman testi): normal akışta açılmayan bileşenlerin
//! şablonlarını bir kez yükler ki şablon/kod uyuşmazlığı yakalansın.

use std::time::Duration;

use gtk::prelude::*;
use gtk::{glib, graphene};

/// Ekran görüntüsü istendi mi (yalnızca geliştirme sürümünde)?
pub fn screenshot_requested() -> bool {
    crate::DEVEL && std::env::var_os("SSHALPEREN_SCREENSHOT").is_some()
}

/// Test kiplerinden biri mi (duman, ekran görüntüsü, performans)? Bunlarda
/// sahte hostlar vardır; uygulama ağa çıkmasın (ör. erişilebilirlik yoklaması).
pub fn test_mode() -> bool {
    crate::DEVEL
        && [
            "SSHALPEREN_SMOKE",
            "SSHALPEREN_SCREENSHOT",
            "SSHALPEREN_PERF",
        ]
        .iter()
        .any(|v| std::env::var_os(v).is_some())
}

/// Ortam değişkeni verilmişse ekran görüntüsünü planlar.
pub fn schedule_screenshot(window: &impl IsA<gtk::Window>) {
    let Some(path) = std::env::var_os("SSHALPEREN_SCREENSHOT") else {
        return;
    };
    let window = window.as_ref().clone();
    // `SSHALPEREN_SCREENSHOT_SIZE=1280x800`: tasarım tuvaliyle aynı boyutta karşılaştırmak için.
    if let Some((w, h)) = std::env::var("SSHALPEREN_SCREENSHOT_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
    {
        window.set_default_size(w, h);
    }
    // `SSHALPEREN_SCREENSHOT_WAIT=6000`: yavaş işlerden (kasa açma, diyalog) sonra çekmek için.
    let wait = std::env::var("SSHALPEREN_SCREENSHOT_WAIT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2000);
    let actions = std::env::var("SSHALPEREN_SCREENSHOT_ACTIONS").unwrap_or_default();
    // Ana ekran eylemleri (`home.`) ilk kareden önce: arka planda açılan
    // pencereye bileşik sunucu yeni kare göndermeyebilir, sonradan yapılan
    // değişiklik çizilmez. Diyalog açmazlar, pencerenin çizilmesini beklemezler.
    let (early, late): (Vec<&str>, Vec<&str>) = actions
        .split(',')
        .map(str::trim)
        .partition(|a| a.starts_with("home."));
    // `late:home.x`: diyalog açan ana ekran eylemi; pencere çizildikten sonra.
    let late: Vec<&str> = late
        .into_iter()
        .map(|a| a.strip_prefix("late:").unwrap_or(a))
        .collect();
    // Ana ekranın ilk kurulumu da aynı öncelikte sırada; ondan sonra çalışır.
    let early = early.join(",");
    let target = window.downgrade();
    glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
        if let Some(window) = target.upgrade() {
            run_actions(&window, &early);
        }
        glib::ControlFlow::Break
    });
    let actions = late.join(",");
    // Eylemler pencere çizildikten sonra çalışsın (diyaloglar ancak o zaman açılır).
    glib::timeout_add_local_once(
        Duration::from_millis(600),
        glib::clone!(
            #[weak]
            window,
            move || {
                // Arka planda açılan pencerede kare saati ilerlemeyebilir:
                // eylemin açtığı kayan panel yarı yolda kalmasın.
                if !actions.is_empty()
                    && let Some(settings) = gtk::Settings::default()
                {
                    settings.set_gtk_enable_animations(false);
                }
                run_actions(&window, &actions);
            }
        ),
    );
    // Yerleşim, açılış animasyonları ve ilk çizim bitsin.
    // Çizim bazen henüz hazır olmaz (boş düğüm): kısa aralıklarla birkaç kez denenir.
    let tries = std::cell::Cell::new(0_u32);
    glib::timeout_add_local_full(
        Duration::from_millis(wait),
        glib::Priority::DEFAULT,
        move || {
            tries.set(tries.get() + 1);
            let texture = render(&window);
            if texture.is_none() && tries.get() < 10 {
                return glib::ControlFlow::Continue;
            }
            match texture {
                Some(texture) => match texture.save_to_png(&path) {
                    Ok(()) => tracing::info!("ekran görüntüsü kaydedildi: {}", path.display()),
                    Err(e) => tracing::warn!("ekran görüntüsü kaydedilemedi: {e}"),
                },
                None => tracing::warn!("ekran görüntüsü alınamadı"),
            }
            if let Some(app) = window.application() {
                app.quit();
            }
            glib::ControlFlow::Break
        },
    );
}

/// Duman testinde, kasa kilitliyken açılamayan bileşenlerin şablonlarını yükler.
pub fn load_hidden_templates() {
    if crate::DEVEL && std::env::var_os("SSHALPEREN_SMOKE").is_some() {
        crate::ui::load_hidden_templates();
    }
}

fn run_actions(window: &gtk::Window, actions: &str) {
    let mut rest = actions.split(',').map(str::trim).filter(|a| !a.is_empty());
    while let Some(action) = rest.next() {
        // `delay=ms`: kalan eylemler bu kadar sonra çalışır (ör. kasa açılsın).
        if let Some(ms) = action.strip_prefix("delay=") {
            let ms = ms.parse().unwrap_or(1000);
            let remaining = rest.collect::<Vec<_>>().join(",");
            glib::timeout_add_local_once(
                Duration::from_millis(ms),
                glib::clone!(
                    #[weak]
                    window,
                    move || run_actions(&window, &remaining)
                ),
            );
            return;
        }
        // `ad=değer`: metin parametreli eylem (ör. `edit-host=s:1`).
        let (action, param) = match action.split_once('=') {
            Some((a, p)) => (a, Some(p.to_variant())),
            None => (action, None),
        };
        // `sftp-tab`: eylem değil; SFTP sekmesine geçer (görüntü için).
        // `activate=sınıf[:n]`: o sınıftaki n. bileşen etkinleştirilir
        // (kartlarda `activated` sinyali, düğmelerde tıklama).
        if action == "activate" {
            let spec = param.as_ref().and_then(|p| p.str()).unwrap_or("");
            let (class, index) = spec.split_once(':').unwrap_or((spec, "0"));
            let index = index.parse::<usize>().unwrap_or(0);
            let mut found = Vec::new();
            find_all(window.upcast_ref(), class, &mut found);
            if let Some(widget) = found.get(index) {
                let has_activated =
                    glib::subclass::SignalId::lookup("activated", widget.type_()).is_some();
                if has_activated {
                    widget.emit_by_name::<()>("activated", &[]);
                } else if let Some(child) = widget
                    .parent()
                    .and_then(|p| p.downcast::<gtk::FlowBoxChild>().ok())
                {
                    // Izgaradaki kart (ör. anahtar kartı): ızgaranın etkinleştirmesi.
                    child.emit_activate();
                } else if let Some(button) = widget.downcast_ref::<gtk::MenuButton>() {
                    button.popup();
                } else {
                    widget.activate();
                }
            }
            continue;
        }
        // `snippet-presets`: Parçacıklar sayfasının hazır parçacıklar penceresi
        // (eylem sayfadadır; sayfanın listesinden yukarı doğru aranır).
        if action == "snippet-presets" {
            if let Some(list) = find_widget(window.upcast_ref(), "snippet-list") {
                let _ = list.activate_action("snippets.presets", None);
            }
            continue;
        }
        // `band=x0:y0:x1:y1`: hostlar ızgarasında seçim çerçevesi (görüntü için).
        if action == "band" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.show_sample_band(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `tab-title=ad`: odaktaki bölmeye ad verir (görüntü için).
        if action == "tab-title" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.show_sample_tab_title(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `find-text=metin`: odaktaki bölmede "Terminalde bul" (görüntü için).
        if action == "find-text" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.show_sample_find(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `toast=tür`: örnek bildirim (görüntü için).
        if action == "toast" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.show_sample_toast(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `type=metin`: açık diyalogda odaktaki, yoksa Hostlar ekranının
        // arama kutusuna yazar.
        if action == "type" {
            let text = param.as_ref().and_then(|p| p.str()).unwrap_or("");
            let focused = gtk::prelude::GtkWindowExt::focus(window).and_then(|w| {
                w.ancestor(gtk::SearchEntry::static_type())
                    .and_downcast::<gtk::SearchEntry>()
            });
            if let Some(entry) = focused.or_else(|| {
                find_widget(window.upcast_ref(), "search-field").and_downcast::<gtk::SearchEntry>()
            }) {
                entry.set_text(text);
            }
            continue;
        }
        // `nav=N`: kenar çubuğunun N. satırı seçilir (görüntü için).
        if action == "nav" {
            let index = param
                .as_ref()
                .and_then(|p| p.str())
                .and_then(|p| p.parse::<i32>().ok())
                .unwrap_or(0);
            if let Some(list) = find_widget(window.upcast_ref(), "nav-list")
                .and_then(|w| w.downcast::<gtk::ListBox>().ok())
                && let Some(row) = list.row_at_index(index)
            {
                list.select_row(Some(&row));
                row.activate();
            }
            continue;
        }
        // `update-banner=durum`: örnek güncelleme şeridi (görüntü için).
        if action == "update-banner" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.show_sample_update(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `vault-demo`: geçici ev dizininde boş, açık bir kasa (görüntü için).
        if action == "vault-demo" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.open_sample_vault();
            }
            continue;
        }
        // `sync-intro=adım`: eşitleme tanıtımı o adımda (görüntü için).
        if action == "sync-intro" {
            let step = param
                .as_ref()
                .and_then(|p| p.str())
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let intro = crate::ui::sync_intro::SyncIntro::new(12, |_| {});
            intro.show_sample_step(step);
            adw::prelude::AdwDialogExt::present(&intro, Some(window));
            continue;
        }
        // `keychain-search=metin`: anahtarlıkta arama (görüntü için).
        if action == "keychain-search" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.home_page()
                    .show_sample_key_search(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `key-editor=generate|paste`: anahtar paneli örneği (görüntü için).
        if action == "key-editor" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.home_page()
                    .show_sample_key_editor(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `terminal-demo=connecting|exited|hostkey`: terminal durum ekranı.
        if action == "terminal-demo" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.show_sample_terminal(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `dialog-demo=unlock|create|change|delete|hostkey|passphrase|prompt|install|ai|ai-root|ai-file|ai-prefs`.
        if action == "dialog-demo" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.show_sample_dialog(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        // `sftp-demo=menu|drop|transfers|error|conflict|permissions|filter:metin`: SFTP'de sağ tık menüsü,
        // bırakma hedefi ya da sol panelde süzgeç.
        if action == "sftp-demo" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.show_sample_sftp(param.as_ref().and_then(|p| p.str()).unwrap_or(""));
            }
            continue;
        }
        if action == "sftp-tab" {
            if let Some(win) = window.downcast_ref::<crate::ui::Window>() {
                win.select_sftp_tab();
            }
            continue;
        }
        // `home.` ile başlayan eylemler ana ekranındır (ör. `home.select-all`).
        let result = match (
            action.strip_prefix("home."),
            window.downcast_ref::<crate::ui::Window>(),
        ) {
            (Some(_), Some(win)) => win.home_page().activate_action(action, param.as_ref()),
            _ => window.activate_action(&format!("win.{action}"), param.as_ref()),
        };
        if let Err(e) = result {
            tracing::warn!("eylem çalıştırılamadı: {action}: {e}");
        }
    }
}

fn render(window: &gtk::Window) -> Option<gtk::gdk::Texture> {
    let (w, h) = (window.width(), window.height());
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
    // Açık menüler ayrı yüzeydedir; konumlarına göre üstüne çizilir.
    let (wx, wy) = window.surface_transform();
    let mut popovers = Vec::new();
    find_popovers(window.upcast_ref(), &mut popovers);
    for popover in popovers {
        let Some(popup) = popover
            .surface()
            .and_then(|s| s.downcast::<gtk::gdk::Popup>().ok())
        else {
            continue;
        };
        let (sx, sy) = popover.surface_transform();
        let x = f64::from(popup.position_x()) + sx - wx;
        let y = f64::from(popup.position_y()) + sy - wy;
        snapshot.save();
        snapshot.translate(&graphene::Point::new(x as f32, y as f32));
        gtk::WidgetPaintable::new(Some(&popover)).snapshot(
            &snapshot,
            f64::from(popover.width()),
            f64::from(popover.height()),
        );
        snapshot.restore();
    }
    let node = snapshot.to_node()?;
    let renderer = window.renderer()?;
    let bounds = graphene::Rect::new(0.0, 0.0, w as f32, h as f32);
    Some(renderer.render_texture(&node, Some(&bounds)))
}

/// Görünür açılır pencereler (menüler), ağaçtaki sırayla.
fn find_popovers(root: &gtk::Widget, out: &mut Vec<gtk::Popover>) {
    if let Some(p) = root.downcast_ref::<gtk::Popover>()
        && p.is_mapped()
    {
        out.push(p.clone());
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        find_popovers(&c, out);
        child = c.next_sibling();
    }
}

/// Bu CSS sınıfını taşıyan ilk alt bileşen (derinlik öncelikli).
fn find_widget(root: &gtk::Widget, class: &str) -> Option<gtk::Widget> {
    if root.has_css_class(class) {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        if let Some(found) = find_widget(&c, class) {
            return Some(found);
        }
        child = c.next_sibling();
    }
    None
}

/// Bu CSS sınıfını taşıyan tüm görünür alt bileşenler, sırayla.
fn find_all(root: &gtk::Widget, class: &str, out: &mut Vec<gtk::Widget>) {
    if root.has_css_class(class) && root.is_mapped() {
        out.push(root.clone());
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        find_all(&c, class, out);
        child = c.next_sibling();
    }
}
