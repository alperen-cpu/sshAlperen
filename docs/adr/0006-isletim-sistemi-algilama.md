# ADR 0006: Sunucu işletim sistemi, ikinci ve etkileşimsiz bir SSH ile algılanır

- Durum: Kabul edildi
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
- Tercihlerde kapatılabilir (`sessions.detect_os`, varsayılan açık).
- Hızlı bağlanmada (kayıtlı olmayan adres) algılama yapılmaz.

## Sonuçlar
- Hosta, kullanıcının açtığı bağlantıya ek olarak bir kez daha bağlanılır
  (sunucu günlüğünde ikinci bir oturum görünür). SECURITY.md ilke 5 buna göre
  güncellendi.
- Parolayla girilen hostlarda simge otomatik gelmez; elle seçilir.
- `ControlMaster` (Faz 3) gelince algılama mevcut bağlantıyı paylaşabilir ve
  ikinci kimlik doğrulamaya gerek kalmaz.
