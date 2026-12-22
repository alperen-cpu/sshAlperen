# ADR 0026: Diskteki anahtar dosyalarını kasaya alma

- Durum: Kabul edildi
- Tarih: 2026-12-22
- İlgili: ADR 0004 (config tek kaynak), ADR 0007 (şifreli kasa), ADR 0008
  (kasadaki bilgilerin ssh'ye verilmesi).

## Bağlam
Toplu aktarılan hostların çoğu anahtarı yalnızca **yolla** biliyor
(`IdentityFile ~/.ssh/id_ed25519`). Anahtar o bilgisayara bağlı kalıyor:
başka cihaza (ileride eşitlemeyle) yalnızca yol gider, dosya gitmez. Kullanıcı
bu anahtarların uygulamanın kendisine (şifreli kasaya) alınmasını istedi.

## Karar
- Anahtarlık'ta "Diskteki anahtarları kasaya al…" (+ menüsü ve, bu
  bilgisayarda var olan dosyayı kullanan host varsa, üstte bir şerit).
- Hangi hostların hangi dosyayı kullandığına `domain::key_adoption` karar
  verir (saf, testli): uygulamaya kayıtlı hostların yolu ve `~/.ssh/config`
  hostlarının ilk `IdentityFile`ı; kasadan anahtar seçilmiş hostlar atlanır;
  aynı dosyayı kullananlar bir kez alınır.
- Her dosya okunur (en çok 64 KiB) ve `ssh-keygen` ile doğrulanır. Hostta
  kayıtlı dosya parolası varsa denenir; doğruysa anahtarın kendisine taşınır,
  yanlışsa parolasız (yanındaki `.pub` ile) okunur ve parola ilk bağlantıda
  sorulup öğrenilir. Parmak izi kasadaki bir anahtarla aynıysa yeniden
  eklenmez, o anahtar kullanılır.
- Önizleme her dosyayı sonucuyla gösterir (eklenecek / anahtarlıkta var /
  okunamadı ve nedeni); onaydan sonra önce kasa yazılır (anahtarlar ve
  hostların anahtar seçimi, hostun kayıtlı parolası korunur), kasa
  yazılabildiyse kayıtlı hostlardaki yol kaldırılır.
- **Diskteki dosyalara dokunulmaz** (silinmez, değiştirilmez).
  `~/.ssh/config`e yazılmaz: config hostları kasadaki anahtarı kimlik bilgisi
  olarak kullanır; bağlanırken ssh'ye `-i` ve `IdentitiesOnly=yes` ile
  verilir ve config'teki `IdentityFile`ın önüne geçer (ADR 0008).

## Sonuçlar
- Anahtarlar şifreli kasada; kasa yedeği (ADR 0018) ve ileride eşitleme
  onları da taşır.
- Kasa kaybolursa kayıtlı hostlardaki yol da gitmiştir; diskteki dosya
  durduğu için host düzenlenip yeniden seçilebilir.

## Seçilmeyenler
- Diskteki dosyayı taşımak/silmek: kullanıcının dosyası; başka araçlar
  (ssh-agent, git) da kullanıyor olabilir.
- Yolu kayıtlı hostta bırakmak: eşitlemede başka cihaza ölü yol giderdi.

## Ek (2026-12-22): çok sayıda anahtar ve parolalı eski anahtarlar
- 230 dosyalık bir taşımada tarama ~15 sn sürüyor ve ekranda hiçbir şey
  görünmüyordu (ana döngü tıkanmıyordu ama uygulama donmuş sanıldı); düğmeye
  yeniden basmak ikinci bir tarama başlatıyordu. Artık tarama penceresi
  "n / N dosya" ve ilerleme çubuğu gösterir, Vazgeç ile durur; dosyalar
  6'şar paralel okunur; tarama sürerken ikinci tarama başlamaz. Aynı
  anahtarın tekrarı tarama bitince parmak iziyle ayıklanır.
- Parolalı ve yanında `.pub` olmayan anahtarların (eski PEM biçimi: `BEGIN
  RSA PRIVATE KEY` + `ENCRYPTED`) genel kısmı şifrelidir; parmak izi ancak
  parolayla çıkar. Onay penceresinde her birinin kendi parola alanı vardır;
  birden çoksa en üstte ortak parola alanı (boş bırakılanlarda denenir).
  Uyanlar kasaya parolasıyla birlikte eklenir. Parolası uymayan kalırsa
  pencere yalnızca onlarla, "parola uymadı" işaretiyle yeniden açılır; boş
  bırakılanlar dosya yolunda kalır, sonra alınabilir.
- Alınamayan anahtarda neden artık `ssh-keygen`in kendi hatasıdır ("parola
  yanlış" ile "okunamadı: …" ayrılır); hepsine "parola uymadı" denmez.
  Yapıştırırken parolaya karışan baş/son boşluk ya da satır sonu için kırpılmış
  hâli de denenir. Eski PEM anahtarların parmak izi, genel anahtarın kendi
  geçici dosyasından hesaplanır (özel anahtarın yanına `.pub` yazılmaz).
