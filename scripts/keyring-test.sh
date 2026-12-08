#!/usr/bin/env bash
# Ana parolayı hatırlama (ADR 0010) testini gerçek bir Secret Service'e karşı
# koşturur: geçici bir ev dizininde ve özel D-Bus oturumunda kendi
# gnome-keyring-daemon'ını başlatır. Kullanıcının anahtarlığına dokunmaz.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
command -v gnome-keyring-daemon >/dev/null || { echo "gnome-keyring-daemon yok; atlandı"; exit 0; }

if [[ -z "${KEYRING_TEST_INNER:-}" ]]; then
  WORK="$(mktemp -d)"
  trap 'rm -rf "$WORK"' EXIT
  # Derleme kendi ortamında, testten önce (cargo ev dizinine bağlıdır).
  cargo test --no-run -q -p sshalperen
  KEYRING_TEST_INNER="$WORK" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" \
    RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
    dbus-run-session -- "$0" 2>"$WORK/bus.log"
  exit $?
fi

WORK="$KEYRING_TEST_INNER"
export HOME="$WORK" XDG_DATA_HOME="$WORK/.local/share" XDG_RUNTIME_DIR="$WORK/run"
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
eval "$(printf 'deneme' | gnome-keyring-daemon --unlock --components=secrets)"
cd "$ROOT"
SSHALPEREN_KEYRING_TEST=1 cargo test -q -p sshalperen remember_load_forget
