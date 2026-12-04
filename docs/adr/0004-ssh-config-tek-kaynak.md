# ADR 0004: Host listesinin kaynağı ~/.ssh/config, salt okunur

- Durum: Kabul edildi (host ekleme kısmı ADR 0005 ile değişti)
- Tarih: 2026-12-04

## Bağlam
Ayrı bir host veritabanı, OpenSSH ayarlarıyla çelişen ikinci bir doğruluk
kaynağı yaratır. Kullanıcının config dosyasına yazmak ise yorumları ve
düzeni bozma, ve hatalı yazımla erişimi kesme riski taşır.

## Karar
Hostlar `~/.ssh/config` (ve `Include` dosyaları) içinden okunur ve bağlantı
`ssh -- <alias>` ile kurulur. Uygulama bu dosyalara yazmaz.
Uygulamaya özgü veriler (favoriler, gruplar, notlar) ayrı olarak `store`
içinde, alias'a bağlı tutulur.

## Sonuçlar
- Terminalden `ssh web` ile uygulamadaki "web" aynı ayarları kullanır.
- Arayüzden host ekleme/düzenleme ileride istenirse, ayrı bir `Include`
  dosyasına (ör. `~/.ssh/config.d/sshalperen`) yazılarak yapılır; kullanıcının
  ana dosyasına dokunulmaz. Bu, yeni bir ADR gerektirir.
