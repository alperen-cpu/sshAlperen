# ADR 0016: Önceki oturumları geri açma

- Durum: Kabul edildi
- Tarih: 2026-12-17
- İlgili: ADR 0008 (kasa ve askpass), ADR 0009 (bölünmüş ekran).

## Bağlam
Uygulama kapanınca açık sekmeler kayboluyor; kullanıcı her açılışta aynı
sunuculara yeniden bağlanıyor.

## Karar
- Pencere kapanırken (kapanış onayından sonra) canlı oturumların **yalnızca
  hedefleri** `sessions.toml`a yazılır: sekme başına bölmeler sırasıyla,
  her biri `local`, `host:<kimlik>` (kart), `alias:<ad>` ya da
  `addr:<user@host:port>` (hızlı bağlanma). Terminal içeriği, geçmiş,
  parola, anahtar yolu yazılmaz. En çok 30 sekme × 8 bölme. Model
  `domain::restore`; okunan her değer yeniden doğrulanır (geçersiz bölme
  atılır).
- Açılışta kayıt varsa bildirimde "Geri aç" düğmesi çıkar; ana menüde
  "Önceki oturumları aç" da vardır. **Kendiliğinden bağlanılmaz.**
- Geri açma oturumları sırayla, normal bağlanma yolundan açar (kasa, askpass,
  host anahtarı kontrolü aynen). Her sekmenin ilk oturumu yeni sekmede,
  diğerleri yanında bölme olarak açılır (bölme yönü saklanmaz). Hostu
  silinmiş oturum atlanır ve bildirilir.
- Kayıt yalnızca düzgün kapanışta yapılır; çökme sonrası önceki kapanışın
  listesi önerilir. Test kiplerinde (duman, ekran görüntüsü, performans)
  ne kaydedilir ne önerilir.

## Sonuçlar
- Bir sonraki kapanış listeyi değiştirir: geri açılmayan liste kaybolur.
- Dosya hangi sunuculara bağlanıldığını gösterir (hosts.toml'daki son
  bağlanma bilgisiyle aynı düzeyde); izinleri `0600`.

## Ek (2026-12-18): bölme düzeni
Sekmenin bölme ağacı da saklanır (`layouts`, sekmelerle aynı sırada; ör.
`v(h(0,1),2)`, yapraklar bölme listesindeki sıra). Okunurken her yaprağın
tam bir kez geçtiği denetlenir; bölmesi atılan sekmenin düzeni kullanılmaz.
Geri açmada bölmeler eskisi gibi sırayla açılır, sonra ağaç bu düzene göre
yeniden kurulur; bir bölme açılamadıysa yan yana kalır. Bölme oranları
saklanmaz. Eski dosyalar (düzensiz) aynen okunur.

## Ek (2026-12-20): bölme adları
Kullanıcının sekmeye/bölmeye verdiği adlar da saklanır (`names`, sekmeler
ve bölmelerle aynı sırada; eski dosyada yok, okunur). Adlar
`validate::tab_label`den geçer; bölmesi atılan sekmenin adları kaymasın
diye atılır. Yalnızca arayüzde gösterilir, komut satırına girmez.
