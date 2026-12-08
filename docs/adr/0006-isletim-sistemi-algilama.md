# ADR 0006: Sunucu işletim sistemi, ikinci ve etkileşimsiz bir SSH ile algılanır

- Durum: Kabul edildi (2026-12-04 ekiyle güncellendi)
- Tarih: 2026-12-04

## Bağlam
Termius gibi host kartında sunucunun dağıtım simgesi (Ubuntu, Debian,
CentOS…) isteniyor. Oturum, VTE içindeki gerçek bir `ssh` sürecidir.
Uygulama terminal akışını okumaz ve okumamalı: içerik günlüğe ya da modele
girmemeli (SECURITY.md ilke 6). Terminale gizlice komut yazmak da kullanıcının
oturumunu bozar.

## Karar
- Oturum ~4 saniye ayakta kalırsa, aynı hedefe **ikinci** bir `ssh`
  çalıştırılır: `-T -o BatchMode=yes -o ConnectTimeout=10`, aynı
  kullanıcı/port/anahtar/atlama ayarları, sabit uzak komut
  `cat /etc/os-release 2>/dev/null || uname -s`. argv
  `SessionSpec::probe_command` içinde üretilir.
- `BatchMode`: parola ya da anahtar parolası **sorulmaz**, bilinmeyen host
  anahtarı **kabul edilmez** (host anahtarı denetimi gevşetilmez). Bu yüzden
  yalnızca ssh-agent ya da parolasız anahtarla girilen hostlarda çalışır;
  diğerlerinde sessizce vazgeçilir.
- Süreç kabuksuz başlar; stdin `/dev/null`, stderr atılır. Çıktının en fazla
  16 KiB'ı okunur, 20 saniyede bitmezse süreç sonlandırılır.
- Çıktı güvenilmez sayılır: yalnızca bilinen dağıtım adlarıyla eşleştirilir
  (`OsKind::detect`). Metnin kendisi saklanmaz, gösterilmez, günlüğe yazılmaz.
  `hosts.toml`a yalnızca `os = "ubuntu"` gibi bir kimlik yazılır.
- Hostun işletim sistemi zaten biliniyorsa (algılanmış ya da elle seçilmiş)
  algılama yapılmaz. Kullanıcı düzenleme penceresinden elle seçebilir;
  "Otomatik" seçimi bir sonraki bağlantıda yeniden algılatır.
- Her zaman açıktır; tercihlerde ayarı yoktur (eski `sessions.detect_os` yok sayılır).
- Hızlı bağlanmada (kayıtlı olmayan adres) algılama yapılmaz.

## Sonuçlar
- Hosta, kullanıcının açtığı bağlantıya ek olarak bir kez daha bağlanılır
  (sunucu günlüğünde ikinci bir oturum görünür). SECURITY.md ilke 5 buna göre
  güncellendi.
- Parolayla girilen hostlarda simge otomatik gelmez; elle seçilir.
- `ControlMaster` (Faz 3) gelince algılama mevcut bağlantıyı paylaşabilir ve
  ikinci kimlik doğrulamaya gerek kalmaz.

## Ek (2026-12-04): Bağlantı paylaşımı ile algılama

İlk sürüm parolayla girilen hostlarda çalışmadı (kullanıcıların çoğu parola
kullanıyor) ve elle seçim kullanıcıya iş çıkardı. Karar güncellendi:

- Algılama gerekecekse (ayar açık, host kayıtlı, işletim sistemi bilinmiyor)
  oturum `-o ControlMaster=yes -o ControlPath=<soket> -o ControlPersist=no`
  ile başlatılır. Soket `$XDG_RUNTIME_DIR/sshalperen/<rastgele uuid>`
  yolundadır; dizin `0700` (`secure_fs::ensure_private_dir`), soketi `ssh`
  `0600` olarak oluşturur. `XDG_RUNTIME_DIR` yoksa paylaşım açılmaz (`/tmp`e
  düşülmez). Yol `RuntimePath` tipiyle doğrulanır (`%`, `~`, boşluk yok).
- `ssh` soketi ancak kullanıcı giriş yaptıktan sonra açar. Uygulama soketi
  saniyede bir yoklar (en çok 3 dakika); soket belirince algılama
  `-o ControlMaster=no -o ControlPath=<soket>` ile **aynı bağlantı
  üzerinden** çalışır: yeni kimlik doğrulama, ikinci giriş yoktur.
- Soket yoksa (paylaşım açılamadı) eski davranış sürer: `BatchMode` ile ayrı
  bağlantı (yalnızca anahtarlı hostlarda başarılı olur).
- `ControlPersist=no`: oturum kapanınca ana bağlantı ve soket de kapanır.
  Her sekmenin kendi soketi vardır; sekmeler arasında paylaşım yoktur.
- Elle işletim sistemi seçimi kaldırıldı; düzenleme penceresinde alan yok.
  Kayıtlı hostun adresi değişirse kayıtlı işletim sistemi silinir ve bir
  sonraki bağlantıda yeniden algılanır.

### Sonuçlar
- Oturum sürerken, **aynı kullanıcı** olarak çalışan başka bir süreç soket
  üzerinden sunucuda parola sormadan komut çalıştırabilir. Aynı kullanıcının
  süreçleri zaten terminale ve ssh-agent'a erişebildiği için tehdit modeline
  yeni bir saldırgan eklenmez, ama pencere biraz genişler. Soket yalnızca
  algılama gerektiğinde (her host için genellikle yalnızca ilk bağlantıda)
  açılır ve tercihlerden tamamen kapatılabilir.
- Kullanıcının `~/.ssh/config`teki `ControlMaster`/`ControlPath` ayarları bu
  oturumlarda komut satırı seçenekleriyle geçersiz kılınır.
