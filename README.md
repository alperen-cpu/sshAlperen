<div align="center">

<img src="data/icons/io.github.alperen_cpu.SshAlperen.svg" width="96" alt="sshAlperen simgesi">

# sshAlperen

**Ubuntu için hızlı, yerel ve güvenli SSH istemcisi.**<br>
Termius'un rahatlığı, GNOME'un görünüşü. Electron yok, abonelik yok.

[![Son sürüm](https://img.shields.io/github/v/release/alperen-cpu/sshAlperen?label=s%C3%BCr%C3%BCm&color=14a37c)](https://github.com/alperen-cpu/sshAlperen/releases/latest)
[![Lisans](https://img.shields.io/badge/lisans-GPL--3.0-14a37c)](LICENSE)
![Ubuntu 26.04](https://img.shields.io/badge/Ubuntu-26.04-E95420?logo=ubuntu&logoColor=white)
![GTK4 + libadwaita](https://img.shields.io/badge/GTK4-libadwaita-4A86CF?logo=gnome&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white)

[**⬇ İndir**](https://github.com/alperen-cpu/sshAlperen/releases/latest) ·
[Özellikler](#-özellikler) ·
[Ekranlar](#-ekranlar) ·
[Kurulum](#-kurulum) ·
[Güvenlik](#-güvenlik)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/hosts-dark.png">
  <img src="docs/screenshots/hosts-light.png" width="860" alt="sshAlperen hostlar ekranı">
</picture>

</div>

## ✨ Neden sshAlperen?

| | |
|---|---|
| ⚡ **Hızlı** | Saf GTK4 + libadwaita; terminal motoru GNOME Terminal'inki (VTE). İçinde tarayıcı yok, anında açılır. |
| 🔐 **Güvenli** | SSH işini sistemdeki OpenSSH yapar. Parolalar ve anahtarlar yalnızca ana parolayla şifrelenmiş kasada durur. |
| ☁️ **Her bilgisayarında** | Google ile giriş yap; hostlar, parçacıklar ve kasa uçtan uca şifreli eşitlenir, her gün yedeklenir. |
| 🧩 **Senin düzenin** | `~/.ssh/config` hostların olduğu gibi listelenir; dosyana hiç yazılmaz. |

## 🚀 Özellikler

- 🖥️ **Hostlar:** config'teki ve uygulamada eklenen hostlar tek ızgarada. Favoriler, gruplar, renkli etiketler ve anlık arama var. Kartları sürükleyip gruba taşıyabilir, alan seçimiyle toplu işlem yapabilirsin. Benzer sunucuyu "Kopyasını oluştur…" ile eklersin. Sunucunun işletim sistemi algılanır, kartta simgesiyle görünür. Hostlar dosyaya aktarılıp ekip arkadaşına verilebilir (parola ve anahtar hariç).
- 🪟 **Oturumlar:**
  - Sekmeler; sekmeyi açık oturumun kenarına sürükleyerek bölünmüş ekran.
  - Tüm sekmelere aynı anda yazma; kopan bağlantıda Enter ile yeniden bağlanma.
  - Terminalde arama, yakınlaştırma, sekmeye ad verme.
  - Arka plandaki sekmede yeni çıktı olunca işaret; zil çalınca bildirim.
  - Çok satırlı yapıştırmada önce onay; çıktıdaki adresler Ctrl+tıkla açılır.
  - İstenirse aynı hosta açılan sekmeler ve SFTP tek bağlantıyı paylaşır.
- 📁 **SFTP:** iki panelli dosya aktarımı (yerel ↔ sunucu ya da sunucu ↔ sunucu). Sürükle-bırak, aktarım listesi, `*.log` gibi süzgeçler ve izin düzenleme var.
- ⌨️ **Parçacıklar:** sık kullandığın komutları terminalde Ctrl+Shift+S ile tek tıkla yazarsın. Docker, Kubernetes, systemd, ağ ve paket işleri için hazır komutlar da var. `{{hedef}}` gibi değişkenler seçince sorulur.
- 🔑 **Kasa ve anahtarlık:** parolalar ve SSH anahtarları şifreli kasada. Ed25519 anahtar üretebilir, anahtar içe aktarabilir, hostların diskteki anahtarlarını tek seferde kasaya alabilirsin. Ana parola istenirse GNOME Anahtarlığı'nda hatırlanır.
- ☁️ **Eşitleme ve yedek:** Google ile giriş yap, ana parolanı gir, o kadar. Değişiklikler birkaç saniyede öbür bilgisayarlarına gider. Her gün yedek alınır, yedekler 3 gün saklanır. Nextcloud ya da Syncthing klasörü de kullanılabilir.
- 📜 **Oturum kayıtları:** her ssh oturumunun ekran dökümü saatleriyle tutulur: hangi sunucu, ne zaman, ne çalıştı, ne çıktı verdi.
- 🤖 **Yapay zekâ erişimi (isteğe bağlı):** Claude Code gibi bir araç seçtiğin hostlarda komut çalıştırmayı ve dosya gönderip almayı isteyebilir; isteği görür, onaylar ya da reddedersin. Parolalar ve anahtarlar araca verilmez, her işlem kaydedilir. Varsayılan kapalıdır.
- 🛡️ **Güvenli onaylar:** bilinmeyen sunucunun parmak izi pencerede gösterilir; `known_hosts` denetimi asla gevşetilmez.
- 🔄 **Kendini günceller:** yeni sürüm çıkınca haber verir; tek tıkla indirir, imzasını doğrular ve kurar.
- 🌗 **Açık ve koyu tema:** sistemi izler; yazı tipi ve kaydırma geçmişi ayarlanır.

## 📸 Ekranlar

<table>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/sftp-dark.png">
        <img src="docs/screenshots/sftp-light.png" alt="SFTP ekranı">
      </picture>
      <p align="center"><b>SFTP</b>: iki panel, sürükle-bırak, aktarım listesi</p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/sync-dark.png">
        <img src="docs/screenshots/sync-light.png" alt="Eşitleme tanıtımı">
      </picture>
      <p align="center"><b>Eşitleme</b>: Google ile giriş, uçtan uca şifreli</p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/snippets-dark.png">
        <img src="docs/screenshots/snippets-light.png" alt="Komut parçacıkları">
      </picture>
      <p align="center"><b>Parçacıklar</b>: sık kullanılan komutlar tek tıkla</p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/logs-dark.png">
        <img src="docs/screenshots/logs-light.png" alt="Oturum kayıtları">
      </picture>
      <p align="center"><b>Oturum kayıtları</b>: ne zaman, nerede, ne çalıştı</p>
    </td>
  </tr>
  <tr>
    <td colspan="2">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/prefs-dark.png">
        <img src="docs/screenshots/prefs-light.png" alt="Tercihler">
      </picture>
      <p align="center"><b>Tercihler</b>: görünüm, terminal, kasa, eşitleme ve yedek</p>
    </td>
  </tr>
</table>

<sub>Görüntüler örnek verilerle alındı; GitHub temana göre açık ya da koyu sürümü gösterir.</sub>

## 📦 Kurulum

**Hazır paket (önerilen):** [Sürümler](https://github.com/alperen-cpu/sshAlperen/releases/latest) sayfasından `.deb` dosyasını indirip kur:

```bash
sudo apt install ./sshalperen_*_amd64.deb
```

Sonraki sürümleri uygulama kendisi kurar.

**Gereksinimler:** GTK 4.18, libadwaita 1.8, VTE 0.80 (Ubuntu 26.04) ve OpenSSH istemcisi (`ssh`, `ssh-keygen`).

<details>
<summary><b>Kaynaktan derleme</b></summary>

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev build-essential pkg-config
make install          # ~/.local altına kurar (sudo gerekmez), uygulama menüsüne ekler
# ya da
make deb && sudo apt install ./target/sshalperen_*.deb
```

- `~/.local` kurulumunda güncelleme yönetici parolası sormaz, `.deb` kurulumunda sorar.
- Kurmadan denemek için: `cargo run --release`.
- Kaldırmak için: `make uninstall`. Ayarlar, hostlar ve kasa yerinde kalır.

Google ile eşitleme için Google Cloud Console'dan indirilen masaüstü OAuth
istemci dosyasını (`client_secret_*.json`) derlemeden önce depo köküne koy.
Dosya yoksa yalnızca klasörle eşitleme olur.

</details>

## 🧭 Kullanım

<details>
<summary><b>Hostlar ve bağlanma</b></summary>

Kartı tıkla ya da arama kutusuna yaz (Ctrl+Shift+K). Enter ilk eşleşen hosta
bağlanır; eşleşme yoksa yazdığın `[user@]host[:port]` adresine bağlanır. Kartın
sağ tık menüsünde "Yan bölmede bağlan", düzenleme, favori ve gruba taşıma var.

Yeni host (Ctrl+Shift+N) adres, kullanıcı, port, anahtar ve atlama sunucusuyla
uygulamada saklanır. Config hostlarının bağlantı ayarları salt okunurdur;
"Uygulamaya aktar" ile kopyalanıp düzenlenebilir.

</details>

<details>
<summary><b>Kasa ve anahtarlık</b></summary>

İlk kez parola ya da anahtar kaydederken bir ana parola belirlersin. Kasa
açılışta bir kez sorulur. "Bu bilgisayarda hatırla" açıksa sonraki açılışlarda
GNOME Anahtarlığı'ndan kendiliğinden açılır; bunu Anahtarlık menüsünden
unutturabilirsin. Ana parola unutulursa kasadakiler kurtarılamaz.

Kasadaki parola ya da anahtar ssh'ye komut satırıyla verilmez; uygulamanın
askpass köprüsüyle ve yalnızca doğru hostun sorusuna verilir. Anahtar
dosyasının izinleri fazla açıksa ya da dosya Windows satır sonluysa (`\r\n`)
uygulama bunu kendisi çözer: düzeltilmiş kopyayı bellekteki geçici bir dosyayla
ssh'ye verir. Senin dosyana dokunulmaz, sana bir şey sorulmaz.

</details>

<details>
<summary><b>Eşitleme ve yedek</b></summary>

Tercihler › Eşitleme ve yedek › **Google ile giriş yap**. Tarayıcıda hesabını
seç, izin ver, sonra ana parolanı gir. Hostlar, parçacıklar ve kasa bu
bilgisayarda şifrelenir ve Drive'ının görünmeyen uygulama alanına gider.
Uygulama Drive'daki öbür dosyalarını göremez.

Öbür bilgisayarda aynı hesapla giriş yapıp ilk bilgisayarın ana parolasını
yazınca listeler birleşir. Sonra her değişiklik birkaç saniyede eşitlenir.

Başlıktaki bulut durumu gösterir: 🟢 eşitlendi · 🔵 sürüyor · 🟡 kasa kilitli ·
🔴 hata. Aynı kayıt iki yerde değiştiyse son değiştiren kazanır; öbür sürüm
Çakışmalar listesinde kalır ve geri alınabilir.

Her gün genel yedek alınır. Yedekler 3 gün saklanıp kendiliğinden silinir; en
yenisi hep kalır. "Geri yükle…" kayıtlı yedekleri listeler. Geri yüklemeden
önce şu anki hâl `~/.local/share/sshalperen/geri-yukleme-oncesi.bak` olarak
saklanır.

Nextcloud ya da Syncthing kullanıyorsan Google yerine bir klasör seçebilirsin.

Eşitlenmeyenler: tercihler, oturum kayıtları, `~/.ssh/config` ve diskteki
anahtar dosyaları (önce kasaya al). Config hostlarının favori, grup gibi
bilgileri ada göre eşleşir. Ayrıntı: [ADR 0027](docs/adr/0027-esitleme.md),
[ADR 0028](docs/adr/0028-google-drive.md).

</details>

<details>
<summary><b>Bölünmüş ekran</b></summary>

Bir oturum sekmesini başlığından tutup açık oturumun üstüne sürükle. Bırakacağın
kenar (sağ, sol, üst, alt) önizlenir; bırakınca iki oturum aynı sekmede yan yana
ya da alt alta olur.

Bölmenin üstündeki şeridi sekme çubuğuna bırakırsan bölme yeniden ayrı sekme
olur; başka bir bölmenin kenarına bırakırsan oraya taşınır. Komutlar ☰
menüsünde ve kısayollarda da var.

</details>

<details>
<summary><b>SFTP</b></summary>

Her panelin üstündeki yer düğmesinden yerel bilgisayarı ya da bir hostu
seçersin. Bağlantı terminal oturumuyla aynı ayarlarla (anahtar, atlama sunucusu,
kasadaki parola) kurulur; parola gibi sorular pencerede sorulur.

- Öğeleri panelden panele ya da dosya yöneticisinden sürükle; klasörler
  içindekilerle aktarılır. Hedefte aynı ad varsa "Üzerine yaz / Atla / Vazgeç"
  diye sorulur.
- Değiştirilme zamanı ve izinler korunur (setuid gibi özel bitler hariç).
- Sağ tık menüsü: karşı panele kopyala, yeniden adlandır (F2), sil (Delete),
  yeni klasör, yenile (F5).
- Gezinme: Alt+↑ üst dizin, Ctrl+H gizli dosyalar, Ctrl+F süz. Yol çubuğuna
  yol yazıp Enter ile gidilir.
- "Aktarımlar" listesi ilerlemeyi ve hızı gösterir. Aktarım iptal edilebilir;
  yarım kalan dosya silinir.

</details>

### Yapay zekâ erişimi

1. Tercihler › Yapay zekâ › "Yapay zekâ erişimi"ni aç, "İzinli hostlar"dan
   aracın kullanabileceği hostları seç ("Tümünü seç" de var).
2. Aracını bağla: Claude Code'da "Komutu kopyala" de ve terminalde bir kez
   çalıştır. Claude masaüstü uygulaması ve başka araçlar için
   [kılavuza](docs/YAPAY-ZEKA.md#kurulum) bak.
3. Araç komut istediğinde pencerede görürsün: **Reddet**, **Bir kez izin ver**
   ya da süreli izin (**15 dk**, **1 saat**, **1 gün**). "Durdur" çalışan komutu keser, izinleri siler.

- Uygulama açık, kasa (varsa) kilitsiz olmalı.
- Dosya da gönderip alabilir (tek dosya, en çok 1 GB). Süreli
  izin komutları da dosyaları da kapsar. `~/.ssh` ve kasa gibi yerlerden dosya gönderilemez,
  bilgisayarındaki dosyanın üzerine yazılmaz.
- Root'a `su` ile geçilen sunucularda, izinli hostun **Root** düğmesini açarsan
  araç root olarak da çalışabilir: kasadaki parolayı uygulama verir, araç görmez.
  Root ayrıca sorulur ([ayrıntı](docs/YAPAY-ZEKA.md#root-olarak-çalıştırma)).
- `rm -rf`, disk biçimleme, sunucuyu kapatma ve veritabanı silme gibi komutlar
  sana sorulmadan reddedilir. Bu bir korkuluktur; süreli izni yine dikkatli ver.
- Komutların çıktısı araca, dolayısıyla onun sağlayıcısına gider.
- İşlemler "Oturum kayıtları"nda "Yapay zekâ işlemleri" adıyla durur.

Örnek istekler, sınırlar ve sorun giderme: **[Yapay zekâ erişimi kılavuzu](docs/YAPAY-ZEKA.md)**.

## ⌨️ Kısayollar

| Tuş | İşlev |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>K</kbd> | Host ara / hızlı bağlan |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd> | Yeni host |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> | Yerel terminal sekmesi |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> | Parçacıklar |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>E</kbd> / <kbd>O</kbd> | Ekranı sağa / alta böl |
| <kbd>Alt</kbd>+<kbd>←</kbd> <kbd>→</kbd> <kbd>↑</kbd> <kbd>↓</kbd> | Bölmeler arasında gez |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>W</kbd> | Bölmeyi kapat (tek bölmeyse sekmeyi) |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>B</kbd> | Tüm sekmelere yaz (aç/kapat) |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> | Terminalde bul |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>R</kbd> | Yeniden bağlan (bağlantı koptuysa Enter da olur) |
| <kbd>Ctrl</kbd>+<kbd>+</kbd> / <kbd>−</kbd> / <kbd>0</kbd> | Yazıyı büyüt / küçült / sıfırla |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd> / <kbd>V</kbd> | Kopyala / yapıştır (seçmek kopyalar, sağ tık yapıştırır) |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Tercihler |

## 🔒 Güvenlik

- SSH bağlantısını sistemdeki **OpenSSH** kurar; uygulama kendi SSH ya da şifreleme kodunu yazmaz.
- Parolalar ve anahtarlar **Argon2id + XChaCha20-Poly1305** ile şifreli kasada durur; ssh'ye yalnızca askpass köprüsüyle verilir.
- Eşitleme ve yedek dosyaları **bu bilgisayarda şifrelenir**. Google yalnızca dosya adlarını, boyutlarını ve zamanlarını görür.
- Telemetri yok. `known_hosts` denetimi asla gevşetilmez, `~/.ssh/config`e yazılmaz.
- Güncellemeler imzalıdır; imza tutmazsa hiçbir şey kurulmaz.

Ayrıntılı tehdit modeli: [SECURITY.md](SECURITY.md).

<details>
<summary><b>Ayarlar ve dosyalar</b></summary>

Ayarlar Tercihler penceresinden (<kbd>Ctrl</kbd>+<kbd>,</kbd> ya da ☰ menüsü)
değiştirilir. Değişiklikler hemen uygulanır ve
`~/.config/sshalperen/settings.toml` dosyasına kaydedilir; dosya elle de
düzenlenebilir:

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
```

| Dosya | İçerik |
|---|---|
| `~/.ssh/config` | Hostların (salt okunur) |
| `~/.config/sshalperen/settings.toml` | Ayarlar |
| `~/.config/sshalperen/hosts.toml` | Uygulamada eklenen hostlar; favori, grup, etiket |
| `~/.config/sshalperen/vault.bin` | Şifreli kasa: parolalar, anahtarlar, Google oturumu |
| `~/.local/share/sshalperen/oturum-kayitlari/` | Oturum kayıtları |

Dizin `0700`, dosyalar `0600`; başkasının yazabildiği dosya kullanılmaz.

</details>

## 🛠️ Geliştirme

```bash
make tools   # bir kez: bacon, cargo-audit, cargo-deny
make         # tüm komutlar
make run     # geliştirme sürümünü çalıştır (kurulu sürümle yan yana)
make check   # iş bitince: biçim + lint + test + duman testi + güvenlik denetimi
make publish # sürüm yayımla: paketle, imzala, GitHub'a yükle
```

Kod yazmadan önce oku: [ARCHITECTURE.md](docs/ARCHITECTURE.md) ·
[DEVELOPMENT.md](docs/DEVELOPMENT.md) · [SECURITY.md](SECURITY.md) ·
[ROADMAP.md](ROADMAP.md) · [Mimari kararlar](docs/adr/)

## 📄 Lisans

[GPL-3.0-or-later](LICENSE). Üçüncü taraf simgeler ve lisansları:
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

<div align="center">
<br>
<sub>Ubuntu için ❤️ ile yapıldı.</sub>
</div>
