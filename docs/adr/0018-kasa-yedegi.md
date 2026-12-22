# ADR 0018: Kasanın yedeklenmesi

- Durum: Kabul edildi
- Tarih: 2026-12-18
- İlgili: ADR 0007 (şifreli kasa).

## Bağlam
Kasa tek bir dosyada (`vault.bin`) duruyor. Disk bozulur ya da dosya silinirse
kasadaki parolalar ve anahtarlar kaybolur; kullanıcı dosyanın yerini bilmek
zorunda kalmadan yedek alabilmeli.

## Karar
- "Kasayı yedekle…" (Anahtarlık'taki kasa menüsü ve Tercihler › Kasa) dosya
  seçiciyle yer sorar (öneri: `sshalperen-kasa-YYYY-AA-GG.bin`) ve kasa
  dosyasını **olduğu gibi** kopyalar (`VaultFile::backup_to`). İçerik
  çözülmez, yeniden şifrelenmez, kilit açık olmak gerekmez: yedek, alındığı
  andaki ana parolayla açılan aynı Argon2id + XChaCha20-Poly1305 dosyasıdır.
- Kopyalanan dosya okunurken kasa dosyası denetimlerinden geçer (sahibi,
  izinleri, boyutu) ve kasa biçiminde olduğu doğrulanır. Kasanın kendisinin
  üstüne yazılmaz.
- Yedek, kullanıcının seçtiği klasöre `0600` izinle, atomik (geçici dosya,
  `fsync`, `rename`) yazılır (`secure_fs::export_private`). Uygulama
  dizini dışında olduğu için klasörün izinlerine dokunulmaz, klasör
  oluşturulmaz; üzerine yazma onayı dosya seçicide alınır.
- Geri yükleme için ayrı düğme yoktur: uygulama kapalıyken yedek
  `~/.config/sshalperen/vault.bin` olarak kopyalanır (DEVELOPMENT/README notu).

## Seçilmeyenler
- Düz metin (TOML/JSON) dışa aktarma: gizli bilgiler şifresiz diske düşerdi
  (SECURITY.md ilke 2).
- Yedeği ayrı bir parolayla yeniden şifrelemek: kendi biçimimizi
  çoğaltır; ana parola zaten kasanın tek anahtarıdır.

## Sonuçlar
- Ana parola sonradan değişse de eski yedek eski parolayla açılır.
- Yedek dosyası, kasanın çalınmasıyla aynı tehdide açıktır; güvenliği ana
  parolanın gücüne bağlıdır.

## Ek (2026-12-18): yedekten geri yükleme
"Yedekten geri yükle…" (Tercihler › Kasa, Anahtarlık kasa menüsü): dosya
seçilir, yedeğin ana parolası sorulur ve yedek o parolayla **açılarak**
doğrulanır; yanlış parola ya da bozuk dosya hiçbir şeyi değiştirmez. Mevcut
kasa silinmez, aynı dizinde `vault.bin.onceki` (`0600`) olarak saklanır;
yedek atomik olarak `vault.bin`in yerine yazılır ve kasa açık kalır. Ana
parola anahtarlıkta hatırlanıyorsa yedeğin parolasıyla güncellenir.

## Ek (2026-12-22): genel yedek, eşitleme klasörüne

Yedek artık yalnızca kasa değil: hostlar, parçacıklar ve kasa tek dosyada
(`store::backup`, `SSHALPB1`). İçerik eşitlemenin anlık görüntüsüdür; geri
yüklerken `domain::sync::apply` ile uygulanır, cihaza özgü olanlar (son
bağlanma, eşitleme anahtarı, numara tohumları) korunur.

- Şifreleme kasanın o anki anahtarı ve başlığıyla (Argon2 ayarları, tuz):
  yedek alırken parola sorulmaz, dosya alındığı andaki ana parolayla açılır.
- Eşitleme açıksa yedekler eşitleme klasöründe `sshalperen-yedekler/`
  altına alınır: her eşitleme turundan sonra son yedek bir günden eskiyse
  kendiliğinden, ya da "Şimdi yedekle" ile; 3 günden eskiler kendiliğinden silinir
  (en yenisi hep kalır, en çok 10). Geri yükleme
  oradaki yedekleri listeler (ya da dosya seçilir). Konum sorulmaz.
- Eşitleme kapalıysa "Yedekle…" dosya sorar.
- Geri yüklemeden önce şu anki hâl veri dizinine
  (`geri-yukleme-oncesi.bak`) yedeklenir. Eşitleme açıksa geri yükleme yerel
  değişiklik sayılır ve öbür bilgisayarlara da gider.
- Eski biçimdeki (yalnızca kasa, `SSHALPV1`) yedekler eskisi gibi geri
  yüklenir.
- Arayüz: Tercihler › Eşitleme ve yedek › Yedek.

