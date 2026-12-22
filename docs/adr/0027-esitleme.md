# ADR 0027: Cihazlar arası eşitleme

Durum: Kabul edildi (2026-12-22). Uygulama aşamalı; aşamalar aşağıda.

## Bağlam
Hostlar, gruplar, parçacıklar ve kasa (parolalar, anahtarlar) tek cihazda.
Kullanıcı aynı listeyi birden çok bilgisayarda istiyor (Termius'taki gibi),
Google Drive üzerinden. Kararlar kullanıcıyla verildi:

1. **Klasör üzerinden.** Uygulama, kullanıcının seçtiği ve başka bir aracın
   eşitlediği bir klasöre yazar (GNOME Çevrim İçi Hesaplar ile bağlanan Google
   Drive, Nextcloud, Syncthing, Dropbox…). Doğrudan Drive API yok: Google Cloud
   projesi, OAuth onayı ve bakım yükü istenmedi; ağ kodu ve jeton saklama da
   güvenlik yüzeyi olurdu.
2. **Kasa da eşitlenir**, uçtan uca şifreli: hostlar öbür cihaza anahtarıyla
   gider.
3. **Çakışmada son değiştiren kazanır**; kaybeden sürüm "Çakışmalar"
   listesinde saklanır, geri alınabilir.

## Karar

### Ne eşitlenir
Kayıtlı hostlar ve bilgileri (grup, etiket, favori, işletim sistemi, port
yönlendirme), config hostlarının bilgileri (ad üzerinden), gruplar, gizlenen
config hostları, parçacıklar, kasa (anahtarlar, hostların kimlik bilgileri).

Eşitlenmez: cihaz tercihleri (`settings.toml`: tema, pencere, kayıt
ayarları), oturum kayıtları (ADR 0024), son bağlanma anı (cihaza özgü),
oturum geri yükleme, `~/.ssh/config` (dokunulmaz; config hostlarının
bilgileri ada göre eşleşir, host o cihazın config'inde yoksa görünmez).
Diskteki anahtar dosyaları gitmez: önce kasaya alınmaları önerilir (ADR 0026).

### Paket
Her cihaz klasöre yalnızca kendi dosyasını yazar:
`sshalperen-<cihaz-kimliği>.sync`. Başka cihazların dosyalarını yalnızca
okur. Böylece iki cihaz hiçbir zaman aynı dosyaya yazmaz; bulut aracının
"çakışan kopya" dosyaları oluşmaz.

Şifreleme kasanınkiyle aynı ilkellerle (ADR 0007); yeni şifreleme yazılmaz.
Her eşitlemede Argon2 çalışmasın diye: eşitlemeyi ilk açan cihaz rastgele 32
baytlık bir **eşitleme anahtarı** üretir. Cihazda kasanın içinde durur;
klasörde `sshalperen-sync.key` **zarfında**, ana paroladan Argon2id ile
türetilen anahtarla XChaCha20-Poly1305 ile şifreli durur. Paketler eşitleme
anahtarıyla XChaCha20-Poly1305 ile şifrelenir; açık metinde yalnızca biçim adı
durur, host adları dahil her şey şifreli. Katılan cihaz zarfı ana parolayla
açar (ilk cihazın ana parolası). Ana parola değişince zarf yeniden yazılır.
Bulut klasöründe izinler farklı görünebildiğinden bu dosyalarda sahiplik/izin
denetimi yapılmaz; bütünlüğü şifreleme (AEAD) doğrular. Bazı bulut
bağlantıları atomik `rename`i desteklemediğinden gerekirse doğrudan yazılır.

İçerik: kayıtların tam listesi; her kaydın son değişme anı; silinen
kayıtların izleri (kimlik + silinme anı).

### Kimlikler (aşama 1)
Kayıtlı hostların ve parçacıkların numaraları sıralıydı (1, 2, 3…); iki
cihazda aynı numara farklı hostlar olurdu. Yeni kayıtlar artık cihaza özgü
rastgele tohumdan türetilen, çakışmayacak büyüklükte numara alır (hostlar
2³²–2⁵³, TOML tamsayısına sığar; parçacıklar 2²⁴–2³¹). Tohumu uygulama
yüklemede verir; `domain` saf kalır. Eski küçük numaralar eşitleme ilk
açılırken bir kez yeni numaralara taşınır (kasa o an açıktır; kasadaki kimlik
bilgileri de aynı anda taşınır).

### Değişiklik izleme
Her değiştirme işlevine zaman damgası eklenmez. Cihaz, son eşitlemede
gönderdiği durumu (veri dizininde `sync-base.bin`, eşitleme anahtarıyla
şifreli) tutar; eşitleme anında
bugünkü durumla karşılaştırır: farklı olan kayıt o anın zamanını, kaybolan
kayıt silinme izini alır. Eşitleme her değişiklikten kısa süre sonra
çalıştığından zaman yeterince yakındır.

### Birleştirme
Kayıt kayıt: her kimlik için bütün cihazların sürümleri arasında en son
değişen kazanır; silinme izi daha yeniyse kayıt silinir. Farklı kayıtlara
yapılan değişiklikler hep birleşir. Kaybeden ve yerelde de değişmiş sürüm
"Çakışmalar" listesine (yerel) konur. Silme izleri 90 gün tutulur.

Saat farkı: cihaz saatleri yanlışsa "son değiştiren" yanılabilir; kaybeden
sürüm Çakışmalar'da kaldığı için veri kaybolmaz.

### Aşamalar
1. Kimlikler: rastgele yeni numaralar, eski numaraların taşınması.
2. Paket biçimi, değişiklik izleme, birleştirme (saf `domain` kodu, testli).
3. Tercihler › Eşitleme: klasör seçimi, "Şimdi eşitle", durum.
4. Otomatik eşitleme (açılışta, değişiklikten sonra, aralıklarla; klasör
   izlenir), Çakışmalar listesi.

### Aşama 3 uygulaması
- Cihaz ayarı (`settings.toml` › `sync`): klasör, cihaz kimliği (16
  onaltılık rakam, açılırken rastgele), son eşitleme anı. Eşitlenmez.
- Açma: klasörde zarf varsa "katıl" (zarfı açan parola sorulur), yoksa bu
  kasanın ana parolası doğrulanır ve yeni anahtar üretilir. Anahtar kasaya
  yazılır; eski numaralar taşınır; ilk tur hemen çalışır.
- İlk turda (son durum yok) yerel kayıtlar en eski anla damgalanır: klasörde
  aynı kaydın sürümü varsa o kazanır, çakışma sayılmaz; yalnız bu cihazda
  olanlar eklenir.
- Tur sırası: anlık görüntü → (iş parçacığında) karşılaştır, oku, birleştir →
  okurken yerelde değişiklik olduysa baştan → yerel belgelere uygula ve hemen
  kaydet → bu cihazın paketi ve son durum. Arada kapanırsa sonraki tur yerel
  belgeleri yeniden görür; veri kaybolmaz.
- Kapatma: bu cihazın paketi klasörden, son durum ve anahtar cihazdan silinir;
  hostlar yerinde kalır.

### Aşama 4 uygulaması
- Otomatik tur: hostlar, parçacıklar ya da kasa değişince 5 sn sonra (art
  arda değişiklikler tek tur), kasa açılınca, klasörde başka cihazın paketi
  değişince (`GFileMonitor`, 3 sn sonra) ve izleyicinin çalışmadığı
  bağlantılar için 3 dakikada bir. Turun kendi yazdıkları yeni tur istemez.
- Ne yerelde ne klasörde değişiklik yoksa hiçbir dosya yazılmaz; böylece
  izleyici kendi yazdığımız paketle döngüye girmez, bulut aracı boşuna
  yüklemez.
- Çakışmalar veri dizininde `sync-conflicts.bin`, eşitleme anahtarıyla
  şifreli (kasa kayıtları içerebilir); en çok 200. Tercihler › Eşitleme ›
  Çakışmalar: tür ve ad gösterilir (içerik asla), "Geri al" kaydı yerelde o
  sürüme döndürür ve sonraki turda yayar, "Sil" listeden kaldırır.
- Kapanışta bekleyen ya da süren tur en çok 8 sn beklenir (pencere
  "Eşitleniyor…" der); yetişmezse son değişiklik bir sonraki açılışta gider.
- Otomatik turdaki yeni hata ve yeni çakışma pencerede bir kez bildirilir;
  aynı hata tekrar bildirilmez.

### Durum simgesi
Başlık çubuğunda bulut: kapalı (gri, çizili), eşitlendi (yeşil), sürüyor
(mavi, yanıp söner), kasa kilitli (sarı), hata (kırmızı); ipucunda son
eşitleme anı, hata ya da çakışma sayısı. Tıklayınca kapalıysa tanıtım,
açıksa Tercihler › Eşitleme.

### Tanıtım
Kasa açılınca (yeni oluşturulduysa da) eşitleme kapalıysa bir kez dört
adımlı, çizimli bir pencere gösterilir (`ui/sync_intro.rs`): ne eşitlenir,
Google hesabı (kuruluysa Çevrim İçi Hesaplar'ı açan düğme), öbür
bilgisayarda (bulut renklerinin anlamı), eşitlemeyi aç. Diskteki anahtar
dosyasını kullanan hostlar varsa son adımda "Kasaya al" önerilir (dosyalar
eşitlenmez). "Daha sonra" sonraki açılışta yeniden sorar, "Bir daha sorma"
(`sync.never_offer`) sormaz; başlıktaki gri bulut tanıtımı yeniden açar.

### Ağ klasörünün bağlanması
GNOME'un Google Drive'ı açılışta bağlı olmayabilir (Dosyalar'da açılınca
bağlanır). Klasör seçilirken GIO adresi de (`sync.folder_uri`, ör.
`google-drive://…`) saklanır; turda klasör yoksa bu adresle bağlanır
(`mount_enclosing_volume`), izleyici yeniden kurulur.

### Google Drive'ın kendiliğinden bulunması
Kullanıcı klasör seçmez ("hangi klasör?" sorusu kafa karıştırıyordu).
"Eşitlemeyi aç" GIO `VolumeMonitor` ile `google-drive://` bağlantılarını ve
Çevrim İçi Hesaplar'ın henüz bağlanmamış Drive birimlerini bulur
(`model/drive.rs`); gerekirse bağlar, kökte görünen adı `sshalperen` olan
klasörü bulur, yoksa açar (Drive'da aynı adlı birden çok klasör olabilir:
zarfı olan seçilir). Birden çok hesap varsa hangisi sorulur. Drive yoksa
pencere ne yapılacağını anlatır (Çevrim İçi Hesaplar'ı aç, yeniden dene);
Nextcloud ya da Syncthing için "Klasörü kendim seçeceğim…" ile klasör
seçilir, parola penceresinde de "Başka klasör…" vardır. Tercihlerde yol
yerine "Google Drive (hesap)" yazılır.

### Bilgisayarlar
Paket, yazan bilgisayarın adını (`name`, bilgisayar adı) ve yazılma anını
(`written_at`) taşır; "değişiklik yok" karşılaştırması bunları saymaz.
Tercihler › Eşitleme › Bilgisayarlar öbür bilgisayarları son değişiklik
anıyla listeler; kullanılmayan bir bilgisayarın paketi klasörden
kaldırılabilir (hâlâ eşitliyorsa geri gelir). Çakışmalarda kazanan
bilgisayarın adı yazılır.

### Eksik anahtar dosyası
Eşitlenen bir host bu bilgisayarda olmayan bir anahtar dosyasını
gösteriyorsa (kasada kimlik de yoksa) kartında sarı anahtar simgesi, bağlanırken
bildirim çıkar: dosyanın olduğu bilgisayarda kasaya alınması önerilir.

## Sonuçlar
- Bulut sağlayıcısına bağımlılık yok; uygulama ağa çıkmaz.
- Bulut aracı dosyayı geç taşırsa eşitleme de gecikir.
- Ana parola cihazlarda aynı olmalı; değişirse öbür cihazlar yeni parolayı
  sorar.

## Seçilmeyenler
- Doğrudan Google Drive API: bkz. Bağlam.
- Tek ortak dosya: iki cihaz aynı anda yazınca bulut araçları çakışan kopya
  üretir, biri kaybolur.
- Her çakışmada kullanıcıya sormak: kullanıcı istemedi.
- Açık metin (şifresiz) host listesi: host adları ve adresler hassas.
