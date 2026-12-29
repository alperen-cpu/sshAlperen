# Yapay zekâ erişimi kılavuzu (MCP)

sshAlperen, Claude gibi bir yapay zekâ aracının **seçtiğin sunucularda, senin
onayınla** komut çalıştırmasını ve dosya aktarmasını sağlar. Araç uygulamaya MCP (Model Context
Protocol) ile bağlanır. Özellik varsayılan olarak kapalıdır.

![Onay penceresi](screenshots/yapay-zeka-onay.png)

- [Nasıl çalışır](#nasıl-çalışır)
- [Kurulum](#kurulum)
- [Hemen dene](#hemen-dene)
- [Örnek istekler](#örnek-istekler)
- [Onay ve izinler](#onay-ve-izinler)
- [Dosya aktarımı](#dosya-aktarımı)
- [Root olarak çalıştırma](#root-olarak-çalıştırma)
- [Yasak komutlar](#yasak-komutlar)
- [Sınırlar](#sınırlar)
- [Güvenlik ve gizlilik](#güvenlik-ve-gizlilik)
- [Sorun giderme](#sorun-giderme)
- [Kapatma ve kaldırma](#kapatma-ve-kaldırma)

## Nasıl çalışır

```
Claude  →  sshalperen mcp  →  açık sshAlperen penceresi  →  sunucun
           (küçük köprü)      (onay, ssh, kayıt)
```

Köprüyü araç kendisi başlatır. Karar, bağlantı ve kayıt uygulamadadır; bu
yüzden **sshAlperen açık olmalıdır**. Parolaların ve anahtarların araca gitmez.

## Kurulum

### 1. Uygulamada aç

1. **Tercihler › Yapay zekâ** bölümünde **Yapay zekâ erişimi**ni aç.
2. **İzinli hostlar › Seç…** ile aracın kullanabileceği sunucuları işaretle.
   Araç yalnızca bunları görür. **Tümünü seç** de var; arama yaptıysan yalnızca
   listelenenleri seçer. Sonradan eklediğin host kendiliğinden izinli olmaz.

### 2. Aracını bağla

Kullandığın araca uyan **bir** yolu seç. Örneklerdeki program yolu kurulumuna
göre değişir:

| Kurulum | Program yolu |
|---|---|
| `make install` | `/home/KULLANICI/.local/bin/sshalperen` |
| `.deb` paketi | `/usr/bin/sshalperen` |

#### Claude masaüstü uygulaması

Terminal gerekmez. Sohbette de Code sekmesinin bu bilgisayardaki oturumlarında
da çalışır.

1. Claude'da **Settings › Developer › Edit Config** ile
   `claude_desktop_config.json` dosyasını aç
   (Linux'ta `~/.config/Claude/claude_desktop_config.json`).
2. `mcpServers` içine `sshalperen`i ekle. Dosyada başka ayarlar varsa silme;
   yalnızca bu bölümü ekle:

   ```json
   {
     "mcpServers": {
       "sshalperen": {
         "command": "/home/KULLANICI/.local/bin/sshalperen",
         "args": ["mcp"]
       }
     }
   }
   ```

3. Claude'u tamamen kapatıp yeniden aç.

`~` ve `$HOME` yazma; yolun tamamını ver.

#### Claude Code (terminal)

`claude` komutu kuruluysa: **Tercihler › Yapay zekâ › Komutu kopyala** de,
terminale yapıştır. Kopyalanan komut şuna benzer:

```bash
claude mcp add --scope user sshalperen -- /home/KULLANICI/.local/bin/sshalperen mcp
```

Sonra yeni bir oturum aç. Bağlantıyı denetlemek için:

```bash
claude mcp list
```

Terminal `claude: command not found` diyorsa yalnızca masaüstü uygulaması
kuruludur; yukarıdaki yolu kullan.

#### MCP destekleyen başka bir araç

Aracın MCP ayarına bir **stdio** sunucusu ekle: komut `sshalperen` programının
tam yolu, tek argüman `mcp`.

Araç sshAlperen ile aynı bilgisayarda, aynı kullanıcıyla çalışmalıdır. Bulutta
çalışan oturumlar uygulamaya ulaşamaz.

## Hemen dene

sshAlperen açık, kasan (varsa) kilitsizken araca şunu yaz:

> sshAlperen'deki hostlarımı listele, sonra web-1'de `uptime` çalıştır.

sshAlperen'de onay penceresi açılır. **Bir kez izin ver** dersen sonuç sohbete
gelir. Claude da aracı kullanmadan önce kendi iznini sorabilir; o soru ayrıdır,
sshAlperen'in onayının yerini tutmaz.

## Örnek istekler

- "web-1'in diski neden dolmuş, en büyük klasörleri bul."
- "db sunucusunda bellek ve işlemci durumuna bak, özetle."
- "nginx web-2'de neden başlamıyor? Son günlük satırlarını incele."
- "web-1 ve web-2'deki nginx ayarlarını karşılaştır."
- "Masaüstümdeki `site.tar.gz` dosyasını web-1'de `/srv/app` altına gönder ve aç."
- "web-2'nin nginx hata günlüğünü İndirilenler klasörüme al, içinde sorun ara."
- "Hangi sunucularımda bekleyen güvenlik güncellemesi var? Kurma, yalnızca listele."

İyi sonuç için sunucunun adını yaz ve ne yapılmamasını istediğini söyle ("yalnızca
bak, değiştirme").

## Onay ve izinler

| Düğme | Ne olur |
|---|---|
| **Reddet** | Komut çalışmaz; araca reddettiğin bildirilir. |
| **Bir kez izin ver** / **Gönder** / **İndir** | Yalnızca gördüğün istek yapılır. |
| **15 dk izin ver** | O sunucudaki sonraki komutlar ve dosya aktarımları seçtiğin süre boyunca **sorulmadan** yapılır. Süreyi üstündeki **İzin süresi**nden seç: 15 dk, 1 saat ya da 1 gün. |

- Süreli izin sunucu başınadır: komutta ya da dosyada verebilirsin, ikisini de
  kapsar. Sunucudaki dosyayı değiştirmek de sorulmaz. Yasak komutlar ve
  gönderilemeyen yerler yine kapalıdır. Süre dolunca sonraki istek yeniden sorulur.
- Uzun izin de kasa kilitlenince, uygulama kapanınca ya da **Durdur** deyince
  biter. Kasa otomatik kilitleniyorsa süreyi **Tercihler**'den uzatabilirsin.
- Pencere arkadayken istek gelirse masaüstü bildirimi çıkar ve sen cevap verene
  ya da süre dolana kadar ekranda kalır; tıklayınca uygulama öne gelir.
- 5 dakika cevap vermezsen istek reddedilmiş sayılır.
- İzin düğmeleri pencere açıldıktan kısa süre sonra etkinleşir; yazarken
  yanlışlıkla onaylamazsın.
- Komut çalışırken ya da süreli izin varken pencerenin üstünde bir şerit durur.
  **Durdur** bağlantıyı keser ve bütün süreli izinleri siler.
- Süreli izin; kasa kilitlenince, host izinli listeden çıkınca, adresi değişince,
  özellik ya da uygulama kapanınca da biter.

## Dosya aktarımı

Araç, SFTP ile bu bilgisayardan sunucuya dosya gönderebilir ve sunucudan dosya
alabilir. Onay penceresi iki tarafın tam yolunu gösterir; göndermede dosyanın
boyutunu da yazar.

![Dosya gönderme onayı](screenshots/yapay-zeka-dosya.png)

- Her istek **tek dosyadır**, en çok 1 GB. Klasör için araç önce arşiv yapar
  (`tar`), sonra arşivi aktarır. Hedef klasör var olmalıdır.
- **Gönderirken:** sunucuda aynı adlı dosya varsa dokunulmaz. Araç değiştirmek
  isterse bunu ayrıca belirtir ve pencerede "DEĞİŞTİRİLİR" yazar (süreli izin
  varken pencere açılmaz). Yarıda kalan
  aktarım eski dosyayı bozmaz. Değişen dosyanın izinleri korunur, ama sahibi
  bağlandığın kullanıcı olur.
- **Alırken:** bilgisayarındaki dosyanın üzerine yazılmaz, adı `.` ile başlayan
  dosya ve klasörlere indirilmez. İnen dosyayı yalnızca sen okuyabilirsin ve
  çalıştırılabilir değildir.
- **Gönderilemeyen yerler:** `~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.kube`, tarayıcı
  profilleri, sshAlperen'in kendi dosyaları gibi anahtar ve parola tutan bilinen
  yerler. Liste her gizli dosyayı bilemez (ör. projendeki `.env`); yolu oku.
- Onay beklerken yerel dosya değişirse aktarım yapılmaz.

## Root olarak çalıştırma

Sunucuya normal kullanıcıyla bağlanıp `su` ile root'a geçiyorsan araç da öyle
yapabilir. Parolayı sshAlperen verir; araç görmez.

1. Hostun parolası kasada kayıtlı olsun. Root'a geçerken **aynı parola**
   kullanılır; root parolası farklıysa bu özellik çalışmaz.
2. **Tercihler › Yapay zekâ › İzinli hostlar**'da hostun yanındaki **Root**
   düğmesini aç (başta kapalıdır).
3. Araca root gerektiğini söyle: "nginx ayarını root olarak dene".

![Root onayı](screenshots/yapay-zeka-root.png)

- Root **ayrıca** sorulur; normal izin root'u kapsamaz. Root izni en çok 1
  saattir ve o sürede normal komutlarla dosya aktarımlarını da kapsar.
- Yasak komutlar root'ta da yasaktır. İşlem kaydında hostun yanında `(ROOT)` yazar.
- Parola yanlışsa komut çalışmaz, yeniden denenmez ve root izni silinir.
- Dosya aktarımı root ile yapılmaz: araç dosyayı `/tmp`ye gönderip root
  komutuyla yerine koyabilir.

> [!WARNING]
> Root'ta hatanın bedeli büyüktür. Canlı sunucularda "Bir kez izin ver"i kullan.

## Yasak komutlar

Şunlar sana sorulmadan, süreli izin varken de reddedilir:

- Toplu silme: `rm -r`, `rm -rf`, `find -delete`, `xargs rm`, `rsync --delete`
- Disk ve bölüm: `mkfs`, `fdisk`, `wipefs`, diske yazan `dd`
- Kapatma: `shutdown`, `reboot`, `poweroff`
- Veri: `DROP DATABASE`, `DROP TABLE`, `TRUNCATE`, `FLUSHALL`, Docker birimi
  silme, `kubectl delete`
- Sistem dizinlerinde `chmod -R` / `chown -R`
- Ne çalışacağı görünmeyenler: `curl … | sh`, `rm $X`

Betiğin başında bir kez sabit değerle atanan değişken (`N=/usr/sbin/nginx`)
çözülür, `$N -t` çalışır. `cat > dosya <<'SON'` ile dosyaya yazılan metin komut
sayılmaz; aynı komutta o dosya çalıştırılıyorsa sayılır. `case` dallarının
kalıpları (`*)`) komut sanılmaz, dalların içi denetlenir.

`sudo`, `sh -c`, `docker exec` ve `ssh` içindekiler de yakalanır. Liste ayardan
kapatılamaz; gerekirse komutu kendi terminalinde sen çalıştırırsın.

> [!WARNING]
> Bu bir korkuluktur, tam güvence değildir. Sunucudaki bir betik ya da
> `python -c` ile yapılan silmeyi göremez. Komutu okumadan onaylama; önemli
> sunucularda süreli izin yerine "Bir kez izin ver"i kullan.

## Sınırlar

- **Terminal yoktur:** parola soran `sudo`, `vim`, `top` çalışmaz.
- **Her komut ayrı oturumdur:** `cd` ve değişkenler sonrakine kalmaz; araç
  `cd /srv/app && git status` gibi tek komut yazmalıdır.
- **Süre:** varsayılan 60 saniye, en çok 10 dakika (onay beklemesi hariç).
- **Çıktı:** stdout ve stderr'in her birinden en çok 40 KiB gider; uzunsa ortası
  atlanır.
- **Aynı anda** en çok 5 istek bekler ya da çalışır.
- **Dosya:** her istekte tek dosya, en çok 1 GB; klasör aktarılmaz.
- Açık sekmelerini okuma yoktur.
- Süre dolunca ya da **Durdur** deyince bağlantı kesilir; sunucuda başlamış komut
  yine de sürebilir.

## Güvenlik ve gizlilik

- **Araca giden:** izinli hostların adı ve adresi, onayladığın komutların çıktısı.
  İndirdiği dosyayı da okuyabilir.
  Bunlar aracın sağlayıcısına da ulaşır; gizli veri basan komutları
  (`cat .env` gibi) onaylamadan önce düşün.
- **Araca gitmeyen:** parolalar, anahtarlar, ana parola, izinli olmayan hostlar.
- **Yanıltma:** sunucudaki bir dosya ya da günlük, aracı kandırmaya çalışan metin
  içerebilir. Beklemediğin bir komut görürsen reddet.
- **Kayıt:** sana sorulan her istek, kararın ve sonucu (engellenen yasak
  komutlar da) **Oturum kayıtları**nda "Yapay zekâ
  işlemleri" adıyla durur. Komut metni ve dosya yolları yazılır; çıktı ve dosya içeriği yazılmaz. Kayıt
  yazılamazsa komut da çalışmaz.
- İzinli host listesi bu bilgisayara özgüdür, eşitlenmez.

Ayrıntılı kararlar: [ADR 0029](adr/0029-yapay-zeka-erisimi.md),
[SECURITY.md](../SECURITY.md).

## Sorun giderme

| Gördüğün | Çözüm |
|---|---|
| Araçta `sshalperen` hiç görünmüyor | Aracı tamamen kapatıp aç. JSON'da virgül ya da parantez hatası olmadığını, yolun tam ve doğru olduğunu denetle. |
| `claude: command not found` | Masaüstü uygulaması yolunu kullan ([Kurulum](#claude-masaüstü-uygulaması)). |
| "sshAlperen'e ulaşılamadı" | sshAlperen'i aç, **Yapay zekâ erişimi**nin açık olduğuna bak. İkisi de tamamsa ve sürümün 0.3.22 ya da daha eskiyse güncelle: o sürümler Claude masaüstünden uygulamayı bulamaz. |
| "İzinli host yok" / "Bu host izinli değil ya da yok" | **İzinli hostlar**'dan hostu işaretle. |
| "Kasa kilitli" | Uygulamada kasanın kilidini aç, isteği yinele. |
| "Yasak komut (…)" | Bilinçli engel. Gerekliyse kendi terminalinde çalıştır. |
| "Kullanıcı süresinde cevaplamadı" | Onay penceresi 5 dakika bekler; yeniden iste. |
| "Çıkış kodu: 255" | ssh bağlanamadı. Aynı hostu uygulamada bir sekmede aç; parmak izi ya da parola sorusu varsa orada tamamla. |
| `sudo` parola istiyor | Terminal olmadığı için girilemez. Hostta [Root](#root-olarak-çalıştırma)'u aç ya da komutu kendin çalıştır. |
| "Root'a geçilemedi" | Kasadaki parola root'unkiyle aynı değil ya da kullanıcının `su` yetkisi yok. Terminalde `su - root` ile dene. |
| "Süre doldu" | Araçtan daha uzun süre (en çok 600 sn) ya da daha dar bir komut iste. |
| "Sunucuda bu adla bir dosya var" | Değiştirilmesini istiyorsan araca "üzerine yaz" de; yeniden sorulur. |
| "Bu yer anahtar ya da parola tutar" | Bilinçli engel. Gerekliyse SFTP sekmesinden sen gönder. |
| Araç dosya gönderemediğini söylüyor | sshAlperen 0.3.22 ya da yenisi gerekir. Güncelledikten sonra aracı da yeniden başlat. |
| "Bekleyen çok fazla istek var" | Açık onayları cevapla, sonra yinele. |

Köprünün kendisini denemek için (yolu kendine göre değiştir):

```bash
echo '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' | ~/.local/bin/sshalperen mcp
```

`host_listele`, `komut_calistir`, `dosya_gonder` ve `dosya_al` geçen bir satır görmelisin. Bu yalnızca
programı denetler; hiçbir sunucuya bağlanmaz.

## Kapatma ve kaldırma

- **Geçici:** Tercihler › Yapay zekâ › **Yapay zekâ erişimi**ni kapat. Çalışan
  komutlar durur, izinler silinir, araç artık ulaşamaz.
- **Claude masaüstü uygulaması:** `claude_desktop_config.json` içinden
  `sshalperen` bölümünü sil, Claude'u yeniden aç.
- **Claude Code:**

  ```bash
  claude mcp remove --scope user sshalperen
  ```

## Araç başvurusu

| Araç | Girdi | Sonuç |
|---|---|---|
| `host_listele` | yok | Her satırda kimlik, ad, adres |
| `komut_calistir` | `host` (kimlik), `komut` (en çok 8 KiB), `sure_sn` (1–600, varsayılan 60) | Çıkış kodu, stdout, stderr |
| `dosya_gonder` | `host`, `yerel`, `uzak`, `uzerine_yaz` (varsayılan hayır) | Aktarılan bayt, yollar |
| `dosya_al` | `host`, `uzak`, `yerel` | Aktarılan bayt, yollar |

Dosya yolları tamdır: `/` ya da `~/` ile başlar, dosya adıyla biter.
