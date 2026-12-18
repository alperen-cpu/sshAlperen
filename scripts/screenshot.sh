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
