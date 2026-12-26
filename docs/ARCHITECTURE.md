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
| `domain` | Doğrulanmış tipler (`HostAlias`, `Hostname`…), `SessionSpec` ve komut satırı üretimi, oturum durum makinesi, ayar modeli, SFTP paket kodlaması | IO, GTK, süreç başlatma |
| `ssh-config` | `~/.ssh/config` okuma (OpenSSH kurallarıyla); yalnızca okur | Yazma, ağ |
| `store` | Uygulamanın kendi dosyaları: güvenli dizin/dosya, atomik yazma, ayar kalıcılığı | Parola/anahtar saklama |
| `app` | Pencere, bileşenler, eylemler; olayları `domain`e iletip sonucu gösterir | İş kuralı |

## Temel kurallar

1. **Komut satırı yalnızca `domain`de üretilir:** oturumlar
   `domain::SessionSpec` (`command`, `probe_command`, `resolve_command`,
   `sftp_command`, `remote_command`),
   anahtar işleri `domain::keygen`. Başka hiçbir yerde argv birleştirilmez,
   kabuk (`sh -c`) kullanılmaz.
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
  main.rs              giriş, günlük, resource kaydı, uygulama kimliği; askpass kipine yönlendirme
  askpass_helper.rs    SSH_ASKPASS yardımcısı: soruyu uygulamaya iletir ya da terminalde sorar (ADR 0008)
  ai_bridge.rs         `sshalperen mcp`: yapay zekâ aracının başlattığı MCP köprüsü; isteği uygulamaya iletir (ADR 0029)
  application.rs       adw::Application, kısayolların kaydı
  actions.rs           TÜM eylem adları ve kısayollar (tek kayıt)
  context.rs           açılışta bir kez hazırlanan bağlam
  model/               birden fazla ekranın paylaştığı durum (widget yok)
    persisted.rs         kalıcı belge çekirdeği: güncel değer, gecikmeli kayıt, kalıcı olmayan kip
    signals.rs           belge servislerinin ortak sinyalleri/yöntemleri (makro)
    settings_service.rs  ayarların tek sahibi (settings.toml)
    library_service.rs   host kütüphanesinin tek sahibi (hosts.toml: favori, grup, etiket, kayıtlı hostlar)
    snippet_service.rs   komut parçacıklarının tek sahibi (snippets.toml; ADR 0015)
    sessions_service.rs  kapanışta açık oturumların tek sahibi (sessions.toml; ADR 0016)
    reach_service.rs     kartlardaki erişilebilirlik: SSH portuna yalnızca TCP bağlantısı (ADR 0014)
    hosts_service.rs     host listesinin tek sahibi: ListStore + reload
    host_object.rs       HostEntry'yi liste modelinde taşıyan GObject
    session_request.rs   SessionSpec'i sinyallerle taşıyan sarmalayıcı
    os_probe.rs          sunucu işletim sistemini algılayan etkileşimsiz ssh (ADR 0006)
    vault_service.rs     şifreli kasanın tek sahibi: kilit aç/kilitle, değişiklik (ADR 0007)
    askpass.rs           askpass soketi: kasadaki parolayı doğru soruya verir (ADR 0008)
    ai_service.rs        yapay zekâ erişimi: soket, süreli izinler, çalışan istekler, işlem kaydı (ADR 0029)
    ai_transfer.rs       onaylanan dosya aktarımı: yerel yol denetimi, SFTP ile gönder/al (ADR 0029 eki)
    ai_exec.rs           onaylanan komut: ssh süreci, süre sınırı, durdurma, sınırlı çıktı (ADR 0029)
    ssh_keys.rs          ssh-keygen ile anahtar üretme/okuma (Anahtarlık)
    sftp.rs              SFTP v3 istemcisi: `ssh -s sftp` sürecinin borularında (ADR 0011)
    files.rs             yerel (gio) ve uzak (SFTP) dosya işlemleri tek arayüzde; aktarımlar
    key_install.rs       "Sunucuya yükle…": genel anahtarı SFTP ile authorized_keys sonuna ekler (ADR 0020)
    local_edit.rs        SFTP'de "Yerelde aç ve düzenle": geçici kopya, izleme, geri yazma (ADR 0019)
    updates.rs           sürüm denetimi, indirme, imza doğrulama, kurulum (ADR 0012)
  devtools.rs          yalnızca geliştirme sürümü: ekran görüntüsü (make screenshot)
  perf.rs              yalnızca geliştirme sürümü: 1000 sahte hostla performans senaryosu (make perf)
  ui/                  widget'lar; her biri GObject alt sınıfı
    window.rs            sekmeler, oturumlar, eylemler, bildirimler
    window/ai.rs         pencerenin yapay zekâ kısmı: onay penceresi, çalıştırma (ADR 0029)
    ai_banner.rs         "yapay zekâ çalışıyor / süreli izin" şeridi, Durdur
    ai_hosts.rs          yapay zekâya açılan hostların seçimi
    home.rs              sabit "Hostlar" sekmesi: görünümler (tümü/favoriler/etiketler), gruplar, hostlar, arama
    host_card.rs         ızgaradaki host kutucuğu; kart ve kenar çubuğu eylem adları
    group_card.rs        "Tüm hostlar"daki grup kutucuğu (tıklayınca gruba girilir)
    host_grid.rs         kart ızgarası: yalnızca görünen satırları kuran sanal liste (RowsView), seçim kipi
    batched.rs           uzun listeleri kaydırdıkça parça parça kuran yardımcı (SFTP yer seçimi)
    host_editor.rs       host ekleme/düzenleme paneli, sağdan açılır (parola, anahtar seçimi, uygulamaya aktar)
    keychain_page.rs     Anahtarlık ekranı: kasadaki anahtarlar
    key_card.rs          Anahtarlıktaki anahtar kutucuğu
    key_editor.rs        anahtar üretme/içe aktarma/düzenleme paneli, sağdan açılır
    vault_ui.rs          kasa oluştur / kilidi aç / ana parolayı değiştir pencereleri
    dialogs.rs           ortak soru pencereleri (ad sor, onay al)
    session_group.rs     oturum sekmesi: bölünmüş ekran (iç içe Paned'ler; ADR 0009)
    sftp_page.rs         sabit "SFTP" sekmesi: iki dosya paneli, aktarım listesi (ADR 0011)
    file_pane.rs         SFTP'deki tek panel: yer seçimi, yol çubuğu, dosya listesi
    terminal_page.rs     tek oturum: VTE + oturum durumu
    snippets_popover.rs  başlıktaki parçacık menüsü: ara, tıkla, terminale yaz (ADR 0015)
    snippets_page.rs     parçacık sayfası (kenar çubuğu): ekle, düzenle, sil
    preferences.rs       tercihler penceresi
    palette.rs           terminal renkleri
resources/
  ui/<ad>.ui           her widget'ın DÜZENİ (GtkBuilder şablonu)
  style.css            görsel ayarlar (libadwaita otomatik yükler)
  icons/               işletim sistemi simgeleri (Font Awesome, Simple Icons; THIRD_PARTY_NOTICES.md)
data/                  (depo kökünde) .desktop dosyası ve uygulama simgesi: make install / make deb
```

### Ekran düzeni

```
┌ [🖥] [web-1 ×] [db ×]  ← sekmeler           [+] [☰] [_][□][×] ┐
├─────────────┬─────────────────────────────────────────────────┤
│ Tüm hostlar │ 🔍 arama                       [+ Yeni host ▾]  │ ← HomePage
│ Favoriler   │ Gruplar:  [📁 Üretim] [📁 Ev]                   │   (sabit sekme)
│ ETİKETLER   │ Hostlar:  [kart] [kart] [kart]  (tümü)          │
│ # prod      │                                                 │
└─────────────┴─────────────────────────────────────────────────┘
```

- İlk iki sekme (Hostlar, SFTP) sabittir (pinned) ve kapatılamaz; oturumlar yanında açılır.
- **Uzun listeler**: yüzlerce öğe tek seferde kurulmaz. Host ızgarası sanal
  (`host_grid.rs`), diğer listeler `batched.rs` ile parça parça kurulur.
  `make perf` 1000 hostla ana döngünün tıkanmadığını denetler.
- **Yeni bölüm** (port yönlendirme…): `home.ui`de
  `section_list`e satır, `content_stack`e sayfa; sayfa kendi `ui/<ad>.rs`
  dosyasında. Boş yer tutucu bölüm eklenmez; bölüm, özelliğiyle birlikte gelir.
- Bağımlılık yönü: `ui` → `model` → (`domain`, `store`, `ssh-config`).
  `model` widget bilmez.
- Listeler `gio::ListStore` + `gtk::FilterListModel` ile çalışır; ızgara
  kartları yeniden kullanır (binlerce host için uygun).
- Bileşenler arası iletişim GObject sinyalleriyle yapılır
  (ör. `HomePage::connect_session_requested`, `TerminalPage::connect_state_changed`).
  Bir sayfa oturum açmaz; isteği pencereye bildirir.
- Ayarlar yalnızca `SettingsService` üzerinden okunur/değiştirilir. Ayar
  değiştiren bileşen (ör. tercihler) yalnızca `update()` çağırır; etkisini
  uygulamak, `changed` sinyalini dinleyen bileşenlerin işidir. Açılışta ayar
  dosyası okunamadıysa servis kalıcı olmayan kipte çalışır (dosya ezilmez).

## Yeni bir şey eklerken

| Ne ekliyorsun | Nereye |
|---|---|
| Yeni bir girdi türü (port yönlendirme kuralı, jump host…) | `domain` içinde doğrulanmış tip ve testleri |
| Yeni bir süreç/komut biçimi | `SessionSpec` varyantı ve `command()`; argv testi zorunlu |
| Kalıcı veri (snippet'ler, port kuralları…) | Model: `domain`. `store`da `Versioned` uygulaması (dosya adı, sürüm). `app/src/model/` içinde `document_service_methods!` ile servis. Örnek: `HostLibrary` → `LibraryStore` → `LibraryService` |
| Yeni ekran/bileşen | `app/src/ui/<ad>.rs` ve `resources/ui/<ad>.ui` |
| Birden fazla ekranın paylaştığı durum | `app/src/model/` içinde servis/GObject |
| Yeni ana bölüm | Yukarıdaki "Ekran düzeni" notu |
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
| `~/.config/sshalperen/hosts.toml` (`0600`) | Gruplar; config hostlarının favori/grup/etiketleri (host adına bağlı); uygulamada kayıtlı hostlar (ADR 0005); gizlenen (aktarılmış) config hostları | `LibraryStore` |
| `~/.config/sshalperen/vault.bin` (`0600`) | Şifreli kasa: parolalar, SSH anahtarları (ADR 0007) | `store::vault` |
| `$XDG_RUNTIME_DIR/sshalperen/<pid>/` (`0700`, bellekte) | Paylaşım soketleri, askpass soketi, geçici anahtarlar, indirilen güncellemeler; kapanışta silinir | `store::runtime` |
| `$XDG_RUNTIME_DIR/sshalperen/ai.sock` | Yapay zekâ köprüsünün soketi; yalnızca özellik açıkken (geliştirme sürümünde `ai-devel.sock`; ADR 0029) | `model::ai_service` |
| `~/.local/share/sshalperen/oturum-kayitlari/` (`0700`) | Oturum kayıtları (ADR 0024), günlük yapay zekâ işlem kaydı (ADR 0029) | `store::session_logs` |
| `~/.local/bin/sshalperen` | Kullanıcı kurulumunda program; güncellemede atomik değiştirilir (ADR 0012) | `store::install` |

## Test stratejisi

- `domain`, `ssh-config`, `store`: birim testler; güvenlikle ilgili her kural
  (doğrulama, argv, izinler) bir testle korunur.
- `app`: mantık içermediği için birim testi yoktur; davranış elle ve ileride
  arayüz testleriyle doğrulanır. Mantık gerekiyorsa `domain`e taşınır.
- Kalite kapısı yereldir: `make check` (biçim, `clippy -D warnings`, testler,
  `cargo audit`, `cargo deny`). Bkz. [DEVELOPMENT.md](DEVELOPMENT.md).
