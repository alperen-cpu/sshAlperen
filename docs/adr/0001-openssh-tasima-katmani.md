# ADR 0001: SSH için sistemdeki OpenSSH kullanılır

- Durum: Kabul edildi
- Tarih: 2026-12-04

## Bağlam
Uygulamanın birincil hedefi güvenilirlik. SSH istemcisi yazmak (ya da `russh`
gibi bir kütüphaneyle gömmek) kripto, anahtar biçimleri, `known_hosts`,
ProxyJump, FIDO2 ve sertifikalar gibi geniş ve hataya açık bir yüzey getirir.

## Karar
Bağlantılar, sistemdeki `ssh` ikilisi bir PTY içinde çalıştırılarak kurulur.
Uygulama bir yönetici ve arayüzdür; protokol koduna sahip değildir.

## Sonuçlar
- `~/.ssh/config`, ssh-agent, `known_hosts`, ProxyJump, FIDO2, sertifikalar
  kendiliğinden çalışır; güvenlik yamaları Ubuntu güncellemeleriyle gelir.
- Parola ve host anahtarı istemleri terminalde OpenSSH tarafından gösterilir.
- SFTP ve port yönlendirme de OpenSSH üzerinden yapılacak (ControlMaster ile
  tek bağlantıyı paylaşarak).
- Mobil gibi OpenSSH olmayan platformlar hedeflenirse bu karar yeniden
  değerlendirilir.
