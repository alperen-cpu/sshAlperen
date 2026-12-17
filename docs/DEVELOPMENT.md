# Geliştirme

Uzak CI yok: kontroller yerelde, `make` ile çalışır. Commit'ler yedek
amaçlıdır; yarım iş de commit'lenebilir. Bir iş ancak `make check` geçince
"bitti" sayılır ve `ROADMAP.md`de işaretlenir.

## İlk kurulum

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev build-essential pkg-config
make tools        # bacon, cargo-audit, cargo-deny (~/.cargo/bin)
```

VS Code repo'yu açınca önerilen eklentileri sorar (`.vscode/extensions.json`):
rust-analyzer, Even Better TOML, CodeLLDB, XML. Kaydederken biçimlendirme ve
clippy kendiliğinden çalışır.

## Günlük döngü

| Ne | Komut |
|---|---|
| Kaydettikçe arka planda kontrol | `make watch` (bacon: `c` clippy, `t` test, `r` çalıştır) |
| Uygulamayı çalıştır | `make run` (ya da VS Code'da Ctrl+Shift+B) |
| Hata ayıklayıcıyla | VS Code → Run and Debug → "sshAlperen (hata ayıklama)" |
| Testler | `make test` |
| İş bitince | `make fmt && make check` |

## Geliştirme sürümü ile günlük sürüm

Uygulama tek örnek çalışır. Debug derlemesi (`make run`) ayrı bir kimlikle
(`io.github.alperen_cpu.SshAlperen.Devel`) açılır. Böylece günlük
kullandığın sürüm açıkken de yeni sürümü deneyebilirsin. Geliştirme sürümünün
başlık çubuğu çizgilidir ve başlığında "(geliştirme)" yazar.

İkisi aynı ayar dosyasını kullanır. Ayarlarla ilgili bir şey denerken
gerçek dosyana dokunmamak için `make run-clean` kullan: ayarlar
`target/dev-config/` altında tutulur.

## Arayüz üzerinde çalışma

- Düzen: `crates/app/resources/ui/*.ui`, görünüm: `crates/app/resources/style.css`.
- `make inspect` GTK Inspector'ı açar: widget ağacını gezebilir, CSS'i canlı
  deneyebilirsin. Beğendiğin CSS'i `style.css`e taşı.
- `make screenshot` arayüzü sahte hostlarla açar ve `target/screenshot.png`
  olarak kaydeder (`SCHEME=dark` ile koyu). Belirli bir ekran için:
  `scripts/screenshot.sh /tmp/a.png dark local-tab` (sondaki liste, görüntüden
  önce çalışacak pencere eylemleri). Yalnızca geliştirme sürümünde çalışır
  (`src/devtools.rs`); açık bir `make run` penceresini etkilemez.
- `.ui` ve `.css` dosyaları derlemeye gömülür; değiştirdikten sonra yeniden
  çalıştırmak yeterli (`build.rs` değişikliği algılar).

## Kurulum ve paket

- `make install`: optimize derler ve kullanıcıya kurar (`~/.local`, sudo
  gerekmez). Uygulama menüsünde "sshAlperen" olarak görünür. `make uninstall`
  kaldırır; ayarlar ve `hosts.toml` kalır.
- `make deb`: `target/sshalperen_<sürüm>_<mimari>.deb`. Kurmak için
  `sudo apt install ./target/sshalperen_*.deb`.
- Kurulu sürüm ile `make run` yan yana çalışır (ayrı uygulama kimliği).

## Sürüm yayımlama (ADR 0012)

1. `Cargo.toml`daki `workspace.package.version` değerini artır, commit'le.
2. `make publish`: ağaç temiz mi, etiket var mı denetler; `.deb` ve tek
   dosyalık programı `target/dist/<sürüm>/` altına koyar, her birini imzalar
   ve doğrular, `v<sürüm>` etiketini gönderir, `gh release create` ile
   yayımlar. Notlar için `RELEASE_NOTES=dosya.md make publish`; verilmezse
   GitHub otomatik üretir.

İmza anahtarı: `~/.config/sshalperen-release/release_ed25519` (depoda değil).
Ortak anahtarı `data/release-signing.pub`. **Yedekle**: kaybolursa yayımlanmış
programlar yeni sürümleri kurmaz, kullanıcılar bir kez elle güncellemek
zorunda kalır. Parola eklemek için `ssh-keygen -p -f <dosya>`.

Güncellemeyi yerelde denemek için (yalnızca geliştirme derlemesi):
`SSHALPEREN_UPDATE_BASE=http://127.0.0.1:8765` denetimi
`<adres>/latest.json` ve `<adres>/download/v<sürüm>/<dosya>` yollarına
yönlendirir.

## Günlükler

`SSHALPEREN_LOG` düzeyi seçer (`make run` varsayılanı `debug`):

```bash
make run LOG=trace
make run LOG=sshalperen=debug,warn
```

## Kalite kapısı: `make check`

1. `cargo fmt --check`
2. `cargo clippy -D warnings` (workspace lint kuralları `Cargo.toml`de)
3. `cargo test`
4. `scripts/smoke.sh`: arayüz duman testi. Tüm `.ui` dosyalarının XML'ini
   denetler, uygulamayı geçici bir ev dizini ve sahte hostlarla açar,
   pencere eylemlerini D-Bus üzerinden tetikler. Günlükte **tek bir** GTK
   uyarısı bile varsa başarısız olur (bozuk şablon, geçersiz CSS özelliği…).
   Masaüstü oturumu yoksa atlanır. Yeni bir pencere eylemi eklenince
   betikteki eylem listesine de ekle.
5. `scripts/perf.sh` (`make perf`): performans testi. Uygulamayı geçici ev
   dizininde, bellekte 1000 sahte hostla (`SSHALPEREN_PERF`, yalnızca
   geliştirme sürümü; gerçek dosyalara dokunmaz) açar ve `src/perf.rs`
   senaryosunu oynatır: arama, kaydırma, liste/ızgara, görünümler, bağlanma,
   toplu seçim ve işlem, SFTP yer seçimi. Ana döngü bir adımda 300 ms'den
   uzun tıkanırsa başarısız olur. Yazılımsal çiziciyle (cairo) çalışır: GPU
   sürücüsünün bir kerelik gölgelendirici derlemesi ölçüme karışmasın.
   `make perf HOSTS=5000` ile host sayısı, `PERF_LOG=sshalperen::perf=debug`
   ile tek tek tıkanmalar (`target/perf.log`) görülür. Ekranlara uzun liste
   eklerken senaryoya bir adım ekle.
6. `cargo audit`: bağımlılıklarda bilinen açık
7. `cargo deny check`: lisans, kaynak ve açık politikası (`deny.toml`)

Bağımlılık eklerken ya da güncellerken `make audit deny` ayrıca çalıştırılmalı.

`model/keyring.rs` (ana parolayı GNOME Anahtarlığı'nda hatırlama, ADR 0010)
değişince `make keyring-test` de çalıştır: test, geçici bir ev dizininde kendi
`gnome-keyring-daemon`ını açar; gerçek anahtarlığına yazmaz. `make check`
içinde değildir (D-Bus oturumu ve anahtarlık servisi ister).

SFTP istemcisi ve aktarım testleri (`model::sftp`, `model::files`) gerçek
OpenSSH sunucusunu, ağ olmadan doğrudan çalıştırır:
`/usr/lib/openssh/sftp-server` (`openssh-sftp-server` paketi). Yoksa uzak
kısımları atlanır.

## Git

- Depo SHA-256 nesne biçimini kullanıyor. GitHub bunu saklıyor ve
  gösteriyor, ama GitHub Actions gibi bazı araçlar desteklemiyor.
- `target/` dışında her şey izlenir; `.vscode/` ortak proje ayarıdır.
