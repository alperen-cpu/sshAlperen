# ADR 0015: Komut parçacıkları ve bölmelere yayın

- Durum: Kabul edildi
- Tarih: 2026-12-17
- İlgili: SECURITY ilke 2 (gizli bilgi yalnızca kasada), ADR 0009 (bölünmüş ekran).

## Bağlam
Çok sunucu yöneten kullanıcı aynı komutları (`df -h`, `systemctl status …`,
`tail -f …`) tekrar tekrar yazıyor; bazen aynı komutu birkaç sunucuda aynı
anda çalıştırmak istiyor.

## Karar
- **Parçacık:** ad + komut + "hemen çalıştır" (sonuna Enter). Model
  `domain::snippet`, dosya `snippets.toml` (`store`, `0600`, atomik), servis
  `SnippetService`. Ad: kırpılmış, 64 karakter, denetim karaktersiz. Komut:
  en çok 4096 karakter; satır sonu ve sekme dışında **denetim karakteri
  içeremez** (ESC ile başlayan kaçış dizileri, NUL vb.). En çok 500 parçacık.
  Dosyadan okunan geçersiz kayıt atılır.
- **Gönderme:** başlıktaki parçacık menüsü (Ctrl+Shift+S) seçilen
  parçacığı odaktaki bölmeye, kullanıcı yazmış gibi (`feed_child`) yazar.
  Satır sonları Enter'a (`\r`) çevrilir. Komut bir kabuktan ya da argv'den
  geçmez; uygulama hiçbir şey çalıştırmaz, terminaldeki program ne yaparsa
  o olur (kullanıcının elle yazmasıyla aynı). Bitmiş oturuma gönderilmez.
- **Gizli bilgi:** parçacıklar şifrelenmez. Yönetim penceresi ve form
  "parola ya da anahtar yazma" uyarısını gösterir. Kasaya koymak (ADR 0007)
  düşünüldü; kilitliyken menünün boş kalması ve parçacıkların çoğunun gizli
  olmaması nedeniyle yapılmadı.
- **Yayın (broadcast):** bölünmüş bir sekmede "Tüm bölmelere yaz"
  (Ctrl+Shift+B) açıkken bir bölmeye yazılan her şey (VTE `commit`: tuşlar,
  yapıştırma) sekmedeki diğer canlı bölmelere de gider. Yalnızca o sekmede
  geçerlidir, başka sekmelere gitmez; bölme sayısı bire inince kendiliğinden
  kapanır. Açıkken bölmeler turuncu çerçeveli, başlıktaki düğme işaretlidir.
  Parçacık da yayın açıksa tüm bölmelere gider.

## Sonuçlar
- Yayın yanlış sunucuda komut çalıştırma riskini artırır; bu yüzden
  görünür işaret zorunlu ve kapsam tek sekmedir.
- `feed_child` ile gelen metin yeniden `commit` yaymadığı için yayın döngüye
  girmez.

## Ek (2026-12-18): tüm sekmelere yaz
☰ › "Tüm sekmelere yaz" (Ctrl+Alt+Shift+B) yazılanları ve parçacıkları tüm
sekmelerdeki canlı oturumlara gönderir. Açıkken her bölme turuncu
çerçeveli ve YAYIN rozetli; şerit "tüm sekmelerdeki N oturuma gidiyor"
der, "Yayını kapat" ya da Ctrl+Shift+B kapatır. Canlı oturum ikiden aza
inince kendiliğinden kapanır; açılışta her zaman kapalıdır (saklanmaz).

## Ek (2026-12-19): hazır parçacıklar
Parçacıklar › "+ Yeni parçacık ▾" › "Hazır parçacıklar…" (boş durumda da
düğme) sistem, ağ, servis/günlük, Docker, Kubernetes, web sunucusu ve
paket/güvenlik komutlarından oluşan bir katalog gösterir
(`domain::snippet_presets`). Seçilenler sıradan parçacık olarak kütüphaneye
eklenir (`SnippetLibrary::add_all`: aynı komut iki kez eklenmez, üst sınır
aşılmaz); kütüphanede olanlar "eklendi" diye soluk görünür.
- Yalnızca **salt okunur** ve yer tutucusuz komutlar "hemen çalıştır"dır.
  Bir şeyi değiştiren (yeniden başlatma, temizlik, yükseltme) ya da BÜYÜK
  HARFLİ yer tutucu içeren (`HEDEF`, `SERVIS`, `POD`…) komutlar yalnızca
  yazılır; kullanıcı düzenleyip Enter'a kendisi basar. Kural testle korunur.
- Katalog uygulamayla gelir, ağdan indirilmez; parola ya da anahtar içermez.
- (Aynı gün) Hazır parçacıklar eklenmeden de kullanılır: terminaldeki
  parçacık menüsünde (Ctrl+Shift+S) "Parçacıklarım"ın altında
  "Hazır · <kategori>" bölümleri listelenir, aramaya dahildir. Kütüphanede
  aynı komut varsa hazır olanı tekrar gösterilmez.

## Ek (2026-12-20): Değişkenli parçacıklar

Komutta `{{ad}}` biçiminde **değişken** olabilir (`domain::snippet::variables`,
`fill`). Parçacık seçilince her değişken için bir alan açılır (önizlemeli);
"Yaz"/"Çalıştır" doldurulmuş komutu gönderir. Değerler bu oturum boyunca
hatırlanır, diske yazılmaz.

- Ad harfle başlar; harf, rakam, `_`, `-` (en çok 32 karakter). Böylece
  `{{.Names}}` gibi Go şablonları (docker/kubectl `--format`) değişken
  sayılmaz, olduğu gibi kalır. Bir parçacıkta en çok 8 değişken sorulur.
- Değer denetim karakteri (satır sonu dahil: komutu erken çalıştırırdı)
  içeremez, en çok 512 karakterdir. Kabuk için tırnaklanmaz: kullanıcı
  terminale kendisi yazıyormuş gibi davranılır.
- Hazır parçacıklardaki BÜYÜK HARFLİ yer tutucular değişkene çevrildi
  (`{{hedef}}`, `{{servis}}`, `{{pod}}`…). Değeri sorulduktan sonra salt okunur
  olanlar (ping, dig, curl, systemctl status, journalctl, kubectl logs…)
  artık "hemen çalıştır"dır; bir şeyi değiştirenler yine yalnızca yazılır.
