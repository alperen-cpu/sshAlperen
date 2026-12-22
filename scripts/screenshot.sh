#!/usr/bin/env bash
# Arayüzün ekran görüntüsünü alır (sahte hostlarla, geçici ev dizininde).
# Kullanım: scripts/screenshot.sh [çıktı.png] [light|dark] [eylem,eylem…]
# Örnek: scripts/screenshot.sh /tmp/a.png dark local-tab
# İsteğe bağlı: SSHALPEREN_SCREENSHOT_SIZE=1280x800 (pencere boyutu),
# SSHALPEREN_SCREENSHOT_WAIT=6000 (çekmeden önce bekleme, ms),
# SSHALPEREN_SCREENSHOT_TIMEOUT=30 (uygulamanın en uzun çalışma süresi, sn).
# Görüntüyü uygulamanın kendisi kaydeder (SSHALPEREN_SCREENSHOT, yalnızca
# geliştirme sürümü); masaüstü oturumu gerekir.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$(realpath -m "${1:-$ROOT/target/screenshot.png}")"
SCHEME="${2:-light}"
ACTIONS="${3:-}"
source "$ROOT/scripts/fixture.sh"

cargo build -q -p sshalperen
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
make_fixture "$WORK"
# SFTP görüntüsü için örnek ev dizini içeriği (tuvaldeki dosyalar).
mkdir -p "$WORK/Belgeler" "$WORK/İndirilenler" "$WORK/projeler"
for f in app-v2.4.1.tar.gz:48M nginx.conf:3K notlar.md:9K ekran.png:640K .bashrc:4K; do
  truncate -s "${f#*:}" "$WORK/${f%%:*}"
done
# "Diskteki anahtarları kasaya al" için (ADR 0026): kayıtlı hostun yolundaki
# anahtar gerçekten var (geçici, parolasız); db'nin yolundaki dosya yok.
if command -v ssh-keygen >/dev/null; then
  ssh-keygen -q -t ed25519 -N '' -C ornek -f "$WORK/.ssh/id_ed25519" >/dev/null
fi
printf 'Host db\n  IdentityFile ~/.ssh/eski_anahtar\n' >> "$WORK/.ssh/config"
# Oturum kayıtları ekranı için örnek kayıtlar (ADR 0024 biçimi).
LOGS="$WORK/.local/share/sshalperen/oturum-kayitlari"
mkdir -p "$LOGS" && chmod 700 "$WORK/.local/share/sshalperen" "$LOGS"
printf '# sshAlperen oturum kaydı\n# Oturum: web-1\n# Hedef: deploy@10.0.0.5\n# Başlangıç: 2026-12-19 10:15:00\n[10:15:02] deploy@web-1:~$ uptime\n[10:15:02]  10:15:02 up 41 days,  3:12,  1 user,  load average: 0.12, 0.09, 0.05\n[10:15:09] deploy@web-1:~$ sudo systemctl restart nginx\n[10:15:11] deploy@web-1:~$ systemctl is-active nginx\n[10:15:11] active\n# 10:16:40 Bağlantı bitti (çıkış 0)\n# 10:16:40 Oturum kapatıldı\n' > "$LOGS/2026-12-19_101500_web-1.log"
printf '# sshAlperen oturum kaydı\n# Oturum: db\n# Hedef: postgres@10.0.0.9\n# Başlangıç: 2026-12-18 17:42:10\n[17:42:12] postgres@db:~$ df -h /var/lib/postgresql\n' > "$LOGS/2026-12-18_174210_db.log"
chmod 600 "$LOGS"/*.log
touch -d '2026-12-18 17:50' "$LOGS/2026-12-18_174210_db.log"
# Tasarımın yazı tipleri (yoksa indirilir; yalnızca geçici ev dizinine).
"$ROOT/scripts/fonts.sh" >/dev/null || true
if [ -d "$ROOT/target/fonts" ]; then
  mkdir -p "$WORK/.local/share/fonts" && cp "$ROOT/target/fonts/"* "$WORK/.local/share/fonts/"
fi

case "$SCHEME" in
  dark) ADW="prefer-dark" ;;
  *) ADW="prefer-light" ;;
esac
HOME="$WORK" XDG_CONFIG_HOME="$WORK/.config" ADW_DEBUG_COLOR_SCHEME="$ADW" \
  SSHALPEREN_SCREENSHOT="$OUT" SSHALPEREN_SCREENSHOT_ACTIONS="$ACTIONS" SSHALPEREN_LOG=info \
  SSHALPEREN_SCREENSHOT_SIZE="${SSHALPEREN_SCREENSHOT_SIZE:-}" \
  SSHALPEREN_SCREENSHOT_WAIT="${SSHALPEREN_SCREENSHOT_WAIT:-}" \
  timeout "${SSHALPEREN_SCREENSHOT_TIMEOUT:-30}" "$ROOT/target/debug/sshalperen"
echo "→ $OUT"
