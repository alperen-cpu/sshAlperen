# sshAlperen

Ubuntu için hafif, yerel (GTK4 + libadwaita) bir SSH istemcisi. Rust ile
yazıldı; Termius'un düzenini GNOME masaüstüne taşır.

- **Hızlı:** Electron/WebView yok. Terminal motoru VTE (GNOME Terminal'in motoru).
- **Güvenilir:** SSH işini sistemdeki OpenSSH yapar; uygulama kendi SSH ya da
  şifreleme kodunu yazmaz. Parolalar ve anahtarlar yalnızca şifreli kasada durur.
- **Senin ayarların:** `~/.ssh/config` dosyandaki hostlar olduğu gibi listelenir
  (dosyaya hiç yazılmaz); istersen hostları uygulamanın içinde de tutarsın.

## Özellikler

- **Hostlar:** `~/.ssh/config` hostları ve uygulamada eklenen hostlar tek
  ızgarada. Favoriler, gruplar, etiketler, arama; kartları sürükleyerek gruba
  ya da favorilere taşıma. Ekleme ve düzenleme sağdan açılan panelde;
  benzer sunucular "Kopyasını oluştur…" ile hızlıca eklenir. Hostlar
  dosyaya dışa aktarılıp başka bilgisayara ya da ekip arkadaşına taşınır
  (parola ve anahtarlar hariç).
  Sunucunun işletim sistemi bağlanınca algılanır, kartta simgesiyle görünür.
- **Oturumlar:** sekmeler, bölünmüş ekran (sağa/alta), sekmeyi açık oturumun
  kenarına sürükleyerek bölme (önizlemeli), bölmeyi sürükleyip yeniden ayrı
  sekme yapma. Bağlantı koparsa Enter ile yeniden bağlanma. Terminalde
  bul (Ctrl+Shift+F), yazıyı büyüt/küçült (Ctrl+artı/eksi, Ctrl+0).
  Sekmeye çift tıklayıp ad verilir ("canlı db" gibi); sağ tık menüsü.
  Arka plandaki sekmede yeni çıktı varsa mavi nokta; zil (`tput bel`)
  çalarsa pencere arkadayken masaüstü bildirimi.
  Birden çok satır yapıştırılmadan önce metin gösterilip onay istenir;
  çıktıdaki web adresleri Ctrl+tıkla açılır. İstenirse aynı
  hosta açılan sekmeler ve SFTP tek bağlantıyı paylaşır (tercihlerde).
  Her ssh oturumunun ekran dökümü saatleriyle kaydedilir (hangi sunucu,
  ne zaman, ne çalıştırıldı, ne çıktı verdi; tercihlerden kapatılabilir);
  kayıtlar kenar çubuğundaki "Oturum kayıtları" ekranından okunur.
- **Parçacıklar:** sık yazılan komutlar terminalde Ctrl+Shift+S ile tek
  tıkla yazılır; sistem, ağ, Docker, Kubernetes, web sunucusu ve paket
  işleri için hazır komutlar da aynı menüde hazırdır. `{{hedef}}` gibi
  değişkenler seçilince sorulur.
- **SFTP:** iki panelli dosya aktarımı; yerel bilgisayar ya da herhangi bir
  host, sürükle-bırak (dosya yöneticisinden de), aktarım listesi;
  klasörde süzme (Ctrl+F, `*.log` gibi kalıplar), izinleri değiştirme.
- **Kasa ve anahtarlık:** parolalar ve SSH anahtarları ana parolayla
  şifrelenmiş kasada; Ed25519 anahtar üretme, dosyadan ya da metinden içe
  aktarma; hostların diskteki anahtar dosyalarını tek seferde kasaya alma.
  Ana parola istenirse GNOME Anahtarlığı'nda hatırlanır.
- **Eşitleme:** hostlar, gruplar, parçacıklar ve kasa başka bilgisayarlarla
  Google Drive, Nextcloud ya da Syncthing klasörü üzerinden eşitlenir; klasöre
  yalnızca şifreli dosyalar yazılır.
- **Güvenli onaylar:** bilinmeyen sunucunun parmak izi pencerede gösterilir;
  `known_hosts` denetimi hiçbir zaman gevşetilmez.
- **Güncelleme:** yeni sürüm çıkınca pencerenin üstünde haber verir; tek
  tıkla indirir, imzasını doğrular, kurar ve yeniden başlatır.
- Açık/koyu tema sistemi izler; yazı tipi ve kaydırma geçmişi ayarlanabilir.

## Kurulum

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev build-essential pkg-config
make install          # ~/.local altına kurar (sudo gerekmez), uygulama menüsüne ekler
# ya da
make deb && sudo apt install ./target/sshalperen_*.deb
```

Hazır paket: [Sürümler](https://github.com/alperen-cpu/sshAlperen/releases)
sayfasından `.deb` dosyası. Sonraki sürümleri uygulama kendisi kurar
(`.deb` kurulumunda yönetici parolası sorulur; `~/.local` kurulumunda
sorulmaz). Kurmadan denemek için: `cargo run --release`. Kaldırmak için: `make uninstall`
(ayarlar, hostlar ve kasa kalır).

Gereken en düşük sürümler: GTK 4.18, libadwaita 1.8, VTE 0.80 (Ubuntu 26.04).
Sistemde OpenSSH istemcisi (`ssh`, `ssh-keygen`) kurulu olmalı.

## Kullanım

### Hostlar ve bağlanma

Kartı tıkla ya da arama kutusuna (Ctrl+Shift+K) yaz: Enter ilk eşleşen hosta,
eşleşme yoksa yazılan `[user@]host[:port]` adresine bağlanır. Kartın sağ tık
menüsünde "Yan bölmede bağlan", düzenleme, favori ve gruba taşıma var.

Yeni host (Ctrl+Shift+N) adres, kullanıcı, port, anahtar dosyası ve atlama
sunucusuyla uygulamada saklanır. Config hostlarının bağlantı ayarları salt
okunurdur; "Uygulamaya aktar" ile kopyalanıp tamamen düzenlenebilir.

### Kasa ve anahtarlık

İlk kez parola ya da anahtar kaydederken bir ana parola belirlenir. Kasa
açılışta bir kez sorulur; "Bu bilgisayarda hatırla" açıksa sonraki açılışlarda
GNOME Anahtarlığı'ndan kendiliğinden açılır (Anahtarlık menüsünden
unutulabilir). Ana parola unutulursa kasadakiler kurtarılamaz.

Kasadaki parola ya da anahtar ssh'ye komut satırıyla değil, uygulamanın
askpass köprüsüyle ve yalnızca doğru hostun sorusuna verilir. Anahtar
dosyasının izinleri fazla açıksa ya da dosya Windows satır sonlu (`\r\n`) ise
uygulama bunu kendisi çözer: düzeltilmiş kopyayı bellekteki geçici bir dosyayla
ssh'ye verir. Senin dosyana dokunulmaz, bir şey sorulmaz.

### Eşitleme

Tercihler › Eşitleme ve yedek › **Google ile giriş yap**: tarayıcıda hesabını
seçip izin ver, sonra ana parolanı gir. Hostlar, parçacıklar ve kasa Drive'ının
görünmeyen uygulama alanına şifreli gider; her gün yedek de alınır, klasör
seçmezsin (Nextcloud ya da Syncthing kullanıyorsan klasör de seçebilirsin).
Öbür bilgisayarda aynı hesapla girip ilk bilgisayarın ana parolasını girince
listeler birleşir. Sonra her değişiklik birkaç saniye içinde kendiliğinden
eşitlenir; başlıktaki bulut durumu gösterir (yeşil: eşitlendi, mavi: sürüyor,
sarı: kasa kilitli, kırmızı: hata). Aynı kayıt iki yerde değiştiyse son değiştiren kazanır; öbür
sürüm Tercihler › Eşitleme › Çakışmalar'da kalır ve geri alınabilir.

Eşitlenmeyenler: tercihler, oturum kayıtları, `~/.ssh/config` (config
hostlarının favori, grup gibi bilgileri ada göre eşleşir) ve diskteki anahtar
dosyaları (önce kasaya al). Ayrıntı: [ADR 0027](docs/adr/0027-esitleme.md),
[ADR 0028](docs/adr/0028-google-drive.md).

Kaynaktan derlerken Google girişi için Google Cloud Console'dan indirilen
masaüstü istemci dosyasını (`client_secret_*.json`) depo köküne koy; yoksa
yalnızca klasörle eşitleme olur.

### Bölünmüş ekran

Bir oturum sekmesini başlığından tutup açık oturumun üstüne sürükle:
bırakacağın kenar (sağ, sol, üst, alt) önizlenir; bırakınca iki oturum aynı
sekmede yan yana / alt alta olur. Bölmenin üstündeki şeridi tutup sekme
çubuğuna bırakırsan bölme yeniden ayrı sekme olur; başka bir bölmenin
kenarına bırakırsan oraya taşınır. Komutlar ☰ menüsünde ve kısayollarda da var.

### SFTP

Hostlar'ın yanındaki SFTP sekmesinde iki panel vardır. Her panelin üstündeki
yer düğmesinden yerel bilgisayar ya da bir host (config ya da uygulamada
kayıtlı) seçilir. Bağlantı terminal oturumuyla aynı ayarlarla (anahtar,
atlama sunucusu, kasadaki parola) kurulur; parola gibi sorular pencerede
sorulur.

- Öğeleri bir panelden diğerine sürükle ya da dosya yöneticisinden bırak;
  klasörler içindekilerle aktarılır. Hedefte aynı ad varsa "Üzerine yaz /
  Atla / Vazgeç" diye sorulur.
- Değiştirilme zamanı ve izinler korunur (setuid gibi özel bitler hariç).
- Sağ tık: karşı panele kopyala, yeniden adlandır (F2), sil (Delete), yeni
  klasör, yenile (F5). Alt+↑ üst dizin, Ctrl+H gizli dosyalar. Yol çubuğuna
  yol yazıp Enter ile gidilir.
- Alttaki "Aktarımlar" listesi ilerlemeyi ve hızı gösterir; aktarım iptal
  edilebilir, yarım kalan dosya silinir.

## Kısayollar

| Tuş | İşlev |
|---|---|
| Ctrl+Shift+K | Host ara / hızlı bağlan |
| Ctrl+Shift+N | Yeni host |
| Ctrl+Shift+T | Yerel terminal sekmesi |
| Ctrl+Shift+W | Bölmeyi kapat (tek bölmeyse sekmeyi) |
| Ctrl+Shift+E | Ekranı sağa böl (aynı oturum yeni bölmede) |
| Ctrl+Shift+O | Ekranı alta böl |
| Alt+←/→/↑/↓ | Bölmeler arasında gez |
| Ctrl+Alt+Shift+B | Tüm sekmelere yaz (aç/kapat) |
| Ctrl+Shift+R | Yeniden bağlan (bağlantı koptuysa Enter da olur) |
| Ctrl+Shift+C / V | Kopyala / yapıştır (seçmek kopyalar, sağ tık yapıştırır) |
| Ctrl+, | Tercihler |

## Ayarlar ve dosyalar

Tercihler penceresinden (Ctrl+, ya da ☰ menüsü) değiştirilir; değişiklikler
hemen uygulanır ve `~/.config/sshalperen/settings.toml` dosyasına kaydedilir.
Dosya elle de düzenlenebilir:

```toml
[appearance]
color_scheme = "system"   # system | light | dark

[terminal]
font = "JetBrains Mono 11"
scrollback_lines = 10000

[updates]
check = true              # açılışta ve günde bir yeni sürümü denetle

[vault]
auto_lock_minutes = 0     # 0 kapalı; 5, 15, 30, 60: işlem yoksa kasayı kilitle

[sync]                    # Tercihler › Eşitleme yazar; bu bilgisayara özgü
folder = "/home/ben/Drive/sshalperen"
```

| Dosya | İçerik |
|---|---|
| `~/.ssh/config` | Hostların (salt okunur) |
| `~/.config/sshalperen/settings.toml` | Ayarlar |
| `~/.config/sshalperen/hosts.toml` | Uygulamada eklenen hostlar; favori, grup, etiket |
| `~/.config/sshalperen/vault.bin` | Şifreli kasa: parolalar ve anahtarlar |
| `<eşitleme klasörü>/sshalperen-*.sync`, `sshalperen-sync.key` | Şifreli eşitleme dosyaları |

Dizin `0700`, dosyalar `0600`; başkasının yazabildiği dosya kullanılmaz.

Yedek (Tercihler › Eşitleme ve yedek › Yedek) hostları, parçacıkları ve
kasayı tek şifreli dosyada tutar; alındığı andaki ana parolayla açılır.
Eşitleme açıksa yedekler her gün eşitleme klasöründeki `sshalperen-yedekler`
klasörüne kendiliğinden alınır (3 gün saklanır, sonra kendiliğinden silinir), "Geri yükle…" onları
listeler. Eşitleme kapalıysa "Yedekle…" dosya sorar. Geri yüklemeden önce
şu anki hâl `~/.local/share/sshalperen/geri-yukleme-oncesi.bak` olarak saklanır.
Ayrıntılı tehdit modeli: [SECURITY.md](SECURITY.md).

## Geliştirme

```bash
make tools   # bir kez: bacon, cargo-audit, cargo-deny
make         # tüm komutlar
make run     # geliştirme sürümünü çalıştır (kurulu sürümle yan yana)
make check   # iş bitince: biçim + lint + test + duman testi + güvenlik denetimi
make publish # sürüm yayımla: paketle, imzala, GitHub'a yükle
```

Ayrıntılar: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Kod yazmadan önce oku:
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [SECURITY.md](SECURITY.md),
[ROADMAP.md](ROADMAP.md), [docs/adr/](docs/adr/).

## Lisans

GPL-3.0-or-later. Üçüncü taraf simgeler ve lisansları:
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
