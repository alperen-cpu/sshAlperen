# ADR 0008: Kasadaki parola ve anahtar ssh'ye askpass köprüsüyle verilir

- Durum: Kabul edildi
- Tarih: 2026-12-04
- İlgili: ADR 0007 (kasa), ADR 0001 (taşıma OpenSSH'dir).

## Bağlam
Oturum, VTE içinde çalışan gerçek bir `ssh` sürecidir. Parolayı terminale
"yazmak" terminal akışını okumayı gerektirir (SECURITY.md ilke 6'ya aykırı,
güvenilmez); `sshpass` gibi araçlar parolayı ortamda ya da komut satırında
taşır.

## Karar
### Parola ve anahtar parolası: SSH_ASKPASS
- Kasada bilgisi olan hostun oturumu `SSH_ASKPASS=<uygulamanın kendisi>`,
  `SSH_ASKPASS_REQUIRE=force` ve iki değişkenle başlatılır: uygulamanın
  çalışma dizinindeki Unix soketinin yolu ve oturuma özgü, tahmin edilemez
  bir belirteç. Parolanın kendisi ortamda **yoktur**.
- `ssh` bir şey soracağı zaman yardımcıyı çalıştırır; yardımcı
  (`askpass_helper.rs`, GTK başlatılmaz) soruyu sokete iletir. Uygulama
  (`model/askpass.rs`) bağlananın aynı kullanıcı olduğunu denetler ve
  `domain::askpass::AskpassPlan` kurallarıyla cevaplar:
  - parola yalnızca soru **tam olarak** `user@host's password:` ya da
    `(user@host) …password…` ise verilir; `user` ve `host`, `ssh -G` ile
    `~/.ssh/config` uygulanmış hâliyle çözülür. Atlama sunucusunun ya da adı
    hedefi içeren başka bir hostun sorusu eşleşmez;
  - anahtar parolası yalnızca o oturumun anahtar yolunu (kasadan geçici
    dosya ya da hostun anahtar dosyası, `~` açılmış) soran soruya;
  - her cevap **bir kez** verilir (yanlışsa ikinci deneme kullanıcıya sorulur);
    "Yeniden bağlan" yeniden bir hak verir;
  - bilinmeyen host anahtarı sorusu (`domain::askpass::HostKeyQuestion`)
    uygulamanın onay penceresinde sorulur (host, anahtar türü, kopyalanabilir
    parmak izi); `yes` yalnızca "Güven ve bağlan"a tıklanırsa verilir,
    varsayılan ve Esc "Vazgeç"tir. Bu yüzden **her** ssh oturumu (kasada
    bilgisi olmasa da) köprüye kaydedilir. Değişmiş host anahtarında ssh
    soru sormadan reddeder; bu davranış değişmez;
  - eşleşmeyen her soru "terminalde sor" cevabı
    alır; yardımcı soruyu oturumun terminalinde (`/dev/tty`) sorar, parola
    soruları yazılırken gizlenir. Host anahtarı denetimi gevşetilmez.
- Sekme kapanınca belirteç silinir. Sorular, cevaplar günlüğe yazılmaz.

### Anahtar: geçici dosya
- Kasadaki anahtar, bağlanırken çalışma dizinine (`$XDG_RUNTIME_DIR/
  sshalperen/<pid>/`, bellekte, `0700`) `0600` dosya olarak yazılır ve
  `-i <dosya> -o IdentitiesOnly=yes` ile verilir. Sekme kapanınca, uygulama
  kapanınca silinir; uygulama çökerse bir sonraki açılışta silinir.
- `ssh-agent`e yüklenmez: ajan, anahtarı tüm süreçlere açar ve ömrünü biz
  denetleyemeyiz.

## Sonuçlar
- Oturum sürerken aynı kullanıcı olarak çalışan bir süreç geçici anahtar
  dosyasını okuyabilir ya da belirteçle sokete parola sorabilir (bir kez).
  Aynı kullanıcının süreçleri zaten terminale ve ajana erişebildiği için
  tehdit modeline yeni bir saldırgan eklenmez; dosya ve belirteç yalnızca
  sekme açıkken vardır.
- OpenSSH soru metinlerini değiştirirse parola otomatik verilmez, kullanıcıya
  sorulur (güvenli yönde bozulur). Biçimler OpenSSH 10 ile doğrulandı.

## Ek (2026-12-09): Kullanılamayan anahtar dosyası kendiliğinden çözülür
Hostun anahtar dosyası (`-i`) ssh'nin kullanamayacağı durumdaysa (izinleri
grup/başkalarına açık ya da satır sonları `\r\n`) eskiden uyarı ve
"Anahtarlığa aktar" düğmesi çıkıyordu. Artık soru sorulmaz: dosya okunur,
satır sonları bellekte düzeltilir, kasadaki anahtarlar gibi çalışma dizininde
`0600` geçici dosyaya yazılıp `-i` ile o verilir; sekme kapanınca silinir.

- Kullanıcının dosyası değiştirilmez (`chmod`/dönüştürme yok), kasaya da
  bir şey eklenmez. Kasa kilitliyken de çalışır.
- Yalnızca bu kullanıcıya ait, bağlantı olmayan, en çok 64 KiB, `-----BEGIN `
  ile başlayan dosya kopyalanır; değilse ssh dosyayı kendisi dener.
- Dosya için kasada kayıtlı anahtar parolası geçici dosyanın yoluna verilir.
- Bilinçli seçim: ssh'nin izin denetimi, anahtarın başkalarınca okunmuş
  olabileceğini haber vermek içindir; bu uyarı artık gösterilmez. Kullanıcı
  açıkça uyarı istemedi; kendi dosyasının izinlerini düzeltmek onun işidir.

## Ek (2026-12-17): Anahtar parolası pencerede sorulup kasaya kaydedilir
Kasada parolası olmayan anahtarla bağlanınca ssh soruyu terminalde
soruyordu; girilen parola uygulamaya ulaşmadığı için her bağlantıda yeniden
soruluyordu. Terminale yazılanı yakalamak (tuşları okumak) yerine soru artık
uygulamanın penceresinde sorulur:

- Yalnızca kaydedileceği yer belliyse: kasadaki anahtar (geçici dosyanın
  yolu) ya da hostun anahtar dosyası (`-i`; host kimliği olan oturumlarda)
  ve kasa açıkken. Soru **tam** bu yolun sorusu olmalıdır
  (`AskpassPlan::learn_passphrase`); başka anahtarın sorusu terminale düşer.
- Pencerede "Kasaya kaydet" (varsayılan açık). Kasadaki anahtarın parolası
  anahtara (`VaultKey::passphrase`), dosyanın parolası hostun kimlik
  bilgisine (`Credential::key_passphrase`) yazılır; mevcut parola korunur.
  Düzenleme panelindeki "Anahtar parolası" alanında görünür.
- Kasadaki parola kabul edilmezse ssh tekrar sorar; pencere "kabul
  edilmedi" diyerek açılır, yeni parola eskisinin yerine yazılır.
- "Terminalde yaz" ile vazgeçilirse eskisi gibi terminalde sorulur, hiçbir
  şey kaydedilmez. SFTP'de (terminal yok) "Vazgeç".
- Yardımcı anahtar parolası sorusunda uygulamanın cevabını uzun bekler
  (pencere açık olabilir); uygulama soracak bir şeyi yoksa hemen "terminalde
  sor" der.
- `~/.ssh/config`teki `IdentityFile` ya da varsayılan anahtarlar (oturumda
  `-i` yok): bağlanmadan önce `ssh -G` (parola hedefinin çözüldüğü aynı
  komut) bu hostun `identityfile` satırlarını verir; yalnızca var olan
  dosyalar alınır (en çok 16). Parola bunlardan **birinin tam sorusuna**
  verilir (`AskpassPlan::with_passphrase_any`/`learn_passphrase_any`), bir
  kez; hangisinin sorulduğu önceden bilinmediği için kasada tek parola
  hostun kimlik bilgisindedir (`Credential::key_passphrase`). Başka bir
  yolun sorusu (ör. ajan, `ProxyJump` hostunun anahtarı) terminale düşer.
