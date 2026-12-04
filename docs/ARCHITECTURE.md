# Mimari

Bu belge kodun nasıl bölündüğünü ve **yeni bir şeyin nereye yazılacağını**
anlatır. Kural ihlali gerektiren bir değişiklik önce bu belgeyi (ve gerekiyorsa
bir ADR'yi) güncellemelidir.

## Katmanlar

```
          ┌──────────────────────────────┐
          │  app  (GTK4 / libadwaita)    │  arayüz, olay bağlama
          └──────┬───────────┬───────────┘
                 │           │
        ┌────────▼───┐   ┌───▼────────┐
        │ ssh-config │   │   store    │    adaptörler: dosya okuma/yazma
        └────────┬───┘   └───┬────────┘
                 │           │
          ┌──────▼───────────▼───────────┐
          │           domain             │  saf model, IO yok
          └──────────────────────────────┘
```

Bağımlılıklar yalnızca **aşağı** doğrudur. `domain` hiçbir iç crate'e, GTK'ya
ya da dosya sistemine bağlı değildir. Hiçbir crate `app`e bağlı değildir.

| Crate | Sorumluluk | İçermez |
|---|---|---|
| `domain` | Doğrulanmış tipler (`HostAlias`, `Hostname`…), `SessionSpec` ve komut satırı üretimi, oturum durum makinesi, ayar modeli | IO, GTK, süreç başlatma |
| `ssh-config` | `~/.ssh/config` okuma (OpenSSH kurallarıyla); yalnızca okur | Yazma, ağ |
| `store` | Uygulamanın kendi dosyaları: güvenli dizin/dosya, atomik yazma, ayar kalıcılığı | Parola/anahtar saklama |
| `app` | Pencere, bileşenler, eylemler; olayları `domain`e iletip sonucu gösterir | İş kuralı |

## Temel kurallar

1. **Komut satırı tek yerde üretilir:** `domain::SessionSpec::command`. Başka
   hiçbir yerde argv birleştirilmez, kabuk (`sh -c`) kullanılmaz.
2. **Dışarıdan gelen metin önce doğrulanır.** Config, arama kutusu ve ayar
   dosyasından gelen değerler `domain` tiplerine dönüşmeden kullanılmaz.
3. **Uygulama dosyalarına yalnızca `store::secure_fs` ile erişilir.**
4. **Arayüz bileşenleri iş kuralı içermez.** "Sekme kapansın mı?",
   "yeniden bağlanılabilir mi?" gibi kararlar `domain`dedir
   (ör. `SessionState::closes_tab`), bileşen yalnızca sorar.
5. `unwrap()` üretim kodunda kullanılmaz (clippy uyarır). Gerçekten imkânsız
   durumlar için açıklamalı `expect("...")`.
6. Çıktı `tracing` ile verilir; `println!`/`eprintln!` yasak. Terminal içeriği,
   parola ya da anahtar asla günlüğe yazılmaz.

## Arayüz yapısı (`crates/app`)

```
src/
  main.rs            giriş, günlük, resource kaydı
  application.rs     adw::Application, kısayolların kaydı
  actions.rs         TÜM eylem adları ve kısayollar (tek kayıt)
  context.rs         açılışta bir kez hazırlanan bağlam
  settings_service.rs ayarların tek sahibi: get/update, `changed` sinyali, gecikmeli kayıt
  ui/
    window.rs        ana pencere davranışı
    preferences.rs   tercihler penceresi
    terminal_page.rs sekme içeriği: VTE + oturum durumu
    host_object.rs   HostEntry'yi liste modelinde taşıyan GObject
    palette.rs       terminal renkleri
resources/
  ui/window.ui       pencere DÜZENİ (GtkBuilder şablonu)
  ui/preferences.ui  tercihler penceresi düzeni
  style.css          görsel ayarlar (libadwaita otomatik yükler)
```

- Her bileşen bir GObject alt sınıfıdır ve kendi dosyasındadır. Düzen `.ui`
  şablonunda, davranış `.rs` dosyasındadır.
- Listeler `gio::ListStore` + `gtk::FilterListModel` ile çalışır; sıralama ve
  gruplama ileride modele eklenir, widget kodu değişmez.
- Bileşenler arası iletişim GObject sinyalleriyle yapılır
  (ör. `TerminalPage::connect_state_changed`).
- Ayarlar yalnızca `SettingsService` üzerinden okunur/değiştirilir. Ayar
  değiştiren bileşen (ör. tercihler) yalnızca `update()` çağırır; etkisini
  uygulamak, `changed` sinyalini dinleyen bileşenlerin işidir. Açılışta ayar
  dosyası okunamadıysa servis kalıcı olmayan kipte çalışır (dosya ezilmez).

## Yeni bir şey eklerken

| Ne ekliyorsun | Nereye |
|---|---|
| Yeni bir girdi türü (port yönlendirme kuralı, jump host…) | `domain` içinde doğrulanmış tip ve testleri |
| Yeni bir süreç/komut biçimi | `SessionSpec` varyantı ve `command()`; argv testi zorunlu |
| Kalıcı veri (favoriler, gruplar, snippet'ler) | Model: `domain`. Kalıcılık: `store` (yeni dosya ya da `Settings`e alan). `schema_version` kurallarına uy |
| Yeni ekran/bileşen | `app/src/ui/<ad>.rs` ve `resources/ui/<ad>.ui` |
| Yeni kısayol/eylem | `actions.rs` ve `Window::setup_actions` |
| Renk, boşluk, yazı tipi | `resources/style.css` |
| Mimari bir karar | `docs/adr/` altına yeni ADR |

## Kalıcı veri uyumluluğu

- Her alanın varsayılanı vardır; eksik alan hata değildir.
- Bilinmeyen alanlar yok sayılır.
- Dosyadaki `schema_version` uygulamanınkinden büyükse dosya **asla üzerine
  yazılmaz**.
- Hatalı dosya üzerine yazılmaz; kullanıcı uyarılır, varsayılanlarla devam edilir.

## Dosya konumları

| Yol | İçerik | Erişim |
|---|---|---|
| `~/.ssh/config` (+ `Include`) | Hostlar | Salt okunur |
| `~/.config/sshalperen/` (`0700`) | Uygulama verileri | `store::secure_fs` |
| `~/.config/sshalperen/settings.toml` (`0600`) | Ayarlar | `SettingsStore` |

## Test stratejisi

- `domain`, `ssh-config`, `store`: birim testler; güvenlikle ilgili her kural
  (doğrulama, argv, izinler) bir testle korunur.
- `app`: mantık içermediği için birim testi yoktur; davranış elle ve ileride
  arayüz testleriyle doğrulanır. Mantık gerekiyorsa `domain`e taşınır.
- Kalite kapısı yereldir: `make check` (biçim, `clippy -D warnings`, testler,
  `cargo audit`, `cargo deny`). Bkz. [DEVELOPMENT.md](DEVELOPMENT.md).
