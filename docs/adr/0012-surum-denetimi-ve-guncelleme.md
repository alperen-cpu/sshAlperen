# ADR 0012: Sürüm denetimi ve tek tıkla güncelleme

- Durum: Kabul edildi
- Tarih: 2026-12-08
- İlgili: ADR 0001 (kendi kriptomuz yok), SECURITY ilke 5 (ağ).

## Bağlam
Kullanıcı yeni sürüm çıkınca haber almak ve tek tıkla güncellemek istiyor.
Uygulama iki yolla kurulur: `.deb` (`/usr/bin/sshalperen`) ya da
`make install` (`~/.local/bin/sshalperen`). Sürümler GitHub Releases'ta
yayımlanır (`alperen-cpu/sshAlperen`).

Güncelleme, uygulamanın kendi kodunu değiştirdiği için en tehlikeli
işlemdir: indirilen dosyanın gerçekten bizim yayımladığımız dosya olduğundan
emin olunmadan hiçbir şey kurulmamalı. HTTPS tek başına yetmez (GitHub
hesabı ya da sürüm sayfası ele geçirilebilir).

## Karar
- **Denetim:** GitHub API `releases/latest` (libsoup3, HTTPS, zaman aşımı,
  yanıt en çok 1 MiB). Açılıştan 8 sn sonra, sonra 24 saatte bir; menüden
  "Güncellemeleri denetle" ile elle. Tercihlerden kapatılabilir
  (`[updates] check = false`); kapalıyken yalnızca elle denetlenir.
  Gönderilen tek bilgi `User-Agent: sshAlperen/<sürüm>`dür; kimlik, host
  listesi vb. gönderilmez.
- **Ayrıştırma saf:** `domain::update`. Taslak ve ön sürümler yok sayılır;
  sürüm `MAJOR.MINOR.PATCH`; dosya adresi tam olarak
  `https://github.com/alperen-cpu/sshAlperen/releases/download/v<sürüm>/<ad>`
  olmalı, değilse sürüm reddedilir.
- **İmza:** her dosyanın yanında `<dosya>.sig` vardır: `ssh-keygen -Y sign`
  ile, ad alanı `sshalperen-release`. Ortak anahtar programa gömülüdür
  (`data/release-signing.pub`). Doğrulama sistemdeki `ssh-keygen -Y verify`
  ile yapılır (kendi kriptomuzu yazmayız). İmza tutmazsa hiçbir şey kurulmaz.
  Gizli anahtar depoda değildir, yalnızca sürüm yayımlayanın makinesindedir.
- **Kurulum türü** çalışan programın yolundan çıkarılır (`InstallKind`):
  - `/usr/bin/sshalperen` → `.deb` indirilir, doğrulanır,
    `pkexec /usr/bin/apt-get install -y --allow-downgrades <dosya>` ile
    kurulur (yönetici parolası sistem penceresinde sorulur).
  - `~/.local/bin/sshalperen` → tek dosya indirilir, doğrulanır,
    `store::install::replace_executable` ile atomik değiştirilir (aynı
    dizinde geçici dosya, `0755`, `fsync`, `rename`; bağlantı ya da başkasına
    ait dosya reddedilir).
  - Başka yer (ör. `cargo run`) → yalnızca sürüm sayfası açılır.
- İndirilen dosyalar `$XDG_RUNTIME_DIR` altında geçici bir dizinde durur ve
  iş bitince silinir. Boyut sınırı 256 MiB.
- Kurulumdan sonra "Yeniden başlat" düğmesi çıkar; açık oturum ya da aktarım
  varsa önce sorulur. Yeniden başlatma `main` içinde `exec` iledir.
- Hata ayıklama derlemesinde `SSHALPEREN_UPDATE_BASE` denetimi yerel bir test
  sunucusuna yönlendirir; sürüm derlemesinde bu değişken yok sayılır.

## Sonuçlar
- SECURITY ilke 5'e istisna: GitHub'a sürüm denetimi (kapatılabilir).
- İmza anahtarı kaybolursa yeni anahtarla yayımlanan sürümü eski programlar
  kurmaz; kullanıcı bir kez elle kurmalıdır. Anahtar yedeklenmelidir.
- Depo herkese açık olmalı; özel depoda API 404 döner ("sürüm bulunamadı").
- Sürüm yayımlama: `make publish` (`scripts/release.sh`).
