# Güvenlik

## Açık bildirimi

Güvenlik açıklarını herkese açık issue olarak değil, GitHub'ın
**"Report a vulnerability"** (özel bildirim) özelliğiyle bildirin.

## Tehdit modeli

**Korunan varlıklar:** SSH kimlik bilgileri (anahtarlar, parolalar), sunuculara
erişim, kullanıcının config dosyaları.

| Tehdit | Önlem |
|---|---|
| Config dosyasında ya da arama kutusunda `-oProxyCommand=…` gibi seçenek enjeksiyonu | Tüm girdiler doğrulanmış tiplerden geçer (`-` ile başlayan, boşluk/kontrol karakteri içeren değer temsil edilemez); hedef her zaman `--` ayracından sonra gelir; kullanıcı ve port ayrı argümanlardır. Komutlar kabuksuz, doğrudan çalıştırılır |
| `PATH` ele geçirilerek sahte `ssh` çalıştırılması | `ssh` mutlak yolla çalıştırılır; önce `/usr/bin`, `/bin` aranır |
| Sahte `$SHELL` | Yalnızca `/etc/shells` içinde listelenen mutlak yol kabul edilir |
| Aynı makinedeki başka kullanıcının ayar dosyalarını okuması/değiştirmesi | Dizin `0700`, dosyalar `0600`; başkasına ait ya da başkalarınca yazılabilir dosya reddedilir |
| Yarım yazılmış/bozuk ayar dosyası | Atomik yazma (geçici dosya + `fsync` + `rename`); hatalı dosya üzerine yazılmaz |
| Kötü niyetli/bozuk config ile kaynak tüketme | Okuma boyut sınırı, `Include` derinlik sınırı |
| Kayıtlı hostta anahtar yolu ya da atlama sunucusu üzerinden seçenek enjeksiyonu | `IdentityFile` tam yol olmalı (`/` ya da `~/`), `JumpHosts` her parçası adres olarak doğrulanıp yeniden yazılır; ikisi de ayrı argüman, `--` ayracından önce |
| İşletim sistemi algılamasında kötü niyetli sunucu çıktısı | Çıktı 16 KiB ile sınırlı, yalnızca bilinen adlarla eşleştirilir, gösterilmez/saklanmaz; süreç 20 sn'de sonlanır (ADR 0006) |
| Algılama için açılan ssh paylaşım soketinin kötüye kullanılması | Soket `$XDG_RUNTIME_DIR/sshalperen` (`0700`) altında, rastgele adlı, `0600`; yalnızca algılama gerekirken ve oturum sürerken var (`ControlPersist=no`); `XDG_RUNTIME_DIR` yoksa açılmaz. Aynı kullanıcının süreçleri kullanabilir (ADR 0006 eki) |
| Uzak sunucudan gelen kötü niyetli terminal kaçış dizileri | Terminal motoru VTE (GNOME Terminal ile aynı, sürekli bakımı yapılan kod) |
| Tedarik zinciri | Sabitlenmiş `Cargo.lock`, `cargo-deny` (açıklar, lisanslar, yalnızca crates.io), `cargo-audit`; ikisi de `make check` içinde |
| Bellek güvenliği | Rust; çekirdek crate'lerde `#![forbid(unsafe_code)]` |

**Kapsam dışı:** kullanıcı hesabının ya da root'un ele geçirilmesi, OpenSSH'ın
kendisindeki açıklar (Ubuntu güncellemeleriyle kapanır).

## Değişmez ilkeler

1. **Kendi kriptomuzu yazmayız.** SSH protokolü, anahtar doğrulama ve
   `known_hosts` kontrolü sistemdeki OpenSSH'a aittir (ADR 0001).
2. **Parola ve özel anahtar saklamayız** (ADR 0003). Kimlik doğrulama
   ssh-agent, anahtar dosyaları ve OpenSSH'ın kendi istemleriyle yapılır.
3. **`~/.ssh/config`e yazmayız**; yalnızca okuruz (ADR 0004). Arayüzden
   eklenen hostlar uygulamanın kendi `hosts.toml` dosyasında, yalnızca
   doğrulanmış adres/kullanıcı/port olarak tutulur (ADR 0005).
4. Host anahtarı kontrolünü gevşeten seçenekleri (`StrictHostKeyChecking=no`,
   `UserKnownHostsFile=/dev/null` vb.) uygulama **hiçbir zaman** eklemez.
5. Telemetri yoktur. Uygulama, kullanıcının açtığı SSH bağlantıları dışında
   ağa çıkmaz. Tek istisna, açık bir bağlantının hostuna yapılan etkileşimsiz
   işletim sistemi algılamasıdır (sabit komut; oturumun kendi bağlantısı
   paylaşılır, olmazsa `BatchMode`; tercihlerden kapatılabilir; ADR 0006).
6. Günlüklere terminal içeriği, parola, anahtar yazılmaz.
7. `unsafe` yalnızca gtk-rs makrolarının ürettiği bağlama kodunda bulunur
   (`app` crate'i); elle `unsafe` yazılmaz.
