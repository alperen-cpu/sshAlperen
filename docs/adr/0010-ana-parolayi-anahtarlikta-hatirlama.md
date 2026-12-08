# ADR 0010: Ana parola isteğe bağlı olarak GNOME Anahtarlığı'nda hatırlanır

- Durum: Kabul edildi
- Tarih: 2026-12-08
- İlgili: ADR 0003 (gizli bilgi yalnızca Secret Service'te), ADR 0007 (kasa).

## Bağlam
Kasa her açılışta ana parolayı soruyor (ADR 0007 eki). Kullanıcı bir kez
girmek ve sonra uygulamanın onu "tanımasını" istiyor. ADR 0003, parola
saklama gerekirse yalnızca Secret Service (GNOME Anahtarlığı) üzerinden ve
yeni bir ADR ile yapılmasını şart koşuyor.

## Karar
- Kilit açma / kasa oluşturma penceresinde **"Bu bilgisayarda hatırla"**
  anahtarı vardır (varsayılan açık). Açıksa, kilit başarıyla açılınca ana
  parola GNOME Anahtarlığı'na (Secret Service, `org.freedesktop.secrets`)
  yazılır.
- Açılışta kasa varsa ve kilitliyse önce anahtarlığa bakılır; parola bulunur
  ve kasayı açarsa hiçbir şey sorulmaz. Bulunamazsa, anahtarlık yoksa ya da
  8 sn'de cevap vermezse parola her zamanki gibi sorulur. Bulunan parola
  kasayı açmazsa (başka yerde değişti) kayıt silinir.
- Kayıt öznitelikleri: `application` (uygulama kimliği; geliştirme sürümü
  ayrı), `purpose=vault-master-password`, `vault` (kasa dosyasının yolu).
  Böylece başka kasa ya da test ortamı karışmaz.
- Ana parola değişince hatırlanan parola da güncellenir. Anahtarlık
  ekranındaki menüde "Ana parolayı bu bilgisayarda unut" kaydı siler.
- İstemci: `oo7` (GNOME'un saf Rust Secret Service istemcisi; MIT,
  `async-std` + `native_crypto`). libsecret'in C kütüphanesine ve
  geliştirme paketine gerek kalmaz; servisle şifreli oturum kurar. Kendi
  kriptomuz yok (SECURITY.md ilke 1).
- Ana parola günlüğe, komut satırına, uygulama dosyalarına yazılmaz.

## Sonuçlar
- Güvenlik, hatırlama açıkken GNOME Anahtarlığı'nın güvenliğine eşittir:
  anahtarlık kullanıcının giriş parolasıyla şifrelidir ve oturum açılınca
  açılır; aynı kullanıcı olarak çalışan bir süreç onu okuyabilir. Bu zaten
  tehdit modelinin kapsamı dışındadır (SECURITY.md). Kasa dosyası tek başına
  çalınırsa koruma değişmez (Argon2id + ana parola).
- Otomatik giriş kapatılmış ya da anahtarlığı kilitli bir oturumda sistem
  kendi penceresinde anahtarlık parolasını sorabilir.
- Test: `make keyring-test` geçici bir gnome-keyring-daemon'a karşı koşar.
