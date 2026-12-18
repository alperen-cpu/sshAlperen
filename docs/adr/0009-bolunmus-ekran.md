# ADR 0009: Bölünmüş ekran, sekme içinde iç içe `Paned`lerle

- Durum: Kabul edildi
- Tarih: 2026-12-08
- İlgili: ADR 0002 (GTK4/libadwaita/VTE).

## Bağlam
Termius gibi bir sekmede birden çok oturumu yan yana ya da alt alta görmek
isteniyor. Sekmeler `AdwTabView`dadır; her sekme şimdiye kadar tek bir
`TerminalPage`ti ve pencere bunu varsayıyordu (sekme başlığı, kapatma onayı,
durum işareti).

## Karar
- Oturum sekmesinin içeriği `SessionGroup`tur (`ui/session_group.rs`): kökü
  tek bir `TerminalPage` ya da iki çocuklu bir `gtk::Paned` olan bir ağaç.
  Bölme, odaktaki oturumun yerine onu ve yeni oturumu taşıyan bir `Paned`
  koyar; kapatma, `Paned`in yerine kalan çocuğu koyar. Hazır bir "döşeme"
  kütüphanesi kullanılmaz; GTK'nın `Paned`i yeterli.
- Her bölme bağımsız bir oturumdur: kendi `ssh` süreci, askpass kaydı ve
  geçici anahtar dosyası vardır (ADR 0008). Bölme kapanınca (sayfa yok
  edilince) bunlar tek oturumdaki gibi temizlenir.
- "Sağa/alta böl" odaktaki oturumun tanımını (`SessionSpec`) yeni bölmede
  yeniden açar; "Yan bölmede bağlan" (host kartı) bir hostu en son seçilen
  oturum sekmesinde açar, yoksa yeni sekmede.
- **Sürükle-bırak:** bir oturum sekmesi başlığından tutulup içerik alanına
  sürüklenince, imlecin altındaki bölmenin en yakın kenarı (sol/sağ/üst/alt)
  yarı saydam bir kutuyla önizlenir; bırakınca o sekmenin bütün bölmeleri
  oraya taşınır ve boşalan sekme kapanır. Süreçler yeniden başlamaz:
  `TerminalPage`ler yalnızca widget ağacında yer değiştirir.
  - libadwaita sürükleme başlayınca sekmeyi görünümden ayırır ve sayfaların
    hedef olmasını kapatır (`is-transferring-page`); bu yüzden bırakma hedefi
    `AdwTabView`i saran `tabs_overlay`dadır ve görünümün kendi hedefinden
    önce (capture) çalışır. Seçili sekme oturum değilse (Hostlar) hedef
    reddeder; libadwaita sekmeyi her zamanki gibi yerine koyar.
  - Sekme bar dışında bir yere bırakılınca libadwaita `create-window` ister
    (karşılanmazsa kritik uyarı verir). Çok pencere yok: sekme görünmeyen
    bir "park" `AdwTabView`ine alınır; boşsa kapatılır, değilse pencerenin
    sonuna geri taşınır.
  - Odak takibi `TerminalPage`dedir (grubu her seferinde ağaçta bulur), çünkü
    bölme gruplar arasında taşınabilir.
- **Bölmeyi geri ayırma / taşıma:** ekran bölünmüşken her bölmenin üstünde
  ince bir başlık şeridi vardır (terminal fare sürüklemesini metin seçmek için
  kullandığından tutamak gerekir). Şerit sürüklenince içerik `TerminalPage`
  nesnesidir: sekme çubuğuna bırakılırsa bölme kendi sekmesine geçer, başka
  bir bölmenin kenarına bırakılırsa oraya taşınır (aynı önizleme). Şeritteki
  düğmeler ve "Bölmeyi ayrı sekmeye al" menüsü aynı işi sürüklemeden yapar.
  Bölme ağaçtan çıkarılmadan önce odak bırakılır (`Paned` uyarısı).
- Odak, sekme başlığı ("web-1 +2"), simge ve durum işareti odaktaki
  oturumdan gelir. Ctrl+Shift+W önce bölmeyi, son bölmede sekmeyi kapatır;
  bağlantı açıksa sorar.
- Bölme, kullanıcı tutamacı sürükleyene kadar ortada tutulur.

## Sonuçlar
- Pencere oturumları `SessionGroup::pages` üzerinden dolaşır; tek oturumlu
  sekme, tek bölmeli bir gruptur (ayrı yol yok).
- Bölme düzeni kaydedilmez; uygulama yeniden açılınca sekmeler gibi o da
  gelmez.
- Bölmeler arasında klavyeyle gezinme yok (tıklamak odaklar); ileride
  eklenebilir.

## Ek (2026-12-18): klavyeyle gezinme
Alt+←/→/↑/↓ odağı o yöndeki bölmeye taşır (Terminator/Tilix gibi). Hangi
bölmenin seçileceği saf geometridir (`domain::layout::neighbor`: yön
ekseninde en yakın, eşitse örtüşen, o da eşitse merkezi yakın). Sekmede tek
bölme varken eylem kapalıdır; tuşlar terminale gider.
