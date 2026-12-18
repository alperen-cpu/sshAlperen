# ADR 0021: Oturum çıktısını dosyaya kaydetme

- Durum: Kabul edildi
- Tarih: 2026-12-18
- İlgili: SECURITY.md ilke 6 (günlüklere terminal içeriği yazılmaz).

## Bağlam
Kullanıcı uzun bir komutun çıktısını ya da bir oturumun dökümünü saklamak
istiyor ("oturum kaydı, isteğe bağlı, yerel"). Seçip kopyalamak uzun
geçmişte zor.

## Karar
- ☰ › "Oturum çıktısını kaydet…": odaktaki bölmenin kaydırma geçmişi ve
  ekranı düz metin olarak (VTE `write_contents_sync`) **kullanıcının
  seçtiği** dosyaya yazılır; dosya `0600` oluşturulur. Öneri adı
  `<oturum>-YYYY-AA-GG-SSDD.txt`.
- Yalnızca kullanıcı istediğinde, o anki içerik yazılır. Sürekli kayıt,
  kendiliğinden kayıt ya da uygulama dizinine kayıt **yoktur**; günlükler
  (tracing) terminal içeriği görmez (ilke 6 aynen geçerli).
- Kaydırma geçmişi sınırı (Tercihler) kaydedilecek içeriği de sınırlar.

## Sonuçlar
- Dosya ekranda görünen her şeyi içerir (yazılan parolalar terminalde
  görünmediği için yoktur, ama komut satırına açıkça yazılmış gizli bilgi
  vardır); kullanıcı bunu bilerek kaydeder.
- Zaman damgalı, sürekli kayıt: aşağıdaki ek.

## Ek: sürekli, zaman damgalı kayıt (2026-12-18)
- ☰ › "Oturumu sürekli kaydet…" (aç/kapa): kullanıcı dosyayı seçer
  (`<oturum>-YYYY-AA-GG-SSDD.log`, `0600`, baştan yazılır). O andan sonra imlecin üstüne
  geçen (tamamlanan) her satır `[SS:DD:ss] satır` biçiminde eklenir;
  durdurulunca, sekme kapanınca ya da oturum bitince imleçteki satır da
  yazılıp dosya kapatılır.
- Satırlar VTE'nin ekrandaki metninden okunur (ham çıktı ya da tuşlar
  değil): kaçış dizileri yoktur, terminalde görünmeyen parola yazımı
  kayda girmez. Tam ekran programlar (vim, top) yalnızca kaydırılan
  satırlarıyla görünür.
- Kayıt sürerken sekme adının başında `⏺` görünür; kendiliğinden ya da
  uygulama dizinine kayıt yine yoktur, tracing günlükleri içerik görmez.
