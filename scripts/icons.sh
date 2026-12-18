#!/usr/bin/env bash
# Tasarım tuvalinin çizgi (stroke) tabanlı simgelerini GTK sembolik simgesine
# çevirir: GTK sembolik simgeyi yeniden renklendirirken çizgiyi dolguya
# çevirdiği için çizgiler önce dolgu konturuna dönüştürülür (picosvg).
# Kaynak: crates/app/resources/icons/src/*.svg → icons/scalable/actions/.
# picosvg yoksa: python3 -m venv /tmp/v && /tmp/v/bin/pip install picosvg,
# sonra PICOSVG=/tmp/v/bin/picosvg scripts/icons.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ICONS="$ROOT/crates/app/resources/icons"
PICOSVG="${PICOSVG:-picosvg}"
for src in "$ICONS"/src/*.svg; do
  out="$ICONS/scalable/actions/$(basename "$src")"
  "$PICOSVG" "$src" | tr -d '\n' | sed 's#<defs/>##; s#  *# #g' > "$out"
  echo >> "$out"
done
echo "→ $(ls "$ICONS"/src/*.svg | wc -l) simge"
