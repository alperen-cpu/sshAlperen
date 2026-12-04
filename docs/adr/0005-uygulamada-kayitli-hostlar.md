# ADR 0005: Arayüzden eklenen hostlar hosts.toml'da tutulur

- Durum: Kabul edildi
- Tarih: 2026-12-04
- İlgili: ADR 0004'teki "ayrı Include dosyası" önerisinin yerine geçer.

## Bağlam
Termius'taki gibi host ekleme/düzenleme isteniyor. ADR 0004, arayüzden
eklenen hostların `~/.ssh/config.d/` altında ayrı bir Include dosyasına
yazılmasını önermişti. Ancak `ssh_config` çalıştırılabilir seçenekler
(`ProxyCommand`, `LocalCommand`, `Match exec`) taşıyan bir dosya: uygulamanın
oraya yazması, hatalı ya da kötü niyetli bir değerin her `ssh` çağrısına
sızma riskini getirir. Kullanıcının bu dosyayı ana config'e elle
`Include` etmesi de gerekir.

## Karar
- Arayüzden eklenen hostlar uygulamanın kendi dosyasında, `hosts.toml`
  (şema 2) içinde tutulur: görünen ad, adres, kullanıcı, port, grup,
  etiketler, favori. Hiçbir `~/.ssh` dosyasına yazılmaz (ADR 0004 aynen geçerli).
- Bağlantı `ssh [-l kullanıcı] [-p port] -- adres` ile kurulur; argv yine
  yalnızca `SessionSpec::command` içinde üretilir, değerler `Hostname`,
  `Username`, `Port` tiplerinden geçer. OpenSSH, `~/.ssh/config`teki
  eşleşen `Host`/`Host *` ayarlarını bu bağlantıya da uygular.
- Parola, anahtar ya da `ProxyCommand` gibi serbest seçenek **saklanmaz**
  (ADR 0003). Kimlik dosyası/jump host gibi ek alanlar gerekirse her biri
  doğrulanmış bir tip ve argv testiyle, ayrı ayrı eklenir.
- `~/.ssh/config` hostlarının bağlantı bilgileri arayüzde salt okunur
  gösterilir; yalnızca grup, etiket ve favori düzenlenir.

## Sonuçlar
- Uygulamadan eklenen bir host terminalde `ssh <ad>` ile açılmaz; bunun için
  kullanıcı hostu kendi config'ine yazmalıdır.
- `hosts.toml` sunucu adreslerini içerir (gizli bilgi değil ama özel):
  dosya zaten `0600`, dizin `0700`.
- Şema 1 dosyaları olduğu gibi okunur; şema 2 dosyasını eski sürüm
  ezmez (daha yeni şema korunur).

## Ek (2026-12-04): Config hostunu uygulamaya aktarma

Config hostlarının adresi uygulamada değiştirilemiyordu. "Uygulamaya aktar"
eklendi (`HostLibrary::import_config`): ad, adres, kullanıcı, port, ilk
`IdentityFile` ve `ProxyJump` doğrulanarak kayıtlı bir hosta kopyalanır;
favori/grup/etiket/işletim sistemi taşınır; config hostu listede gizlenir
(`hosts.toml`: `hidden`). `~/.ssh/config`e dokunulmaz. Geçersiz değer
aktarılmaz. Aktarılan host silinirse config hostu yeniden görünür. Not:
aktarılan host adrese bağlandığı için config'teki `Host <ad>` bloğunun diğer
ayarları (ör. `ForwardAgent`) artık uygulanmaz; `Host *` ve adrese uyan
bloklar uygulanmaya devam eder.
