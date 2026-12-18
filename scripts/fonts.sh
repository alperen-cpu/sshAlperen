#!/usr/bin/env bash
# Tasarımın yazı tiplerini (Inter, JetBrains Mono) target/fonts altına indirir.
# Yalnızca ekran görüntüleri için: screenshot.sh bunları geçici ev dizinine
# koyar, sisteme bir şey kurulmaz. Kurulu uygulamada .deb bağımlılığıdır
# (fonts-inter, fonts-jetbrains-mono).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/target/fonts"
[ -d "$DEST" ] && exit 0
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
(cd "$TMP" && apt-get download -q fonts-inter fonts-jetbrains-mono >/dev/null)
for deb in "$TMP"/*.deb; do dpkg-deb -x "$deb" "$TMP/x"; done
mkdir -p "$DEST"
find "$TMP/x" \( -name '*.ttf' -o -name '*.otf' \) -exec cp {} "$DEST/" \;
echo "→ $DEST"
