#!/usr/bin/env bash
# Ubuntu/Debian paketi üretir: target/sshalperen_<sürüm>_<mimari>.deb
# Optimize derlemeyi kullanır; sistem kütüphaneleri bağımlılık olarak yazılır.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(dpkg --print-architecture)"
APP_ID="io.github.alperen_cpu.SshAlperen"

cargo build --release --locked -p sshalperen

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
chmod 755 "$STAGE"
install -Dm755 target/release/sshalperen "$STAGE/usr/bin/sshalperen"
sed "s|@BINDIR@|/usr/bin|" "data/$APP_ID.desktop.in" \
  | install -Dm644 /dev/stdin "$STAGE/usr/share/applications/$APP_ID.desktop"
install -Dm644 "data/icons/$APP_ID.svg" "$STAGE/usr/share/icons/hicolor/scalable/apps/$APP_ID.svg"
install -Dm644 LICENSE "$STAGE/usr/share/doc/sshalperen/copyright"
install -Dm644 THIRD_PARTY_NOTICES.md "$STAGE/usr/share/doc/sshalperen/THIRD_PARTY_NOTICES.md"

mkdir -p "$STAGE/DEBIAN"
cat > "$STAGE/DEBIAN/control" <<CTRL
Package: sshalperen
Version: $VERSION
Architecture: $ARCH
Maintainer: alperen-cpu
Section: net
Priority: optional
Depends: libgtk-4-1 (>= 4.18), libadwaita-1-0 (>= 1.8), libvte-2.91-gtk4-0 (>= 0.80), openssh-client, fonts-inter, fonts-jetbrains-mono
Homepage: https://github.com/alperen-cpu/sshAlperen
Description: Güvenlik öncelikli SSH istemcisi
 OpenSSH üzerinde çalışan, ~/.ssh/config'i okuyan, gruplar, etiketler ve
 sekmeler, bölünmüş ekran ve SFTP sunan masaüstü SSH istemcisi. Parolalar
 ve anahtarlar yalnızca şifreli kasada durur.
CTRL

OUT="target/sshalperen_${VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT" >/dev/null
echo "→ $OUT"
