# ADR 0022: Kayıtlı port yönlendirme kuralları

- Durum: Kabul edildi
- Tarih: 2026-12-18
- İlgili: ADR 0004 (config salt okunur), ADR 0005 (kayıtlı hostlar).

## Bağlam
Veritabanı, yönetim paneli gibi servislere ssh tüneliyle erişen kullanıcı
her seferinde `-L` yazmak ya da `~/.ssh/config`e `LocalForward` eklemek
zorundaydı; uygulama config'e yazmaz.

## Karar
- Host panelinde "PORT YÖNLENDİRME": virgüllü kurallar
  `L 8080:localhost:80` (bu bilgisayardaki port → sunucudan hedef),
  `R 9000:localhost:3000` (sunucudaki port → bu bilgisayardan hedef),
  `D 1080` (SOCKS). Altta her kuralın Türkçe açıklaması ya da hata.
  Kayıtlı ve config hostlarında olur; `hosts.toml`da hostun bilgisiyle
  (`forwards`) tutulur, host başına en çok 16.
- Kurallar `domain::forward::PortForward` ile doğrulanır: port 1–65535,
  hedef doğrulanmış `Hostname` (IPv6 köşeli parantezle), **dinleme adresi
  verilemez** (ssh'nin varsayılanı: yalnızca bu bilgisayar; `-R`de
  sunucunun `GatewayPorts` ayarı). Unix soketi yönlendirmesi yok.
- Argv: yalnızca terminal oturumunun komutunda (`SessionSpec::command`),
  her kural `-L`/`-R`/`-D` ve tek parça değer olarak `--`dan önce.
  Algılama, SFTP ve `ssh -G` komutlarına eklenmez (aynı portu ikinci kez
  açmaya çalışmasınlar). Komut önizlemesi kuralları gösterir.

## Sonuçlar
- Aynı host ikinci kez açılırsa (yan bölme) port dolu olur; ssh uyarı
  yazar, oturum yine açılır (`ExitOnForwardFailure` varsayılanı).
- Yönlendirme oturum sürdükçe vardır; ayrı, arka planda tünel yöneticisi
  yoktur.
