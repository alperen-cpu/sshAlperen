# ADR 0028: Google Drive ile eşitleme ve yedek

Durum: Kabul edildi (2026-12-22). ADR 0027'nin "doğrudan Drive API yok"
kararını değiştirir; klasörle eşitleme ikinci yol olarak kalır.

## Bağlam
ADR 0027 eşitlemeyi kullanıcının seçtiği, başka bir aracın eşitlediği bir
klasör üzerinden kurdu; Google Drive için GNOME Çevrim İçi Hesaplar'a
güvenildi. Pratikte olmadı:

- Ubuntu'nun güncel sürümlerinde GVFS'nin Google Drive sürücüsü yok
  (`gvfsd-google` paketlenmiyor); hesap eklense de Drive bağlanmaz.
- GNOME'un Google hesabı Drive izni istemiyor; onun belirteciyle de Drive'a
  erişilemez.
- "Klasör seç" kullanıcıya anlamsız geldi ("hangi klasör?"). Kullanıcı,
  Termius'taki gibi hesabını girince her şeyin kendiliğinden yedeklenip
  eşitlenmesini istedi.

## Karar
Uygulama Google Drive'a kendisi bağlanır.

- **Giriş**: OAuth 2.0, masaüstü istemcisi. Sistem tarayıcısında Google'ın
  sayfası açılır; dönüş `http://127.0.0.1:<rastgele kapı>`da tek bir istekle
  alınır (yalnızca geri döngü adresi dinlenir). PKCE (S256) ve rastgele
  `state` kullanılır. Kullanıcının parolası uygulamaya hiç gelmez.
- **İzin**: yalnızca `drive.appdata`. Dosyalar Drive'ın uygulama alanındadır
  (`appDataFolder`): kullanıcının Drive'ında görünmez, uygulama da öbür
  dosyaları göremez. Google bu izni hassas saymaz.
- **Belirteçler**: yenileme belirteci kasada (`VaultData::drive_token`,
  cihaza özgü; eşitlenmez, yedeğe girmez). Erişim belirteci yalnızca
  bellekte, süresinden önce yenilenir. `invalid_grant` gelirse kullanıcıdan
  yeniden giriş istenir. Eşitleme kapatılınca belirteç Google'da da iptal
  edilir ve kasadan silinir.
- **İstemci kimliği**: depoya girmez. Derlemede `SSHALPEREN_GOOGLE_CLIENT_ID`
  / `_SECRET` ortam değişkenlerinden ya da depo kökündeki
  `client_secret_*.json`dan (`.gitignore`da) okunur (`app/build.rs`).
  Masaüstü istemcilerinde "gizli" anahtar gerçekte gizli değildir (Google da
  böyle sayar); güvenlik PKCE'ye ve kasadaki belirtece dayanır. Kimliksiz
  derlemede Google girişi görünmez, klasör yolu kalır.
- **Dosyalar**: ADR 0027'deki adlar ve biçimler aynen (zarf, cihaz paketleri)
  ve genel yedekler (`sshalperen-yedek-<an>.bak`; 3 günden eskiler silinir, en yenisi
  hep kalır). Taşıma
  `model::remote` (klasör ya da Drive), şifreleme `store`da değişmedi.
- **Değişiklik bildirimi**: Drive'da izleyici yok; her dakika liste alınır,
  değişmeyen dosya önbellekten okunur (indirilmez), değişiklik yoksa hiçbir
  şey yazılmaz. Klasörde izleyici sürer, düzenli tur 3 dakikada bir.
- **Ağ**: libsoup (sürüm denetimiyle aynı). Google yanıtları
  `domain::gdrive`te ayrıştırılır ve doğrulanır (dosya kimliği yalnızca
  harf/rakam/`-`/`_`, adlar sınırlı, yanıt boyutu sınırlı).
- **Arayüz**: Tercihler › Eşitleme ve yedek › "Google ile giriş yap" →
  tarayıcı → ana parola (Drive'da eşitleme varsa "Katıl") → ilk tur ve ilk
  yedek. Yedekle'ye eşitleme kapalıyken basılırsa önce Google girişi
  önerilir, istenirse dosyaya kaydedilir. Tanıtımın son adımı da Google
  girişidir. Klasör seçmek yalnızca "Klasör seç (Nextcloud, Syncthing)…"
  ile.

## Sonuçlar
- Kullanıcı hiçbir klasör seçmez; hesabını girer, ana parolasını yazar.
- Uygulama, kullanıcı istediğinde Google'a bağlanır (SECURITY.md kural 5'e
  istisna eklendi). İçerik uçtan uca şifreli olduğundan Google yalnızca
  dosya boyutlarını ve zamanlarını görür.
- Google Cloud projesinin (OAuth izin ekranı) bakımı gerekir. İzin ekranı
  "Dahili" (Internal): yalnızca kuruluşun Google Workspace alanındaki
  hesaplar girebilir, inceleme ve 7 günlük test sınırı yoktur. Başka
  hesaplara açmak için izin ekranı "Harici" yapılıp yayına alınmalı.

## Seçilmeyenler
- GNOME Çevrim İçi Hesaplar belirteci: Drive izni yok.
- GVFS ile bağlanan Drive klasörü: güncel Ubuntu'da yok (0.3.17'de denendi).
- `drive.file` izni (Drive'da görünen klasör): kullanıcı klasör görmek
  istemedi; görünür dosyalar silinip bozulabilir.
