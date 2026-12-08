#!/usr/bin/env bash
# `make publish`: sürüm yayımlar (ADR 0012): Cargo.toml'deki sürümle derler, .deb ve
# kullanıcı kurulumu için program dosyasını imzalar, v<sürüm> etiketini
# gönderir ve GitHub Release oluşturur. Uygulamalar bu sürümü bildirir.
#
# İmza anahtarı: $SSHALPEREN_RELEASE_KEY (varsayılan
# ~/.config/sshalperen-release/release_ed25519). Genel kısmı
# data/release-signing.pub ile aynı olmalı; uygulama yalnızca ona güvenir.
# Notlar: $RELEASE_NOTES dosyası verilirse o, yoksa GitHub'ın ürettiği notlar.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
KEY="${SSHALPEREN_RELEASE_KEY:-$HOME/.config/sshalperen-release/release_ed25519}"
NS="sshalperen-release"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
TAG="v$VERSION"
ARCH="$(dpkg --print-architecture)"
DIST="target/dist/$VERSION"

fail() { echo "✗ $*" >&2; exit 1; }
[[ -f "$KEY" ]] || fail "imza anahtarı yok: $KEY"
[[ "$(ssh-keygen -y -f "$KEY" | cut -d' ' -f1-2)" == "$(cut -d' ' -f1-2 data/release-signing.pub)" ]] \
  || fail "anahtar data/release-signing.pub ile eşleşmiyor"
git diff --quiet && git diff --cached --quiet || fail "commit edilmemiş değişiklik var"
git rev-parse -q --verify "refs/tags/$TAG" >/dev/null && fail "$TAG etiketi zaten var; Cargo.toml'de sürümü artır"
command -v gh >/dev/null || fail "gh (GitHub CLI) gerekli"

echo "→ $TAG derleniyor"
scripts/build-deb.sh
rm -rf "$DIST"; mkdir -p "$DIST"
cp "target/sshalperen_${VERSION}_${ARCH}.deb" "$DIST/"
install -m755 target/release/sshalperen "$DIST/sshalperen-$VERSION-$ARCH"

echo "→ imzalanıyor"
SIGNERS="$(mktemp)"; trap 'rm -f "$SIGNERS"' EXIT
echo "$NS namespaces=\"$NS\" $(cut -d' ' -f1-2 data/release-signing.pub)" > "$SIGNERS"
for f in "$DIST"/*; do
  [[ "$f" == *.sig ]] && continue
  ssh-keygen -Y sign -q -f "$KEY" -n "$NS" "$f"
  ssh-keygen -Y verify -q -f "$SIGNERS" -I "$NS" -n "$NS" -s "$f.sig" < "$f" >/dev/null \
    || fail "imza doğrulanamadı: $f"
done
ls -l "$DIST"

echo "→ etiket ve GitHub Release"
git tag -a "$TAG" -m "sshAlperen $VERSION"
git push origin "$TAG"
if [[ -n "${RELEASE_NOTES:-}" ]]; then
  gh release create "$TAG" "$DIST"/* --title "sshAlperen $VERSION" --notes-file "$RELEASE_NOTES"
else
  gh release create "$TAG" "$DIST"/* --title "sshAlperen $VERSION" --generate-notes
fi
echo "✓ $TAG yayımlandı"
