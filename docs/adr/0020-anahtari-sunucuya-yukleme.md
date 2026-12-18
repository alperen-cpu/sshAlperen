# ADR 0020: Anahtarı sunucuya yükleme

- Durum: Kabul edildi
- Tarih: 2026-12-18
- İlgili: ADR 0007 (kasa), ADR 0008 (askpass), ADR 0011 (SFTP).

## Bağlam
Anahtarlık'ta üretilen anahtarın genel kısmı sunucunun
`~/.ssh/authorized_keys` dosyasına elle ekleniyordu (kopyala, bağlan,
yapıştır). Tuvaldeki anahtar panelinde "Sunucuya yükle…" var.

## Karar
- Anahtar panelindeki "Sunucuya yükle…" bağlantısı `win.install-key`
  eylemini çalıştırır: pencerede host seçilir (kayıtlı ve config hostları),
  "Yükle" ile o hosta **SFTP** bağlantısı açılır (ADR 0011: kasadaki parola
  askpass ile, diğer sorular pencerede, host anahtarı denetimi aynen).
- **Uzak kabuk ya da komut çalıştırılmaz** (`ssh-copy-id`in yaptığı gibi
  `sh -c` yok). SFTP ile:
  - `~/.ssh` yoksa oluşturulur ve `0700` yapılır; dizin değilse durulur;
  - `authorized_keys` okunur (en çok 1 MiB);
  - aynı anahtar (tür + veri, seçenekli satırlar dahil) zaten varsa
    dokunulmaz ("zaten var" bildirimi);
  - yoksa satır **yalnızca sonuna eklenir** (`APPEND`, konum dosya boyu;
    dosya satır sonuyla bitmiyorsa önce satır sonu). Var olan içerik hiçbir
    zaman kısaltılmaz ya da yeniden yazılmaz; yeni dosya `0600`.
- Eklenecek satır `domain::authorized_keys::KeyLine` ile doğrulanır: tek
  satır, bilinen OpenSSH türü, base64 veri, denetim karakteri yok,
  seçenek öneki (`command=…`) yok. Kurallar `domain`de, testli.
- Yalnızca **genel** anahtar gider; özel anahtar ve parolası sunucuya
  gönderilmez.

## Sonuçlar
- Sunucuda SFTP alt sistemi kapalıysa yükleme olmaz (hata bildirimi);
  `ssh-copy-id` gibi kabukla yedek yol yoktur.
- Sunucudaki mevcut izinlere (ör. gevşek `~/.ssh`) dokunulmaz; yalnızca
  oluşturduğumuz dizin ve dosyanın izni ayarlanır.
