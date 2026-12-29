# Yol haritası

Her faz, bir öncekinin altyapısı oturduktan sonra başlar. Bir fazda yapılmayan
iş "ileride" diye koda yarım bırakılmaz; buraya yazılır.

## Faz 1: Çekirdek ve altyapı ✅

- [x] Katmanlı workspace: `domain` / `ssh-config` / `store` / `app`
- [x] Doğrulanmış tipler ve tek noktadan komut satırı üretimi
- [x] Oturum durum makinesi; koparsa Enter ya da Ctrl+Shift+R ile yeniden bağlanma
- [x] Güvenli dosya katmanı (0700/0600, atomik yazma, sahiplik denetimi)
- [x] Sürümlü ayar dosyası (`settings.toml`)
- [x] GTK şablonları, CSS, eylem kaydı, liste modeli
- [x] Lint kuralları, cargo-audit, cargo-deny
- [x] Yerel geliştirme altyapısı: `make`, bacon, VS Code ayarları, ayrı geliştirme sürümü
- [x] Mimari, güvenlik, ADR belgeleri

## Faz 2: Günlük kullanım

- [x] Ayarlar penceresi (yazı tipi, tema, kaydırma geçmişi; anında uygulanır)
- [x] Yerleşim iskeleti: sabit "Hostlar" sekmesi, bölüm menüsü, host kartları
- [x] Kısayol yardım penceresi (ana menü › Klavye kısayolları; `actions::SHORTCUTS`ten)
- [x] Favoriler ve gruplar (hosts.toml, alias'a bağlı; kart menüsü ve sağ tık)
- [x] Arayüz duman testi (`make smoke`, `make check` içinde)
- [x] Grup yeniden adlandırma ve silme; boş grup oluşturma
- [x] Etiketler (host başına birden çok; kenar çubuğunda süzgeç, yeniden adlandırma/kaldırma)
- [x] Arayüzden host ekleme/düzenleme/silme (hosts.toml; ADR 0005). Config hostlarında yalnızca grup/etiket/favori
- [x] LockAlperen tasarım dili: palet, kenar çubuğu, kutucuklar; açık/koyu sistem temasını izler
- [x] Termius düzeni: gruplar "Tüm hostlar"da kutucuk, gruba girip çıkma; "Yeni host ▾" menüsünde yeni grup
- [x] Sürükle-bırak: host kartı → grup (taşı), Tüm hostlar/geri düğmesi (gruptan çıkar), Favoriler, etiket
- [x] Sekmeler Termius gibi sabit genişlikte, soldan
- [x] Kayıtlı hostlar için kimlik dosyası (-i) ve atlama sunucusu (-J)
- [x] Sunucu işletim sistemi simgesi: otomatik algılama, parolalı hostlarda da (bağlantı paylaşımı; ADR 0006)
- [x] Oturum: bağlantı kopunca "Yeniden bağlan" şeridi; açık bağlantıyı kapatırken onay; sekmede OS simgesi
- [x] Şifreli kasa (ana parola; Argon2id + XChaCha20-Poly1305; ADR 0007)
- [x] Host kartında parola ve anahtar; ssh'ye askpass köprüsüyle (ADR 0008)
- [x] Anahtarlık ekranı: Ed25519 üret, dosyadan/metinden içe aktar, genel anahtarı kopyala
- [x] Config hostunu uygulamaya aktarıp tamamen düzenleme (ADR 0005 eki)
- [x] Kasa yalnızca açılışta sorulur; bağlanırken yeniden sorulmaz (ADR 0007 eki)
- [x] Anahtar parolası: anahtarlıkta ve düzenleme panelinde (anahtar dosyası için de)
- [x] Hostlar en son bağlanılandan başlar (hosts.toml: `last_used`)
- [x] Hostlar ekranında ızgara/liste görünümü (ayar: `appearance.host_view`)
- [x] Terminal takılmaları: varsayılan çizici OpenGL (`gl`; ADR 0013)
- [x] Yüzlerce hostta donma: kart menüleri açılırken kurulur, yenilemeler birleşir (275 host: ~10 sn → ~0,15 sn)
- [x] Sanal kart ızgarası: yalnızca pencerede görünen satırlar kurulur, kaydırdıkça yeniden kullanılır (1000 hostta arama 487 → ~110 ms, ekranda ~30 kart). `GtkListView` ~200 satırı bağlı tuttuğu için kendi `RowsView`imiz
- [x] SFTP host seçme listesi yalnızca görünürken ve partilerle kurulur (her bağlanmada iki panelde 550 satır yeniden kuruluyordu)
- [x] Kartlar bir kademe küçüldü (simge kutusu 48 → 42 px, kart en az 196 → 176 px); etiketsiz kart da aynı yükseklikte
- [x] Açılışta Hostlar ekranı bir kez kurulur (önce yalnız kayıtlı hostlarla, sonra config ile iki kez kuruluyordu)
- [x] Performans testi: `make perf`, 1000 sahte hostla arama/kaydırma/görünüm/seçim/SFTP; adımda 300 ms'den uzun tıkanma = hata (`make check` içinde)
- [x] 5000+ host: düzenlemede tam doğrulama yerine hafif `normalized()`, toplu işlemler tek dizinle, grup sayımı/sorgu tek geçişte; `make perf HOSTS=5000` debug derlemede geçiyor (en uzun ~280 ms)
- [x] "Son kullanılanlar" görünümü (kenar çubuğu; en son bağlanılan 10 host)
- [x] Kartta erişilebilirlik noktası: SSH portuna yalnızca TCP bağlantısı, 10 dakikada bir; proxy arkasındakilere bakılmaz; tercihlerden kapatılır (ADR 0014)
- [x] Toplu işlem: seçim kipi; gruba taşı, etiket ekle, favori, sil (yalnızca kayıtlı hostlar)
- [x] Önceki oturumları geri açma: kapanışta hedefler kaydedilir, açılışta "Geri aç" (ADR 0016)
- [x] Anahtar parolası kasada yoksa pencerede sorulur ve "Kasaya kaydet" ile saklanır; düzenleme panelinde görünür (ADR 0008 eki)
- [x] `~/.ssh/config`teki `IdentityFile`/varsayılan anahtarların parolasını da öğrenme (`ssh -G` ile çözülen var olan dosyalar; ADR 0008 eki)
- [x] Host düzenleme Termius gibi sağdan açılan panel
- [x] İzinleri açık ya da Windows satır sonlu anahtar dosyası kendiliğinden çözülür: düzeltilmiş kopya geçici dosyayla verilir, uyarı/soru yok (ADR 0008 eki)
- [x] Windows satır sonlu (\r\n) anahtar: içe aktarırken düzeltilir
- [x] Bilinmeyen host anahtarı onayı pencerede, parmak izi kopyalanabilir (ADR 0008)
- [x] Terminalde seçilen metin panoya kopyalanır; bağlantı bitince "Çıktıyı kopyala"
- [x] Terminalde sağ tık panodakini yapıştırır
- [x] Kasa: otomatik kilitleme (isteğe bağlı ayar, ADR 0017), şifreli yedek (ADR 0018)
- [x] Kasa: yedekten geri yükleme (yedeğin parolasıyla doğrulanır, eski kasa `vault.bin.onceki`; ADR 0018 eki)
- [x] Anahtarı sunucuya yükleme (ssh-copy-id gibi; kabuksuz, SFTP ile — ADR 0020)
- [x] Kayıtlı hostu "terminalde de kullan" için config satırı olarak kopyalama (kart menüsü; uygulama config'e yazmaz, kullanıcı yapıştırır)
- [x] `~/.ssh/config` değişince listeyi kendiliğinden yenileme (yenile düğmesi kaldırıldı)
- [x] Bölünmüş ekran: sağa/alta böl, yan bölmede bağlan (ADR 0009)
- [x] Sekmeyi sürükleyip açık oturumun kenarına bırakarak bölme, önizlemeli
- [x] Bölmeyi sürükleyip ayrı sekme yapma ya da başka bölmenin kenarına taşıma
- [x] Kasa ana parolası isteğe bağlı GNOME Anahtarlığı'nda hatırlanır (ADR 0010)
- [x] Açılışta kasa anahtarlıktan açılırken bağlanılırsa oturum bekler (kasasız başlayıp "Permission denied" vermez)
- [x] "Ekranı böl" düğmesi kaldırıldı; bölme öğeleri ☰ › Terminal alt menüsünde
- [x] Bölmeler arasında klavyeyle gezinme (Alt+ok; ADR 0009 eki); bölme düzenini hatırlama (geri açmada; ADR 0016 eki)
- [x] Anahtar ekleme/düzenleme sağdan açılan panelde (açılır pencere yok)
- [x] İşletim sistemi algılama her zaman açık (tercihlerdeki anahtar kaldırıldı)
- [x] AlmaLinux, Rocky, Arch, Alpine için kendi simgeleri (Simple Icons)
- [x] Masaüstü dosyası ve simge; `make install`, `.deb` paketi
- [x] Sürüm denetimi ve tek tıkla güncelleme: GitHub Releases, imzalı dosyalar, `.deb` ya da `~/.local` kurulumu, yeniden başlatma (ADR 0012); `make publish`
- [x] Güncelleme: sürüm notları Markdown olarak (başlık, madde, kalın, kod; bağlantılar yalnızca metin, her şey kaçışlanır)
- [ ] Güncelleme: delta/arka planda indirme (bilerek ertelendi: paket ~birkaç MB, imza tüm dosyaya; sorulmadan indirmek bant genişliği harcar)

## Faz 3: Dosya ve ağ araçları

- [x] ControlMaster ile sekmeler arası bağlantı paylaşımı (tercihle, varsayılan kapalı; ADR 0023)
- [x] Çift panelli SFTP sekmesi (Hostlar'ın yanında): yerel ya da host, sürükle-bırak, dosya yöneticisinden bırakma, aktarım listesi, çakışma sorusu (ADR 0011)
- [x] SFTP: değiştirilme zamanı korunur (dosya ve klasör)
- [x] SFTP: dosyayı yerelde açıp düzenleme (kaydedince sunucuya yazılır, ADR 0019)
- [x] SFTP: sütuna göre sıralama (başlığa tıkla; yeniden tıklayınca ters; dizinler önce)
- [x] SFTP: terminal oturumuyla bağlantı paylaşımı (aynı tercih; ADR 0023)
- [x] Kayıtlı port yönlendirme kuralları (L/R/D): host panelinde, terminal oturumunda `-L/-R/-D` (ADR 0022)
- [x] Komut parçacıkları: başlıktaki menü (Ctrl+Shift+S), yönetim penceresi; kaçış dizisi içeremez (ADR 0015)
- [x] Hazır parçacıklar: sistem, ağ, Docker, Kubernetes, web sunucusu ve paket komutlarından seçip ekleme; değiştiren ya da yer tutuculu komutlar yalnızca yazılır; terminaldeki parçacık menüsünde eklemeden de listelenir (ADR 0015 eki)
- [x] Oturum kayıtları varsayılan açık (ayar şeması 2, geçişte açılır; ADR 0024 eki)
- [x] Hostları dışa/içe aktarma (JSON; parola ve anahtar hariç; doğrulama, tekrar eklememe, onay — ADR 0025)
- [x] Değişkenli parçacıklar: `{{hedef}}` seçilince sorulur, önizlemeli doldurulur; hazır komutlar değişkenli (ADR 0015 eki)
- [x] SFTP: klasörde süzme (Ctrl+F; ad içinde ya da `*.log` kalıbı, Türkçe harf duyarsız; klasör değişince temizlenir)
- [x] SFTP: İzinler… (chmod; kutular ↔ sekizlik, çoklu seçim; setuid/yapışkan bit korunur, bağlantılarda kapalı)
- [x] Kısayollar penceresinde sekme geçişleri (AdwTabView) ve SFTP paneli kısayolları da listelenir
- [x] Ana menü (☰) sadeleşti: terminal işleri "Terminal ▸" alt menüsünde; parçacıklar (kenar çubuğu) ve içe/dışa aktarma ("Yeni host ▾") burada tekrarlanmaz
- [x] Sürükleyerek seçim: hostlar ekranında boş alandan çerçeve çizilir, değen host ve grup kartları seçilir (Ctrl: seçime ekle; kenarda liste kayar; boş alana tıklama seçimi temizler). Gruplar da seçilebilir; toplu silme seçili grupları da siler (hostlar grupsuz kalır)
- [x] Diskteki anahtar dosyalarını kasaya alma (Anahtarlık; aynı dosya bir kez, parmak izi tekrarı yok, dosya parolası anahtara taşınır; diskteki dosyalara ve ~/.ssh/config'e dokunulmaz — ADR 0026)
- [x] Anahtarlıkta arama (ad, parmak izi, tür); kafa karıştıran ⋯ menüleri kaldırıldı: kasa işlemleri yalnızca Tercihler › Kasa'da, kartta kopyala düğmesi + tıkla-düzenle, silme panelde
- [x] Host düzenleyicide "Anahtarlıktan" seçicisinde arama (yüzlerce anahtar)
- [x] Kasaya alma: ilerleme penceresi (Vazgeç), paralel okuma, ikinci tarama engeli; parolalı .pub'sız eski anahtarlar için anahtar başına parola alanı + ortak parola, uymayanlar için yeniden sorma (ADR 0026 eki)
- [x] Oturum kayıtları: satıra tıklamak kaydı açar (satırın `activate`i fare tıklamasında gelmiyordu; listenin `row-activated`ine bağlandı); satırdaki ⋯ menüsü kaldırıldı (işlemler panelde)
- Eşitleme (ADR 0027: klasör üzerinden, kasa dahil uçtan uca şifreli, son değiştiren kazanır)
  - [x] Aşama 1: cihazlar arası çakışmayan kayıt numaraları (hostlar, parçacıklar); eski numaraların taşınması (eşitleme açılırken çağrılacak)
  - [x] Aşama 2: paket biçimi (eşitleme anahtarı zarfı, cihaz paketleri, yerel son durum), değişiklik izleme, birleştirme
  - [x] Aşama 3: Tercihler › Eşitleme (klasör seç ve aç/katıl, Şimdi eşitle, durum, kapat); eski numaralar açılırken taşınır; ana parola değişince zarf yeniden yazılır
  - [x] Aşama 4: otomatik eşitleme (değişiklikten 5 sn sonra, kasa açılınca, klasörde başka cihazın paketi değişince, 3 dk'da bir; değişiklik yoksa dosya yazılmaz), Çakışmalar listesi (şifreli saklanır; geri al / sil)
  - [x] Tanıtım: kasa açılınca bir kez eşitleme önerisi (Daha sonra / Bir daha sorma); kapanışta bekleyen tur biter; otomatik turdaki hata ve çakışma bildirilir
  - [x] Başlıkta eşitleme bulutu: durum rengi (kapalı/eşitlendi/sürüyor/kasa kilitli/hata), ipucu, tıklayınca tanıtım ya da Tercihler › Eşitleme
  - [x] Çizimli dört adımlı tanıtım penceresi; ağ klasörü (Google Drive) bağlı değilse kendiliğinden bağlanır; Tercihler › Eşitleme › Bilgisayarlar (ad, son değişiklik, kaldır); çakışmada kazanan bilgisayarın adı; hostta eksik anahtar dosyası uyarısı (kart ve bağlanırken)
  - [x] Genel yedek (hostlar, parçacıklar, kasa; ADR 0018 eki): eşitleme açıksa her gün eşitleme klasörüne (son 10), geri yüklemede liste; kapalıysa dosyaya. Tanıtım çizimlerinin koyu tema sürümleri
  - [x] Klasör seçtirilmez: Google Drive kendiliğinden bulunur (birden çok hesapta sorulur), içinde `sshalperen` klasörü açılır; Drive yoksa ne yapılacağı anlatılır, Nextcloud/Syncthing için klasör elle seçilir
  - [x] Google Drive'a doğrudan bağlanma (ADR 0028): Google ile giriş (tarayıcı, PKCE), Drive'ın uygulama alanı, her dakika değişiklik denetimi, yedekler Drive'a; eşitleme kapalıyken Yedekle önce Google girişini önerir
  - [x] Yedekler 3 gün saklanır, sonra kendiliğinden silinir (en yenisi hep kalır)
- [x] Arka plan sekmesinde yeni çıktı ya da zil: sekmede mavi nokta (görülünce kalkar); zil çaldığında pencere arkadaysa masaüstü bildirimi (yalnızca sekme adı, içerik yok)
- [x] Sekmeye ad verme: çift tık, sekmenin sağ tık menüsü (Yeniden adlandır…, Terminalde bul…, Sağa böl, Kapat) ya da ☰; bölme başlığında da görünür, ipucunda sunucunun adı; boşsa sunucunun adına döner (`domain::validate::tab_label`); "Önceki oturumları aç" adları da geri getirir (ADR 0016 eki)
- [x] Host kartı › "Kopyasını oluştur…": bağlantı, ara sunucu, anahtar dosyası, etiketler, yönlendirmeler, grup ve kasadaki parola/anahtar seçimiyle dolu "Yeni host" paneli (favori ve işletim sistemi alınmaz)
- [x] Terminaldeki web adresleri Ctrl+tıkla tarayıcıda açılır (yalnızca http/https, el imleci, ipucu — `domain::terminal_links`)
- [x] Çok satırlı yapıştırmada onay (özet, satır sayısı; sağ tık, Ctrl+Shift+V, Shift+Insert; tercihten kapatılır — `domain::paste`)
- [x] Terminalde bul (Ctrl+Shift+F; düz metin, akıllı harf duyarlılığı, ↑/↓, seçili metinle açılır — `domain::terminal_search`) ve yazı boyutu (Ctrl+artı/eksi/0, tüm bölmeler, saklanmaz)
- [x] Kenar çubuğundaki kayıt sayısı yeni oturum açılınca güncellenir
- [x] Oturum kayıtları ekranı: kenar çubuğunda liste, panelde salt okunur görüntüleme, kayıtta bul, dosyayı aç, sil (ADR 0024 eki)
- Yapay zekâ erişimi (ADR 0029: MCP köprüsü; varsayılan kapalı)
  - [x] İlk sürüm: `sshalperen mcp`, izinli host listesi, onay penceresinde komut (bir kez / 15 dk), "Durdur" şeridi, işlem kaydı
  - [x] Yasak komutlar: toplu silme, disk bozma, kapatma, veritabanı silme onaya sunulmadan reddedilir
  - [x] Yasak komut yanlış alarmları: sabit değişken (`$N -t`) ve dosyaya yazılan metin (`cat > dosya <<SON`), `case` kalıpları (`*)`)
  - [ ] Açık sekmeyi paylaşma (salt okunur; komutu yalnızca önerir)
  - [x] Dosya aktarımı: `dosya_gonder`, `dosya_al` (SFTP; tek dosya, onaylı ya da 15 dk izinli)
  - [x] İzin süresi seçimi (15 dk, 1 saat, 1 gün); onay bildirimi cevap verilene kadar ekranda kalır
  - [x] Root olarak komut: kasadaki parolayla `su`, host başına açılır, ayrı ve en çok 1 saatlik izin
  - [ ] Root'un parolası girişten farklıysa kasada ayrı alan
  - [ ] Root ile dosya aktarımı
  - [ ] Klasör aktarımı

## Görsel kimlik (Faz 3 sonrası)

Özellikler oturduktan sonra yapılır; öncesinde cila boşa gider.

- [x] Renk paleti (LockAlperen dili)
- [x] Host kartlarında işletim sistemi simgeleri ve etiketler
- [x] Uygulama simgesi (ilk sürüm)

## Yeni arayüz (2026-12)

Tasarım tuvali: https://claude.ai/artifact/TyAL4L89BX3AVn2gdwbeKc (tüm ekranlar, durumlar, pencereler).

- [x] A · Görsel temel: palet, başlık çubuğunda seçili sekme, beyaz içerik alanı, kenar çubuğunda yeşil seçim, etiket renkleri (addan türetilir; nokta ve çip), çizgili kartlar, amber grup klasörü, büyük harf bölüm başlıkları, yüzen toplu işlem şeridi, kenar çubuğunda kasa durumu + Tercihler, liste görünümünde son bağlantı
- [x] B · Paneller: host paneli (alt başlıkta işletim sistemi ve kaynak, komut önizlemesi, kimlik doğrulama yöntem seçici Parola / Anahtarlık / Dosya, silinebilir etiket çipleri); Parçacıklar kenar çubuğunda sayfa oldu (liste + sağdan açılan düzenleme paneli, eski pencere kaldırıldı)
- [x] B' · Anahtar paneli: etiketli Kopyala düğmesi, kullanan hostlar adlarıyla çip (ilk üçü, kalanı "+N"); host panelinde seçili yöntem yeşil
- [x] C · Bölme başlığında harf avatarı, adres ve YAYIN rozeti; yayın açıkken altta yüzen "Yayını kapat" şeridi; odak/bırakma vurgusu sistem renginden değil uygulamanın yeşilinden; SFTP'de paneller ve aktarımlar gri zemin üstünde kart; tercihlerde sol bölüm listesi (tıklayınca kayar, kaydırınca seçim izler), renk şeması görsel düğmeler, altta sürüm
- [x] Diyaloglar: tuvaldeki simgeli, sola hizalı başlık düzeni — özel `ConfirmDialog` bileşeniyle yapıldı (ayrıntı "Tuvalle birebir uyum › Diyaloglar"da)
- [x] Kart menüsünde "SFTP'de aç" (`win.open-sftp`: SFTP sekmesine geçer, hostu sağ panelde açar); host panelinde kasa anahtarı seçiliyken önizleme başlığı `-i`nin bağlanırken ekleneceğini söyler
- Tasarımda önerilenlerin hepsi yapıldı: kısayol penceresi ve "Hakkında", anahtarı sunucuya yükleme (ADR 0020), kasa yedeği (ADR 0018) / otomatik kilit (ADR 0017), SFTP'de "hepsine uygula" ve yerelde açma (ADR 0019), ana parola değiştirirken eski parolayı sorma, parola gücü çubuğu, aramadaki adresi host olarak kaydetme

### Tuvalle birebir uyum (2026-12-18'de istendi)

Kullanıcı tuvalin birebir aynısını istedi: öğe, metin, renk, boyut, aralık,
"YENİ" önerileri dahil. Karşılaştırma: tuval Chrome'da 1280×800 çizilir
(`dc-runtime.js` ile), uygulama `SSHALPEREN_SCREENSHOT_SIZE=1280x800
scripts/screenshot.sh` ile; ikisi yan yana. Piksel düzeyinde aynılık (yazı
yumuşatma, alt piksel) GTK ile HTML arasında mümkün değil; geri kalanı aynı olmalı.

- [x] Genel: Inter + JetBrains Mono (deb bağımlılığı `fonts-inter`, `fonts-jetbrains-mono`), başlık çubuğunda yeşil logo karosu, "Hostlar"/"SFTP" simge+yazı sekmeleri, oturum sekmesinde harf avatarı + durum noktası, sağda yalnızca "</>" ve "≡" (yayın açıkken "Yayın açık" düğmesi), başlık altında yeşil çizgi yok; güncelleme şeridi (indir/kuruldu/hata durumları)
- [x] Kenar çubuğu: 232 px, satır yüksekliği/simgeler, etiket satırında "···" menüsü, kasa kartı ("GNOME Anahtarlığı ile", "Açmak için tıkla")
- [x] Ana ekran: arama solda dar + kısayol rozeti, "Yeni host ▾" bölünmüş düğme ve menüsü (Yeni grup/anahtar/parçacık), segmentli görünüm düğmesi, 4 sütun grup ve host kartları, harf avatarı (işletim sisteminin baş harfi, sisteme göre renk), adın önünde erişilebilirlik noktası, kasa kilidi simgesi, "···" menü, kart ipuçları; etiket görünümü başlığı (renk karesi + "12 host etiketli"); kasa kilitli uyarı şeridi. Kartta grup çipi kaldırıldı (tuvalde yok; grup kutucukta ve listede görünür). Kart menüsünün tuvaldeki görünümü "Menüler" maddesinde
- [x] Liste görünümü: tablo başlıkları (AD/ADRES/ETİKETLER/SON BAĞLANTI), onay kutuları, grup başlığında "Tüm hostlar /" kırıntısı, geri düğmesi, grup "···" menüsü (Bu gruba yeni host), "14 host · 3 seçili", seçim şeridi düğmeleri ve "Gruba taşı ▾" menüsü
- [x] Durumlar: arama eşleşmedi + "Doğrudan bağlan" + "Bu adresi host olarak kaydet" (YENİ), ilk açılış, boş grup/favori/son, config uyarı bildirimi, sürükle-bırak hedefi, "Geri aç" bildirimi
- [x] Host paneli: başlıkta avatar, Ad / Adres+Kullanıcı yan yana / komut önizlemesi tek kutuda, "Şifreli kasada", tam genişlik Parola/Anahtarlıktan/Anahtar dosyası, SSH anahtarı açılır satırı, anahtar parolası, Ara sunucu; DÜZEN: Grup, satır içi etiket girişi, Favori; config hostu salt okunur + "Uygulamaya aktar" kartı; kasa kilitli kartı; satır içi hata; grup seçici açılır listesi, "Yeni grup adı" — config alt başlığında satır numarası (ssh-config `HostEntry::line`). Sapmalar: boş alanlarda Adw başlığı yer tutucu gibi büyük durur (tuvalde küçük etiket + "Boş"); grup seçici Adw'nin açılır listesi; yeni host formu tuvaldeki B yerine düzenleme formuyla aynı (Adres | Kullanıcı | Port yan yana)
- [x] Menüler ve küçük diyaloglar: ana menü (Klavye kısayolları ve Hakkında YENİ), config hostu kart menüsü, ad sorma diyalogları (açıklama metinleriyle) — `ui/menus.rs` (oksuz kart, simge karakterleri, kalın ilk / kırmızı son satır), `NameDialog`, `AdwShortcutsDialog` (`actions::SHORTCUTS`ten), `AdwAboutDialog`. Sapmalar: kısayollar GTK biçiminde (Shift+Ctrl+E); karttaki "Enter" etiketi yok (GTK "Return" yazıyor; Host-menus tuvalinde de yok); "YENİ" rozetleri tuval notu sayıldı, arayüze konmadı
- [x] Anahtarlık: başlıkta "···" kasa menüsü (Kasayı yedekle, Otomatik kilitle YENİ), "Yeni anahtar ▾", kart düzeni, panel ("Sunucuya yükle…" YENİ), durumlar — yapıldı: başlık, menüler, kartlar, boş/kilitli durumlar, panel (host paneli iskeleti, ANAHTAR / ANAHTAR PAROLASI kutuları, düzenlenen kartta yeşil çerçeve, geniş pencerede panel içeriği daraltır), C (yeni anahtar isteğe bağlı parolayla: `ssh-keygen -p`, yeni parola askpass ile — `AskpassPlan::with_keygen_new_passphrase`; sonuç panelde yeşil kutuda) ve D (kırmızı "Olmadı" kutusu). Sapma: oluşturduktan sonra ad değişene kadar "Oluştur" kapalı (çift anahtar olmasın). YENİ özellikler: Kasayı yedekle (ADR 0018), Otomatik kilitle (ADR 0017; tercihlerin Kasa bölümünü açar), Sunucuya yükle… (ADR 0020; host seçilir, SFTP ile eklenir)
- [x] Parçacıklar: satırda "···", uyarı metni, panel düzeni — başlık anahtarlıkla aynı, sarı çerçeveli uyarı ("Kaçış dizisi içeremez" dahil), satır: ⟩_ kutucuğu, kalın ad, mono komut, "hemen çalıştır" çipi, ⋯ menüsü (Düzenle…, Sil…); düzenlenen satır açık yeşil; panel host paneli iskeletinde (Ad + Hemen çalıştır kutusu, KOMUT, not, kırmızı hata kutusu, "Parçacığı sil…"), geniş pencerede içeriğin yanında; boş durum tuvaldeki boş durumlar gibi; koyu tema renkleri
- [x] Terminal: bölme başlığı ölçüleri, yayın düğmesi, parçacık açılır penceresi, bağlanıyor/koptu/başlatılamadı ekranları, sürükleme önizlemesi — terminal tuvaldeki gibi her zaman koyu (GitHub koyusuna yakın palet, `ui/palette.rs`); bölünmüşken 6 px aralıklı yuvarlak köşeli bölmeler, yayında turuncu çerçeve; bölme başlığı ⠿, işletim sistemi avatarı (sekmedeki gibi), ad, user@adres, YAYIN, ⇱, ✕; altta "◉ Yazdıkların…" şeridi; parçacık penceresi (ilk satır yeşil = Enter, "↵ çalıştırır / yalnızca yazar", "Parçacıkları yönet…" solda); A: ilk çıktıya kadar "Bağlanıyor" (ad, komut önizlemesi, Vazgeç); B: altta kart (çıkış kodu, Çıktıyı kopyala, Yeniden bağlan Ctrl+Shift+R) ve terminalde soluk "Bağlantı kapalı…" satırı; D: host anahtarı değiştiyse ya da süreç başlatılamadıysa ortada "Başlatılamadı" (`domain::session::host_key_changed`); C: kesik yeşil bırakma alanında "Bırak: sağa böl", bölme sürüklenirken beyaz çip. Sapma: A'daki "Kasa GNOME Anahtarlığı'ndan açılıyor" notu yok (kasa beklemesi sekme açılmadan önce oluyor); sürükleme çipi eğik değil
- [x] SFTP: yer düğmesi avatarı, kırıntılı yol, aktif panel çerçevesi, satır stilleri, sağ tık menüsü ("Yerelde aç ve düzenle" YENİ), bırakma hedefi, aktarım satırları, yer seç listesi, durumlar, çakışma sorusu ("hepsine uygula" YENİ) — yer düğmesinde harf avatarı + ▾; ↑ ⌂ ↻ +▭ ◌ araç düğmeleri; mono kırıntılı yol (tıklayınca/Ctrl+L yazılabilir kutu, Esc geri); etkin panel 2 px yeşil (odak/tıklama izler); iki panel eşit bölünür (ayırıcı sürüklenince kullanıcının); satırlarda sarı/gri kare, zebra, sağa yaslı boyut/tarih, "Ad ▴"; durum satırı "X klasör, Y dosya · N seçili (H gizli)"; menü → / ✎ / + / ↗ Yerelde aç ve düzenle (ADR 0019; tek dosya seçiliyken) / ✕; bırakma hedefi kesik yeşil çerçeve + "N öğeyi X içine kopyala"; aktarım çubuğu "⇅ Aktarımlar (N sürüyor)", ipucu, yeşil "Bitenleri temizle", ▾/▴; satırlar ↑/↓ ✓ ! simgesi, mono yol, 6 px çubuk, "%62 · 740 MB / 1,2 GB" / "Bitti" / "Aktarım başarısız: …", ✕ yerini korur; A: harf avatarlı yer listesi, "~/", erişilebilirlik noktası; B/C: halka + metin, kırmızı "!" kutusu, "Başka yer seç" / "Yeniden dene"; D: çakışan adlar mono kutuda. Sapmalar: listede ".." satırı yok (↑ düğmesi ve Alt+↑ var); menüde "Aç" ve "Yenile" yok (çift tık/Enter, F5); çakışma sorusunda "Atla" düğmesi kaldı (yalnızca yeni dosyaları kopyalamak için). Çakışmalar tek tek sorulur ("sıradaki “X”"), "Bu aktarımdaki hepsine uygula" işaretliyse cevap kalanların hepsine; diyalog çerçevesi "Diyaloglar" maddesinde
- [x] Diyaloglar: simgeli sola hizalı başlık, alanlar, parola gücü çubuğu, "Şu anki ana parola" (YENİ), host anahtarı doğrulama, kapatma/çıkış/güncelleme/silme onayları, bildirimler — tüm `AdwAlertDialog`lar yerine `ConfirmDialog` (`ui/confirm_dialog.rs`): renkli simge kutusu + sola dayalı başlık, açıklama, ayrı çerçeveli alanlar (odakta 2 px yeşil), kırmızı hata satırı, gri not, eşit düğmeler (yeşil önerilen / kırmızı yıkıcı; kırmızı düğme Enter'ın varsayılanı değil); kasa: kilit aç (⚿ sarı, "Bu bilgisayarda hatırla" çerçevesiz), oluştur (⚿ yeşil, Argon2id metni, parola gücü çubuğu — `domain::vault::password_strength`), değiştir (✎); host anahtarı (⛨ mavi, gri parmak izi kutusu, "⧉ Parmak izini kopyala"); anahtar parolası (⚿ mor, "Gönder"); bağlantı soruyor (? gri, koyu soru kutusu, "Yanıt"); kapatma/bölme/çıkış/yeniden başlatma/silme (kırmızı); güncelleme (⇩ yeşil, gri "Yenilikler" kutusu, "Sürüm sayfası" / "Güncelle"); SFTP çakışması. Ana parola değiştirirken "Şu anki ana parola" da sorulur (kasa onunla açılarak doğrulanır; yanlışsa pencere hatayla yeniden açılır). Sapmalar: kasa oluştururken de "Bu bilgisayarda hatırla" var (ana parolayı sormadan anahtarlığa koymamak için); kasasız devam seçeneği varken "Vazgeç" düğmesi yok (Esc vazgeçer); bildirim ve güncelleme şeridi "Genel" maddesinde yapıldı
- [x] Tercihler: başlıkta uyarı kutusu, "Kasa" bölümü, ölçüler — 820×680, 20 px köşe, gri içerik zemini; solda ◐ ⌨ ▤ ⚿ ⇩ simge karakterli bölüm listesi (seçili açık yeşil), altta sürüm; yalnızca yuvarlak ✕; sarı uyarı kutusu (ayar dosyası okunamadıysa); küçük büyük harfli bölüm başlıkları; beyaz 14 px köşeli kutular, 52 px satırlar; çerçeveli yazı tipi düğmesi; kaydırma geçmişi tek çerçevede "− 10000 +" (bin satır adım, kutuya yazılabilir); renk şeması örnekleri tuvaldeki renklerde. KASA bölümü (tuvalde yalnızca listede adı var, içerik benim): durum + Oluştur…/Kilidi aç…/Kilitle, Ana parola "Değiştir…", "Bu bilgisayarda hatırla" (hatırlanıyorsa "Unut"), Yedek "Yedekle…" (ADR 0018), Otomatik kilitle Kapalı/5/15/30 dk/1 saat (ADR 0017)
- [x] Koyu tema: tüm ekranlar — Dark tuvalinin renkleri: zemin #161a20, kenar çubuğu #111419, yazı #e6e9ee / #9aa3af, vurgu #10a37f üstünde koyu yazı (#04130e), seçili #123b30 / #6ee7c0, kart #1b2027 + #2b323c kenar, arama ve görünüm düğmesi #1d2229, yıldız #f5b83d / #4b5563, kilitli kasa kutusu #3a2a12; yeni değişkenler (`--ls-card`, `--ls-field`, `--ls-seg-on`, `--ls-star-*`, `--ls-hover-line`, `--ls-round-button`, `--ls-file-icon`); açık temaya sabitlenmiş renkler (hata satırları, içe aktarma kartı, kırmızı çerçeveli düğme, kart üstü çerçeve, onay kutusu) değişkene taşındı. Tüm ekranlar koyu temada tek tek görüntülenip denetlendi (Hostlar, Anahtarlık + panel, Parçacıklar, SFTP + menü + aktarımlar, Tercihler, diyaloglar); tuvali olmayanlarda aynı renkler kullanıldı

## Faz 4: Gelişmiş

- [x] Bölmelere yayın: bölünmüş sekmede yazılanlar tüm bölmelere (Ctrl+Shift+B; ADR 0015)
- [x] Sekmeler arası (birden çok sekmeye) aynı komutu gönderme (☰ › Terminal › Tüm sekmelere yaz, Ctrl+Alt+Shift+B; ADR 0015 eki)
- [x] Oturum kaydı (isteğe bağlı, yerel): ☰ › Terminal › Oturum çıktısını kaydet… (geçmiş + ekran, düz metin, 0600; ADR 0021)
- [x] Sürekli, zaman damgalı oturum kaydı (`script` gibi; kullanıcı açar, sekmede ⏺; ADR 0021 eki)
- [x] Otomatik oturum kayıtları: her ssh oturumunun ekran dökümü, saatli; varsayılan açık (tercihten kapatılır), saklama süresi (ADR 0024)
