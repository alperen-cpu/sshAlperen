# ADR 0023: Sekmeler arası bağlantı paylaşımı

- Durum: Kabul edildi
- Tarih: 2026-12-18
- İlgili: ADR 0006 (algılama için oturum içi paylaşım), ADR 0008 (askpass),
  ADR 0011 (SFTP).

## Bağlam
Aynı hosta ikinci sekme, yan bölme ya da SFTP açmak her seferinde yeni bir
ssh bağlantısı demekti: parola/2FA yeniden sorulur, açılış yavaştır. OpenSSH
bunu `ControlMaster` ile çözer; ADR 0006 soketi yalnızca algılama için ve
yalnızca o oturum sürerken açıyordu.

## Karar
- Tercihlerde "Bağlantıyı paylaş" (Hostlar grubunda), **varsayılan kapalı**.
- Açıksa oturum ve SFTP komutu `-o ControlMaster=auto -o ControlPath=<soket>
  -o ControlPersist=60` ile çalışır (`domain::Control::Shared`). İlk bağlantı
  ana bağlantıyı arka plana alır; sonrakiler kimlik doğrulamadan onu kullanır.
  Bir sekmeyi kapatmak diğerlerini etkilemez.
- Soket hedef başına birdir (`SessionSpec::share_key`: takma ad ya da
  kullanıcı/host/port ve atlama hostları). Anahtar dosyası anahtara dahil
  değildir (kasadaki anahtar her sekmede başka geçici dosyadır): aynı hedefe
  ilk girişte kullanılan kimlik geçerlidir.
- Soket yolu ADR 0006'daki gibi: bu sürecin çalışma dizininde
  (`$XDG_RUNTIME_DIR/sshalperen/<pid>`, `0700`), rastgele adlı. Çalışma
  dizini yoksa paylaşım açılmaz.
- Son oturum kapandıktan 60 sn sonra ana bağlantı kendiliğinden biter;
  uygulama kapanırken açık olanlar `ssh -O exit` ile kapatılır
  (`SessionSpec::control_exit_command`, kabuksuz argv).
- İşletim sistemi algılaması da bu soketi kullanır.
- Kapalıyken eski davranış (ADR 0006): soket yalnızca algılama için ve
  `ControlPersist=no`.

## Sonuçlar
- Ana bağlantı açıkken aynı kullanıcının süreçleri soket üzerinden sunucuda
  kimlik doğrulamadan komut çalıştırabilir (ADR 0006 sonuçları); pencere
  son sekmeden sonra en çok 60 sn daha açık kalır. Bu yüzden varsayılan
  kapalıdır.
- İlk sekmenin port yönlendirmeleri (ADR 0022) ana bağlantıya aittir: o
  sekme kapansa da ana bağlantı sürdükçe açık kalır.
- Ağ koparsa aynı hosttaki tüm sekmeler birlikte düşer; yeniden bağlanınca
  ssh bayat soketi silip yeni ana bağlantı kurar.
- Kullanıcının `~/.ssh/config`teki `ControlMaster`/`ControlPath`/
  `ControlPersist` ayarları bu oturumlarda komut satırıyla geçersiz kılınır.
