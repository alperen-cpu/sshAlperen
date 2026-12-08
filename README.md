# sshAlperen

Ubuntu için hafif, yerel (GTK4 + libadwaita) bir SSH istemcisi. Rust ile yazıldı.

- **Hızlı:** Electron/WebView yok. Terminal motoru VTE (GNOME Terminal'in motoru).
- **Güvenilir:** SSH işini sistemdeki OpenSSH yapar; uygulama kendi kripto
  kodunu içermez, parola saklamaz.
- **Senin ayarların:** Hostlar `~/.ssh/config` dosyandan okunur.

## Kurulum

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev build-essential pkg-config
cargo run --release
```

Gereken en düşük sürümler: GTK 4.18, libadwaita 1.8, VTE 0.80 (Ubuntu 26.04).

## Kısayollar

| Tuş | İşlev |
|---|---|
| Ctrl+Shift+K | Host ara / hızlı bağlan |
| Ctrl+Shift+T | Yerel terminal sekmesi |
| Ctrl+Shift+W | Bölmeyi kapat (tek bölmeyse sekmeyi) |
| Ctrl+Shift+E | Ekranı sağa böl (aynı oturum yeni bölmede) |
| Ctrl+Shift+O | Ekranı alta böl |

Bir oturum sekmesini başlığından tutup açık oturumun üstüne sürükle:
bırakacağın kenar (sağ, sol, üst, alt) önizlenir; bırakınca iki oturum aynı
sekmede yan yana / alt alta olur. Bölünmüş ekranda bölmenin üstündeki
şeridi tutup sekme çubuğuna bırakırsan bölme yeniden ayrı sekme olur; başka
bir bölmenin kenarına bırakırsan oraya taşınır.
| Ctrl+Shift+R | Yeniden bağlan (bağlantı koptuysa Enter da olur) |
| Ctrl+Shift+C / V | Kopyala / yapıştır |
| Ctrl+, | Tercihler |

Arama kutusunda Enter: ilk eşleşen host'a, eşleşme yoksa yazılan
`[user@]host[:port]` adresine bağlanır.

## Ayarlar

Tercihler penceresinden (Ctrl+, ya da ☰ menüsü) değiştirilir; değişiklikler
hemen uygulanır ve `~/.config/sshalperen/settings.toml` dosyasına kaydedilir.
Dosya elle de düzenlenebilir:

```toml
[appearance]
color_scheme = "system"   # system | light | dark

[terminal]
font = "JetBrains Mono 11"
scrollback_lines = 10000
```

## Geliştirme

```bash
make tools   # bir kez: bacon, cargo-audit, cargo-deny
make         # tüm komutlar
make run     # geliştirme sürümünü çalıştır
make check   # iş bitince: biçim + lint + test + güvenlik denetimi
```

Ayrıntılar: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Kod yazmadan önce oku: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[SECURITY.md](SECURITY.md), [ROADMAP.md](ROADMAP.md), [docs/adr/](docs/adr/).

## Lisans

GPL-3.0-or-later
