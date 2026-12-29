# Güvenlik

## Açık bildirimi

Güvenlik açıklarını herkese açık issue olarak değil, GitHub'ın
**"Report a vulnerability"** (özel bildirim) özelliğiyle bildirin.

## Tehdit modeli

**Korunan varlıklar:** SSH kimlik bilgileri (anahtarlar, parolalar), sunuculara
erişim, kullanıcının config dosyaları.

| Tehdit | Önlem |
|---|---|
| Config dosyasında ya da arama kutusunda `-oProxyCommand=…` gibi seçenek enjeksiyonu | Tüm girdiler doğrulanmış tiplerden geçer (`-` ile başlayan, boşluk/kontrol karakteri içeren değer temsil edilemez); hedef her zaman `--` ayracından sonra gelir; kullanıcı ve port ayrı argümanlardır. Komutlar kabuksuz, doğrudan çalıştırılır |
| `PATH` ele geçirilerek sahte `ssh` çalıştırılması | `ssh` mutlak yolla çalıştırılır; önce `/usr/bin`, `/bin` aranır |
| Sahte `$SHELL` | Yalnızca `/etc/shells` içinde listelenen mutlak yol kabul edilir |
| Aynı makinedeki başka kullanıcının ayar dosyalarını okuması/değiştirmesi | Dizin `0700`, dosyalar `0600`; başkasına ait ya da başkalarınca yazılabilir dosya reddedilir |
| Yarım yazılmış/bozuk ayar dosyası | Atomik yazma (geçici dosya + `fsync` + `rename`); hatalı dosya üzerine yazılmaz |
| Kötü niyetli/bozuk config ile kaynak tüketme | Okuma boyut sınırı, `Include` derinlik sınırı |
| Kayıtlı hostta anahtar yolu ya da atlama sunucusu üzerinden seçenek enjeksiyonu | `IdentityFile` tam yol olmalı (`/` ya da `~/`), `JumpHosts` her parçası adres olarak doğrulanıp yeniden yazılır; ikisi de ayrı argüman, `--` ayracından önce |
| İşletim sistemi algılamasında kötü niyetli sunucu çıktısı | Çıktı 16 KiB ile sınırlı, yalnızca bilinen adlarla eşleştirilir, gösterilmez/saklanmaz; süreç 20 sn'de sonlanır (ADR 0006) |
| Algılama için açılan ssh paylaşım soketinin kötüye kullanılması | Soket `$XDG_RUNTIME_DIR/sshalperen` (`0700`) altında, rastgele adlı, `0600`; yalnızca algılama gerekirken ve oturum sürerken var (`ControlPersist=no`); `XDG_RUNTIME_DIR` yoksa açılmaz. Aynı kullanıcının süreçleri kullanabilir (ADR 0006 eki) |
| Kasa dosyasının çalınması | Argon2id (64 MiB, 3 tur) + XChaCha20-Poly1305; başlık doğrulanır, değiştirilmiş dosya açılmaz; KDF ayarları sınırlı. Güvenlik ana parolanın gücüne bağlıdır (en az 8 karakter) |
| Açık bırakılan uygulamadan kasanın kullanılması | İsteğe bağlı otomatik kilit (5 dk – 1 saat): tuş/tıklama/kaydırma olmayınca içerik bellekten silinir; açmak için ana parola sorulur. Yalnızca işlem zamanı tutulur, tuşlar okunmaz (ADR 0017) |
| Kasa yedeğinden bilgi sızması | Yedek, kasa dosyasının şifreli kopyasıdır (çözülmez, düz metin dışa aktarma yok); kullanıcının seçtiği yere `0600`, atomik yazılır (ADR 0018) |
| Açık bırakılan uygulamada ana parolanın değiştirilmesi | Yeni parola için şu anki ana parola da sorulur; diskteki kasa onunla açılarak doğrulanır |
| Hatırlanan ana parolanın okunması | İsteğe bağlı (kilit açma penceresinde "Bu bilgisayarda hatırla"); yalnızca GNOME Anahtarlığı'nda (Secret Service, şifreli oturumla) durur, uygulama dosyalarında değil. Anahtarlık kullanıcının giriş parolasıyla şifrelidir; oturum açıkken aynı kullanıcının süreçleri okuyabilir (kapsam dışı ile aynı sınır). Anahtarlıktan "unut" ile silinir (ADR 0010) |
| Parolanın yanlış hosta verilmesi (atlama sunucusu, benzer adlı host) | Soru `ssh -G` ile çözülen `user@host` ile **tam** eşleşmeli; her cevap bir kez; eşleşmeyen sorular kullanıcıya terminalde sorulur (ADR 0008) |
| Anahtar parolasının yanlış anahtar için kaydedilmesi ya da sızması | Pencerede yalnızca oturumun bildiği anahtar yolunun **tam** sorusu sorulur; parola yalnızca kasaya yazılır, kullanıcı "Kasaya kaydet"i kapatabilir; terminal girdisi okunmaz (ADR 0008 eki) |
| Parolanın `ps`/ortam/günlükte görünmesi | Parola ortamda ve komut satırında yoktur; yalnızca belirteç vardır. Askpass soketi `0700` dizinde, bağlananın kullanıcı kimliği denetlenir; sorular ve cevaplar günlüğe yazılmaz |
| Diskteki anahtarı kasaya alırken yanlış dosyanın ya da parolanın kullanılması | Dosya en çok 64 KiB, `ssh-keygen` ile doğrulanır; parola yalnızca o dosyayı kullanan hostta kayıtlıysa denenir ve doğruysa anahtara yazılır; önizlemede her dosya sonucuyla gösterilir, onaysız bir şey yazılmaz; diskteki dosyaya ve `~/.ssh/config`e dokunulmaz (ADR 0026) |
| Google oturumunun çalınması ya da Drive'daki verinin okunması | Giriş sistem tarayıcısında Google'ın sayfasında (parola uygulamaya gelmez); PKCE ve rastgele `state`, dönüş yalnızca `127.0.0.1` rastgele kapıda; yalnızca `drive.appdata` izni (kullanıcının öbür dosyaları görülmez). Yenileme belirteci kasada, erişim belirteci yalnızca bellekte; günlüğe yazılmaz. Drive'a giden her dosya eşitleme anahtarıyla ya da kasa anahtarıyla şifreli; Google yanıtları `domain::gdrive`te doğrulanır, boyutları sınırlı (ADR 0028) |
| Kasadan çıkarılan anahtarın diskte kalması | Geçici dosya `$XDG_RUNTIME_DIR` (bellekte) altında `0600`; sekme/uygulama kapanınca, çökmeden sonra açılışta silinir (ADR 0008) |
| SFTP'de kötü niyetli sunucu (`../` içeren ad, dev paket, bağlantı döngüsü) | Paket boyu ve kayıt sayısı sınırlı; yerele yazılacak ad `/`, `.`, `..`, NUL içeremez (atlanır); gösterilen adlarda denetim karakterleri temizlenir; bağlantılı dizinler izlenmez, derinlik sınırlı; indirilen dosya `0600` geçici adla yazılıp bitince taşınır, özel izin bitleri (setuid vb.) uygulanmaz (ADR 0011) |
| SFTP'de yerelde açılan dosyanın kendiliğinden çalışması ya da sızması | Kopya bellekteki `0700` dizinde `0600`, çalıştırılamaz; açacak uygulama her seferinde sorulur; kapanışta silinir. Sunucuya geri yazmadan önce oradaki dosyanın değişip değişmediğine bakılır (ADR 0019) |
| Anahtarı sunucuya yüklerken uzak komut ya da dosya bozma | Kabuk/komut yok: SFTP ile `~/.ssh` (`0700`) ve `authorized_keys`; satır doğrulanır (bilinen tür, base64, seçenek öneki yok), varsa eklenmez, yoksa yalnızca sona eklenir, içerik kısaltılmaz; yalnızca genel anahtar gider (ADR 0020) |
| SFTP bağlantısında parola sorusu | Terminal yok: kasanın cevaplamadığı sorular uygulama penceresinde sorulur, cevap yalnızca o soruya gider ve saklanmaz; askpass yardımcısı terminale düşmez (ADR 0011) |
| Sahte güncelleme (ele geçirilmiş GitHub hesabı/sürüm sayfası, araya giren saldırgan) | Her dosya `ssh-keygen -Y sign` ile imzalı; ortak anahtar programa gömülü, doğrulama sistemdeki `ssh-keygen -Y verify` ile (ad alanı `sshalperen-release`). İmza tutmazsa hiçbir şey kurulmaz. Dosya adresi yalnızca bu deponun `releases/download/v<sürüm>/` yolu olabilir; yanıt ve indirme boyutu sınırlı (ADR 0012) |
| Güncellemenin programı bozması/yarım kalması | Kullanıcı kurulumunda aynı dizinde geçici dosya + `fsync` + `rename`; bağlantı ya da başkasına ait dosya değiştirilmez. `.deb` kurulumunda `pkexec apt-get` (yönetici onayı sistem penceresinde) (ADR 0012) |
| Erişilebilirlik yoklamasının sunucuda saldırı gibi görünmesi ya da bilgi sızdırması | Yalnızca TCP bağlantısı kurulup kapatılır; veri, kullanıcı adı, anahtar gönderilmez; 10 dakikada bir, en çok 16 eşzamanlı, 5 sn zaman aşımı. Proxy/atlama sunucusu arkasındaki hostlara bakılmaz, sistem proxy'si kullanılmaz; adres doğrulanmış tipten geçer. Sonuç diske/günlüğe yazılmaz. Tercihlerden kapatılabilir (ADR 0014) |
| Port yönlendirme kuralıyla seçenek enjeksiyonu ya da ağa açık dinleyici | Kural doğrulanmış tiplerden (port, `Hostname`) kurulur, tek argüman ve `--`dan önce; dinleme adresi verilemez (yalnızca bu bilgisayar); yalnızca terminal oturumunda (ADR 0022) |
| Sekmeler arası paylaşılan ana bağlantının kötüye kullanılması | Tercihle açılır (varsayılan kapalı); soket ADR 0006'daki gibi `0700` dizinde, rastgele adlı; son oturumdan 60 sn sonra ya da uygulama kapanınca (`ssh -O exit`) kapanır (ADR 0023) |
| Otomatik oturum kayıtlarından gizli bilgi sızması | Kullanıcının isteğiyle varsayılan açık, tercihte uyarı ve kapatma anahtarı; dizin `0700`, dosya `0600` ve `O_EXCL`/`NOFOLLOW`; dosya adı yalnız güvenli karakterler; dosya başına 64 MB; saklama süresi dolanlar silinir, temizlik yalnız kendi adlandırdığı düz dosyalara dokunur (ADR 0024) |
| Panodan yanlışlıkla çok satır yapıştırıp sunucuda komut çalıştırma | Birden çok satırlı yapıştırmada (sağ tık, Ctrl+Shift+V, Shift+Insert) metnin özeti gösterilir ve onay istenir; varsayılan açık, tercihten kapatılır (`domain::paste`) |
| Sunucu çıktısındaki sahte/zararlı bağlantı | Yalnızca `http`/`https` adresleri eşlenir ve yalnızca Ctrl+tıkla açılır; açmadan önce şema, uzunluk ve kontrol karakteri yeniden denetlenir (`domain::terminal_links`); OSC 8 gizli bağlantıları kapalı |
| Paylaşılan host dosyasından zararlı değer (ör. `-oProxyCommand=…` adres) | İçe aktarılan her alan form doğrulamasından geçer, geçersiz host atlanır; dosya türü/sürümü/boyutu denetlenir, önce özet ve onay. Dışa aktarılan dosyada parola/anahtar yok (ADR 0025) |
| Komut parçacığıyla terminale kaçış dizisi ya da gizli bilgi sızması | Parçacık komutu satır sonu ve sekme dışında denetim karakteri içeremez (ESC, NUL…); terminale kullanıcı yazmış gibi gider, uygulama çalıştırmaz. Parçacıklar şifrelenmez: form ve liste "parola yazma" uyarısını gösterir (ADR 0015) |
| Yayın (tüm bölmelere yaz) açıkken yanlış sunucuda komut | Varsayılan yalnızca seçili sekmenin bölmeleri; "tüm sekmelere yaz" ayrı ve açıkça seçilir, saklanmaz. Açıkken bölmeler turuncu çerçeveli, şerit kaç oturuma gittiğini söyler; tek bölme/oturum kalınca kapanır (ADR 0015 ve eki) |
| Oturum listesinin (`sessions.toml`) bilgi vermesi ya da kendiliğinden bağlanma | Yalnızca hedefler (host kimliği/adres), içerik ve gizli bilgi yok; `0600`; okunan değerler yeniden doğrulanır; geri açma yalnızca kullanıcı isteyince ve normal bağlanma yolundan (ADR 0016) |
| Uzak sunucudan gelen kötü niyetli terminal kaçış dizileri | Terminal motoru VTE (GNOME Terminal ile aynı, sürekli bakımı yapılan kod) |
| Tedarik zinciri | Sabitlenmiş `Cargo.lock`, `cargo-deny` (açıklar, lisanslar, yalnızca crates.io), `cargo-audit`; ikisi de `make check` içinde |
| Yapay zekâ aracının (ya da onu yanıltan sunucu çıktısının) istenmeyen komut çalıştırması | Varsayılan kapalı; host ayrıca izinli olmalı, kasa açık olmalı, her komut pencerede onaylanır (ya da o hosta seçilen süreyle: 15 dk, 1 saat, 1 gün). Görünmeyen/yön değiştiren karakterli komut reddedilir: onayda görülen, çalışandır. `rm -rf`, disk biçimleme gibi yasak komutlar onaya sunulmadan, süreli izinde de reddedilir (`domain::danger`; korkuluktur, sandbox değil). Şeritteki "Durdur" hepsini keser; karar ve sonuç kayda yazılır, yazılamazsa komut çalışmaz (ADR 0029) |
| Yapay zekâ aracının root yetkisini kötüye kullanması ya da root parolasını öğrenmesi | Root host başına ayrıca açılır, ayrı onaylanır (en çok 1 saat), kayda `(ROOT)` yazılır. Kasadaki parola yalnızca `su` sorunca, bir kez, bağlantının içinden verilir; argv'ye, kayda, araca giden çıktıya girmez; yanlışsa izin silinir (`domain::ai_root`, ADR 0029 eki). Uzak kullanıcının `~/.bashrc`sini değiştirebilen `su`yu taklit edebilir |
| Yapay zekâ aracının dosya sızdırması ya da bilgisayara zararlı dosya koyması | Aktarım iki tam yolla onaylanır (ya da o hosta seçilen süreyle: 15 dk, 1 saat, 1 gün); süreli izinde de anahtar/parola tutan bilinen yerler gönderilemez; indirme üzerine yazmaz, gizli adlara yazmaz, `0600`dır (`domain::ai_files`, ADR 0029 eki) |
| Yapay zekâ köprüsünden parola/anahtar ya da host listesi sızması | Köprü yalnızca izinli hostların adını/adresini ve onaylanan komutun çıktısını alır; parola ve anahtar askpass yolundan yalnızca ssh'ye gider. Soket `0700` dizinde, bağlananın kullanıcı kimliği denetlenir, özellik kapalıyken yoktur (ADR 0029) |
| Bellek güvenliği | Rust; çekirdek crate'lerde `#![forbid(unsafe_code)]` |

**Kapsam dışı:** kullanıcı hesabının ya da root'un ele geçirilmesi (aynı
kullanıcı olarak çalışan bir süreç, kilit açıkken kasanın içeriğine erişebilir), OpenSSH'ın
kendisindeki açıklar (Ubuntu güncellemeleriyle kapanır).

## Değişmez ilkeler

1. **Kendi kriptomuzu yazmayız.** SSH protokolü, anahtar doğrulama ve
   `known_hosts` kontrolü sistemdeki OpenSSH'a aittir (ADR 0001).
2. **Parola ve özel anahtar yalnızca şifreli kasada durur** (ADR 0007):
   ana paroladan Argon2id, içerik XChaCha20-Poly1305 (RustCrypto). Ana parola
   uygulama dosyalarında saklanmaz; kullanıcı isterse yalnızca GNOME
   Anahtarlığı'nda hatırlanır (ADR 0010). Kasa kilitliyken içerik bellekte yoktur. Kasadaki bilgiler
   ssh'ye ortam ya da komut satırıyla değil askpass köprüsüyle, yalnızca
   doğru hostun sorusuna ve bir kez verilir (ADR 0008). Başka hiçbir dosyada
   gizli bilgi yoktur.
3. **`~/.ssh/config`e yazmayız**; yalnızca okuruz (ADR 0004). Arayüzden
   eklenen hostlar uygulamanın kendi `hosts.toml` dosyasında, yalnızca
   doğrulanmış adres/kullanıcı/port olarak tutulur (ADR 0005).
4. Host anahtarı kontrolünü gevşeten seçenekleri (`StrictHostKeyChecking=no`,
   `UserKnownHostsFile=/dev/null` vb.) uygulama **hiçbir zaman** eklemez.
5. Telemetri yoktur. Uygulama, kullanıcının açtığı SSH bağlantıları dışında
   ağa çıkmaz. Tek istisna, açık bir bağlantının hostuna yapılan etkileşimsiz
   işletim sistemi algılamasıdır (sabit komut; oturumun kendi bağlantısı
   paylaşılır, olmazsa `BatchMode`; ADR 0006) ve GitHub'a yapılan sürüm
   denetimidir (yalnızca `User-Agent: sshAlperen/<sürüm>` gider; tercihlerden
   kapatılabilir; indirilen güncelleme imzası doğrulanmadan kurulmaz; ADR 0012)
   ve kartlardaki erişilebilirlik noktası için hostun SSH portuna kurulan
   veri göndermeyen TCP bağlantısıdır (proxy arkasındaki hostlara bakılmaz;
   tercihlerden kapatılabilir; ADR 0014) ve kullanıcı "Google ile giriş yap"
   dediyse Google'a yapılan eşitleme/yedek istekleridir (yalnızca
   `drive.appdata` izni; içerik eşitleme ya da kasa anahtarıyla şifreli;
   ADR 0028). Kullanıcı yapay zekâ erişimini açtıysa, onayladığı komutlar için
   de SSH bağlantısı açılır; çıktı yerel soketten isteyen araca verilir
   (ADR 0029).
6. Günlüklere terminal içeriği, parola, anahtar yazılmaz. Terminal içeriği
   yalnızca kullanıcı "Oturum çıktısını kaydet…" ya da "Oturumu sürekli
   kaydet…" deyince, seçtiği dosyaya (`0600`) yazılır; sürekli kayıt
   sürerken sekmede `⏺` görünür (ADR 0021 ve eki). Kullanıcı tercihlerde
   "Oturumları kaydet" açıkken (varsayılan açık, kapatılabilir) ssh
   oturumlarının ekran dökümü `~/.local/share/sshalperen/oturum-kayitlari/` altına (`0700`
   dizin, `0600` dosya) yazılır ve saklama süresi dolunca silinir (ADR 0024).
7. `unsafe` yalnızca gtk-rs makrolarının ürettiği bağlama kodunda bulunur
   (`app` crate'i); elle `unsafe` yazılmaz.
