# ADR 0003: Uygulama parola ya da özel anahtar saklamaz

- Durum: Yerini ADR 0007 aldı (kullanıcı kendi şifreli kasayı seçti)
- Tarih: 2026-12-04

## Bağlam
Gizli bilgi saklayan her istemci, şifreleme, anahtar türetme, bellek temizliği
ve senkronizasyon gibi ek saldırı yüzeyleri taşır.

## Karar
Uygulama hiçbir parola, özel anahtar ya da anahtar parolası saklamaz.
Kimlik doğrulama ssh-agent (GNOME Keyring dahil), `~/.ssh` içindeki anahtarlar
ve OpenSSH'ın terminaldeki istemleriyle yapılır.

## Sonuçlar
- Uygulamanın dosyaları ele geçirilse bile kimlik bilgisi sızmaz.
- Parola kaydetme gibi bir özellik istenirse yalnızca Secret Service
  (GNOME Keyring) üzerinden, yeni bir ADR ile eklenir; kendi şifreli
  dosyamız olmaz.
