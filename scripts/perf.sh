#!/usr/bin/env bash
# Performans testi: 1000 sahte hostla (PERF_HOSTS) arayüz akıcı mı?
#
# Uygulama geçici ev dizininde, bellekteki sahte host kütüphanesiyle açılır
# (gerçek dosyalarına dokunmaz) ve `src/perf.rs` senaryosunu kendisi oynatır:
# arama, kaydırma, liste görünümü, görünümler, bağlanma, toplu işlem, SFTP.
# Herhangi bir adımda ana döngü sınırdan uzun tıkanırsa başarısız olur.
#
# Masaüstü oturumu gerektirir (Wayland/X11); yoksa atlanır.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$ROOT/target/debug/sshalperen"
HOSTS="${PERF_HOSTS:-1000}"

if [[ -z "${WAYLAND_DISPLAY:-}" && -z "${DISPLAY:-}" ]]; then
  echo "→ Masaüstü oturumu yok; performans testi atlandı."
  exit 0
fi

cargo build -q -p sshalperen

# Kendi D-Bus oturumunda: açık bir geliştirme penceresine devredilmesin.
if [[ -z "${PERF_PRIVATE_BUS:-}" ]]; then
  PERF_PRIVATE_BUS=1 exec dbus-run-session -- "$0" "$@" 2>"$ROOT/target/perf-bus.log"
fi

WORK="$(mktemp -d)"
trap 'cp "$WORK/log" "$ROOT/target/perf.log" 2>/dev/null; rm -rf "$WORK"' EXIT
source "$ROOT/scripts/fixture.sh"
make_fixture "$WORK"

# Yazılımsal çizici: GPU çizicileri bir düğüm türünü ilk çizerken sürücüde
# gölgelendirici derler (bir kerelik 150–400 ms, makineye göre değişir). Test
# uygulamanın kendi işini ölçsün, sürücünün ısınmasını değil; cairo her kareyi
# işlemcide çizdiği için çizim maliyeti açısından daha da katıdır.
echo "→ $HOSTS sahte hostla senaryo çalışıyor"
GSK_RENDERER=${PERF_RENDERER:-cairo} HOME="$WORK" XDG_CONFIG_HOME="$WORK/.config" SSHALPEREN_LOG=${PERF_LOG:-info} SSHALPEREN_PERF="$HOSTS" \
  SSHALPEREN_UPDATE_BASE=http://127.0.0.1:9 ADW_DISABLE_PORTAL=1 GTK_USE_PORTAL=0 \
  timeout 180 "$BIN" >"$WORK/log" 2>&1 || true

grep -E "en uzun tıkanma|ilk kare" "$WORK/log" | sed -E 's/^.*INFO [^ ]+ //; s/^/  /' || true
if grep -q "PERF GEÇTİ" "$WORK/log"; then
  echo "✓ Performans testi geçti"
  exit 0
fi
echo "✗ Performans testi başarısız:"
grep -E "PERF BAŞARISIZ|panicked|CRITICAL" "$WORK/log" || tail -20 "$WORK/log"
exit 1
