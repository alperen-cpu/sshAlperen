# ADR 0024: Otomatik oturum kayıtları

- Durum: Kabul edildi
- Tarih: 2026-12-19
- İlgili: ADR 0021 (oturum çıktısını kaydetme), SECURITY ilke 6.

## Bağlam
Kullanıcı, hangi sunucuya ne zaman bağlandığını, ne çalıştırdığını ve ne
sonuç aldığını sonradan görebilmek istiyor (bir tür ekran dökümü). ADR 0021
yalnızca kullanıcının o an başlattığı kaydı kapsıyordu.

## Karar
- Tercihler › Terminal › "Oturumları kaydet", **varsayılan kapalı**.
  Açıksa her **ssh** oturumu (yerel kabuk değil) kendi dosyasına yazılır.
- Yer: `$XDG_DATA_HOME/sshalperen/oturum-kayitlari/` (`0700`), dosya
  `<YYYY-AA-GG_SSDDss>_<oturum>.log` (`0600`, `O_EXCL`, sembolik bağ
  izlenmez; `store::session_logs`, `secure_fs::create_private_writer`).
  Ad yalnızca güvenli karakterlerden oluşur (`domain::session_log`).
- İçerik: başlık (oturum, hedef `user@host`, başlangıç), sonra ekrana düşen
  her tamamlanmış satır `[SS:DD:ss] metin`, olaylar `# SS:DD:ss …`
  (bağlantı bitti ve çıkış kodu, yeniden bağlanılıyor, oturum kapatıldı).
  Satırlar ADR 0021 ekindeki gibi VTE'nin ekran metninden okunur: kaçış
  dizisi yok; ekranda görünmeyen parola yazımı kayda girmez.
- Dosya başına en çok 64 MB; aşılınca not düşülüp kayıt durur.
- Saklama: 7 / 30 / 90 / 365 gün (varsayılan 30); açılışta daha eski
  kayıtlar silinir. Temizlik yalnızca uygulamanın adlandırdığı düz dosyalara
  dokunur. Ayar kapatılsa da eskiden kalanlar süresi dolunca silinir.
- Tercihlerde "Kayıt klasörü › Aç": dosya yöneticisinde açar.
- Tracing günlükleri yine terminal içeriği görmez.

## Sonuçlar
- Kayıtlar şifresiz düz metindir: ekranda görünen her şey (ör. `cat` ile
  basılmış bir parola dosyası) diske yazılır. Bu yüzden varsayılan kapalı
  ve tercihte açıkça yazıyor; dosyalar yalnızca kullanıcıya açık.
- Uzun satırlar ekran genişliğinde bölünmüş görünür; tam ekran programlar
  (vim, top) yalnızca kaydırılan satırlarıyla görünür.

## Ek (2026-12-19): varsayılan açık
Kullanıcının isteğiyle kayıt artık standart: "Oturumları kaydet"
varsayılan açık, Tercihler'den kapatılabilir. Ayar şeması 2'ye çıktı;
sürüm 1 dosyalarında (0.3.4 kapalı değerini dosyaya yazıyordu) geçişte
açılır, sürüm 2'de kullanıcının seçimi korunur. Gizli bilgi riski
"Sonuçlar"daki gibidir; dizin/dosya izinleri ve saklama süresi değişmedi.

## Ek (2026-12-19): Oturum kayıtları ekranı
Kayıtlar uygulamanın içinden görülür: Hostlar sekmesinde kenar çubuğunda
"Oturum kayıtları" (☰ › Oturum kayıtları da açar). Liste en yenisi başta;
sunucu, başlangıç, adres ve boyut dosya başlığından okunur
(`domain::session_log::parse_header`, okunamazsa dosya adından). Seçilen
kayıt sağdaki panelde salt okunur gösterilir, "Kayıtta bul" ile aranır;
"Dosyayı aç" sistemin düzenleyicisinde açar, "Kaydı sil…" onayla siler.
- Okuma `store::session_logs` (`list`, `read`, `remove`) ile; ad
  `is_log_file_name`den geçmeyen dosyaya dokunulmaz, silme yalnızca düz
  dosyada.
- 64 MB'a varan kayıtlar arayüzü kilitlemesin: en çok 4 MB gösterilir
  (yarısı baştan, yarısı sondan; `secure_fs::read_private_preview`, aynı
  sahiplik/izin denetimi), arada not düşülür.
