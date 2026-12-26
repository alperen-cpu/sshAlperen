#!/usr/bin/env bash
# Duman testi: arayüz şablonları, CSS ve açılış akışı gerçekten çalışıyor mu?
#
# Birim testlerin yakalayamadığı hataları yakalar: bozuk .ui XML'i, şablon/kod
# uyuşmazlığı, geçersiz CSS özelliği, açılışta GTK uyarıları.
#
# - Uygulamayı geçici bir ev dizini ve sahte ~/.ssh/config ile başlatır
#   (gerçek dosyalarına dokunmaz).
# - Pencere eylemlerini D-Bus üzerinden tetikler (arama, yerel sekme, tercihler,
#   host ekleme/düzenleme pencereleri).
# - Günlükte herhangi bir GTK/GLib uyarısı ya da kritik hata varsa başarısız olur.
#
# Masaüstü oturumu gerektirir (Wayland/X11); yoksa atlanır.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$ROOT/target/debug/sshalperen"
APP_ID="io.github.alperen_cpu.SshAlperen.Devel"
OBJ="/io/github/alperen_cpu/SshAlperen/Devel/window/1"

echo "→ XML denetimi"
python3 -I - "$ROOT"/crates/app/resources/ui/*.ui "$ROOT"/crates/app/resources/*.xml <<'PY'
import sys, xml.etree.ElementTree as ET
bad = 0
for path in sys.argv[1:]:
    try:
        ET.parse(path)
    except ET.ParseError as e:
        print(f"  HATA {path}: {e}"); bad += 1
sys.exit(1 if bad else 0)
PY

if [[ -z "${WAYLAND_DISPLAY:-}" && -z "${DISPLAY:-}" ]]; then
  echo "→ Masaüstü oturumu yok; arayüz duman testi atlandı."
  exit 0
fi

cargo build -q -p sshalperen

# Kendi D-Bus oturumunda çalış: açık bir `make run` penceresi varsa eylemler
# ona gitmesin ve uygulama ona devredip kapanmasın.
if [[ -z "${SMOKE_PRIVATE_BUS:-}" ]]; then
  # Oturumun başlattığı servislerin (portal vb.) gürültüsü ayrı dosyaya.
  SMOKE_PRIVATE_BUS=1 exec dbus-run-session -- "$0" "$@" 2>"$ROOT/target/smoke-bus.log"
fi

WORK="$(mktemp -d)"
trap 'kill "${PID:-}" 2>/dev/null || true; rm -rf "$WORK"' EXIT
source "$ROOT/scripts/fixture.sh"
make_fixture "$WORK"

echo "→ Uygulama başlatılıyor (geçici ev dizini)"
HOME="$WORK" XDG_CONFIG_HOME="$WORK/.config" SSHALPEREN_LOG=info SSHALPEREN_SMOKE=1 SSHALPEREN_UPDATE_BASE=http://127.0.0.1:9 ADW_DISABLE_PORTAL=1 GTK_USE_PORTAL=0 \
  "$BIN" >"$WORK/log" 2>&1 &
PID=$!

dbus() { gdbus call --session --dest "$APP_ID" --object-path "$OBJ" "$@" >/dev/null; }
wait_s() { timeout "$1" tail -f /dev/null || true; }

# Pencere, eylem arayüzü (org.gtk.Actions) D-Bus'ta görünene kadar bekle.
for _ in $(seq 1 40); do
  gdbus introspect --session --dest "$APP_ID" --object-path "$OBJ" 2>/dev/null \
    | grep -q org.gtk.Actions && break
  kill -0 "$PID" 2>/dev/null || break
  wait_s 0.25
done

# Eylem adı ve (varsa) parametresi; dialoglar şablonlarını yükler.
ACTIONS=(
  "search|[]"
  "local-tab|[]"
  "split-right|[]"
  "split-down|[]"
  "broadcast|[]"
  "snippets|[]"
  "manage-snippets|[]"
  "detach-pane|[]"
  "preferences|[]"
  "ai-hosts|[]"
  "new-host|[]"
  "edit-host|[<'c:db'>]"
  "edit-host|[<'s:1'>]"
  "keychain|[]"
  "check-updates|[]"
)
for spec in "${ACTIONS[@]}"; do
  action="${spec%%|*}"; param="${spec#*|}"
  echo "→ eylem: $action $param"
  dbus --method org.gtk.Actions.Activate "$action" "$param" '{}' || { echo "  eylem çağrılamadı"; FAIL=1; }
  wait_s 0.7
done

if ! kill -0 "$PID" 2>/dev/null; then
  echo "✗ Uygulama kapandı/çöktü"; cat "$WORK/log"; exit 1
fi
kill "$PID"; wait "$PID" 2>/dev/null || true

if ! grep -q "gizli şablonlar yüklendi" "$WORK/log"; then
  echo "✗ Gizli şablonlar yüklenmedi (SSHALPEREN_SMOKE)"; FAIL=1
fi

# Bilinen zararsız satırlar dışında her uyarı hatadır.
PROBLEMS="$(grep -E "WARNING|CRITICAL|ERROR|panicked" "$WORK/log" | grep -v -i "portal setting" || true)"
if [[ -n "$PROBLEMS" || -n "${FAIL:-}" ]]; then
  echo "✗ Duman testi başarısız:"; echo "$PROBLEMS"; exit 1
fi
echo "✓ Duman testi geçti"
