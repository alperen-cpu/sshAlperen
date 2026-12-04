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

WORK="$(mktemp -d)"
trap 'kill "${PID:-}" 2>/dev/null || true; rm -rf "$WORK"' EXIT
mkdir -p "$WORK/.ssh" "$WORK/.config/sshalperen"
chmod 700 "$WORK/.config/sshalperen"
cat > "$WORK/.ssh/config" <<'CFG'
Host web-1 web-2
  User deploy
Host db
  HostName db.internal
Host bastion_eu
  Port 2222
CFG
cat > "$WORK/.config/sshalperen/hosts.toml" <<'TOML'
schema_version = 2
groups = ["Boş grup", "Üretim"]
[hosts.db]
favorite = true
tags = ["pg"]
[hosts.web-1]
group = "Üretim"
tags = ["http", "prod"]
[[saved]]
id = 1
label = "Ev sunucusu"
hostname = "192.168.1.10"
user = "root"
port = 2222
group = "Üretim"
tags = ["nas"]
TOML
chmod 600 "$WORK/.config/sshalperen/hosts.toml"

echo "→ Uygulama başlatılıyor (geçici ev dizini)"
HOME="$WORK" XDG_CONFIG_HOME="$WORK/.config" SSHALPEREN_LOG=info \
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
  "preferences|[]"
  "new-host|[]"
  "edit-host|[<'c:db'>]"
  "edit-host|[<'s:1'>]"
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

# Bilinen zararsız satırlar dışında her uyarı hatadır.
PROBLEMS="$(grep -E "WARNING|CRITICAL|ERROR|panicked" "$WORK/log" | grep -v -i "portal setting" || true)"
if [[ -n "$PROBLEMS" || -n "${FAIL:-}" ]]; then
  echo "✗ Duman testi başarısız:"; echo "$PROBLEMS"; exit 1
fi
echo "✓ Duman testi geçti"
