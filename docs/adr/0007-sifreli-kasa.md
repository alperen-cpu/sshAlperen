# ADR 0007: Parolalar ve SSH anahtarları uygulamanın şifreli kasasında tutulur

- Durum: Kabul edildi
- Tarih: 2026-12-04
- İlgili: ADR 0003'ün yerini alır. Kullanım: ADR 0008.

## Bağlam
Kullanıcı, Termius'taki gibi host kartında parola ve anahtar tanımlamak ve
anahtarları ayrı bir "Anahtarlık" ekranında görmek istedi. ADR 0003 gizli
bilgi saklamayı yasaklıyor, gerekirse yalnızca GNOME Anahtarlığı'nı
(Secret Service) öneriyordu. İki seçenek kullanıcıya soruldu:

1. GNOME Anahtarlığı: oturum açınca kilidi açılır, şifreleme sistemindir.
2. Uygulamanın kendi kasası: ana parolayla açılan şifreli dosya; anahtar
   içeriği de kasada durur (Termius gibi).

Kullanıcı **2**'yi seçti: anahtarlar uygulamaya ait olsun, oturum parolasından
bağımsız bir ana parolayla korunsun.

## Karar
- Kasa `~/.config/sshalperen/vault.bin` (`0600`, `secure_fs` ile atomik).
- **Kendi kriptomuz yoktur**; denetlenmiş RustCrypto ilkelleri standart
  biçimde birleştirilir (`store::vault`):
  - ana paroladan anahtar: Argon2id, 64 MiB, 3 tur, kasaya özgü 16 bayt
    rastgele tuz;
  - içerik: XChaCha20-Poly1305, her kayıtta yeni 24 bayt rastgele nonce;
    sürüm, KDF ayarları, tuz ve nonce'u içeren başlık ek doğrulanmış veridir
    (değiştirilirse açılmaz);
  - dosyadan okunan KDF ayarları sınırlanır (kötü niyetli dosya aşırı bellek
    ya da süre istetemez).
- İçerik (`domain::vault::VaultData`): hosta bağlı parola ve anahtar seçimi;
  anahtarlar (ad, algoritma, parmak izi, genel anahtar, OpenSSH biçiminde
  özel anahtar, isteğe bağlı anahtar parolası).
- Ana parola saklanmaz (2026-12-08 eki: kullanıcı isterse GNOME
  Anahtarlığı'nda hatırlanır, ADR 0010). Türetilen anahtar ve içerik yalnızca kilit açıkken
  bellektedir; kilitlenince ve uygulama kapanınca silinir (`zeroize`). Gizli
  değerler `Secret` tipindedir: `Debug` çıktısında görünmez.
- Ana parola en az 8 karakter. Unutulursa kasa kurtarılamaz (arayüzde söylenir).
- Anahtar üretme ve okuma OpenSSH'nin `ssh-keygen` aracıyla yapılır
  (`domain::keygen`); anahtar biçimlerini kendimiz çözmeyiz. Anahtar,
  işlem süresince çalışma dizininde (`$XDG_RUNTIME_DIR`, bellekte, `0700`)
  `0600` geçici dosyadır. Anahtar parolası komut satırına yazılmaz (`ps` ile
  görünür), askpass köprüsüyle verilir (ADR 0008).
- `hosts.toml`a yalnızca gizli olmayan bir işaret yazılır (`vault = true`):
  kartta kasada bilgi olduğunu göstermek için.
- **Ek (kilit açma):** kasa yalnızca uygulama açılışında sorulur. Vazgeçilirse
  bağlanırken yeniden sorulmaz; oturum kasasız açılır (ssh gerekirse terminalde
  sorar). Kilidi açmak için yalnızca kullanıcının kendi tıklaması kalır
  (Anahtarlık, düzenleme paneli). Arayüzde "kilitle" düğmesi yoktur; kasa
  uygulama kapanınca kilitlenir. Otomatik kilitleme ileride ayarla gelebilir.
- **Ek (anahtar dosyasının parolası):** hostun diskteki anahtar dosyasının
  (`IdentityFile`) parolası hostun kasa kaydında (`key_passphrase`) durur;
  anahtarlıktaki anahtarın parolası anahtarın kendisindedir.

## Neden ssh-key crate'i değil
İlk denemede `ssh-key` 0.6 kullanıldı; bağımlılıklarında bilinen açıklar
(RUSTSEC-2026-0387, RUSTSEC-2026-0620, RUSTSEC-2023-0071) var ve düzeltilmiş
sürümü henüz kararlı değil. `ssh-keygen` zaten gerekli `openssh-client`
paketindedir ve sistem güncellemeleriyle yamalanır.

## Sonuçlar
- Uygulama dosyaları çalınırsa güvenlik ana parolanın gücüne bağlıdır
  (Argon2id kaba kuvveti pahalılaştırır ama zayıf parolayı kurtarmaz).
- Kilit açıkken aynı kullanıcı olarak çalışan bir süreç belleği okuyabilir;
  bu, tehdit modelinin kapsamı dışındadır (SECURITY.md).
- Senkronizasyon, dışa aktarma, otomatik kilitleme ileride ayrı kararlarla.

## Ek (2026-12-18): parola değiştirirken şu anki parola
Ana parola değiştirilirken şu anki parola da sorulur. Doğrulama için kod
yazılmaz: diskteki kasa o parolayla açılır (aynı Argon2id + AEAD denetimi);
açılmazsa değişiklik yapılmaz ve pencere hatayla yeniden açılır. Kilidi açık
bırakılmış uygulamadan parolayı bilmeyen biri kasayı kendi parolasına
geçiremez.
