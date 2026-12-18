# ADR 0017: Kasanın otomatik kilitlenmesi

- Durum: Kabul edildi
- Tarih: 2026-12-18
- İlgili: ADR 0007 (şifreli kasa), ADR 0010 (ana parolayı hatırlama).

## Bağlam
Kasa bir kez açılınca uygulama kapanana dek açık kalıyor. Bilgisayar başından
kalkan kullanıcının açık bıraktığı uygulamadan, kasadaki parola ve
anahtarlarla yeni bağlantılar açılabilir.

## Karar
- Tercihlerin "Kasa" bölümünde **Otomatik kilitle**: Kapalı (varsayılan),
  5, 15, 30 dakika, 1 saat. Ayar `settings.toml`da `[vault]
  auto_lock_minutes`; dosyadan gelen değer sunulan en yakın süreye çekilir
  (`domain::settings::VaultSettings`). Anahtarlık'taki kasa menüsündeki
  "Otomatik kilitle…" tercihleri bu bölümde açar.
- "İşlem": pencerede tuşa basmak, tıklamak, kaydırmak. Pencere bunları
  yakalama evresinde görür, olayı durdurmaz; **yalnızca zaman** tutulur,
  tuş ya da içerik okunmaz (`Window::track_activity`).
- `VaultService` süre seçiliyken 15 saniyede bir denetler; süre dolmuşsa
  kasayı kilitler (içerik bellekten silinir, `lock()` ile aynı) ve
  "Kasa, işlem yapılmadığı için kilitlendi" bildirimi çıkar. Kilit açılırken
  ya da parola değiştirilirken kilitlenmez.
- Açık oturumlar sürer: ssh'ye verilmiş bilgi geri alınamaz, oturum kasaya
  yeniden ihtiyaç duymaz. Kilitliyken yeni bağlantı kasasız açılır (kasa
  kilitliyken bugünkü davranış).
- Kilit açmak için ana parola sorulur; GNOME Anahtarlığı'ndaki hatırlanan
  parola (ADR 0010) yalnızca uygulama açılışında kullanılır.

## Seçilmeyenler
- Ekran kilitlenince kilitlemek (GNOME oturum D-Bus'ı): masaüstüne bağımlılık
  ve D-Bus izleme ekler; ileride ayrı seçenek olabilir.
- Fare hareketini işlem saymak: pencerenin üstünden geçmek kullanıcının
  orada olduğunu göstermez.

## Sonuçlar
- Uzun süre yalnızca terminal çıktısını okuyan kullanıcı (tuşa basmadan)
  kasanın kilitlendiğini görebilir; süre bu yüzden kısa seçilemez (en az 5 dk).
- Kilit en geç süre + 15 saniyede gelir.
