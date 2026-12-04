#!/usr/bin/env bash
# Arayüzün ekran görüntüsünü alır (sahte hostlarla, geçici ev dizininde).
# Kullanım: scripts/screenshot.sh [çıktı.png] [light|dark] [eylem,eylem…]
# Örnek: scripts/screenshot.sh /tmp/a.png dark local-tab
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

case "$SCHEME" in
  dark) ADW="prefer-dark" ;;
  *) ADW="prefer-light" ;;
esac
HOME="$WORK" XDG_CONFIG_HOME="$WORK/.config" ADW_DEBUG_COLOR_SCHEME="$ADW" \
  SSHALPEREN_SCREENSHOT="$OUT" SSHALPEREN_SCREENSHOT_ACTIONS="$ACTIONS" SSHALPEREN_LOG=info \
  timeout 20 "$ROOT/target/debug/sshalperen"
echo "→ $OUT"
