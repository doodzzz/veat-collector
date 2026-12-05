#!/usr/bin/env bash
# VEAT Collector installer for Photon OS (3, 4, 5) and other x86_64 Linux with glibc >= 2.17.
# Works offline: nothing is downloaded.
#
#   sudo ./install.sh [--prefix /opt/veat-collector] [--bin-dir /usr/local/bin]
set -euo pipefail
umask 022

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
VERSION="$(cat "$HERE/VERSION")"
PREFIX=/opt/veat-collector
BIN_DIR=/usr/local/bin
ETC_DIR=/etc/veat-collector
DATA_DIR=/var/lib/veat-collector

die() { echo "install.sh: $*" >&2; exit 1; }
info() { echo "==> $*"; }

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="${2:?}"; shift 2 ;;
    --bin-dir) BIN_DIR="${2:?}"; shift 2 ;;
    -h|--help) sed -n '2,6p' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done

[ "$(id -u)" -eq 0 ] || die "run as root (sudo ./install.sh), or run bin/veat-collector directly from this folder"
[ "$(uname -m)" = "x86_64" ] || die "this build is for x86_64; found $(uname -m) (rebuild with scripts/build-from-source.sh)"

# glibc >= 2.17 (every Photon OS release qualifies)
glibc="$(ldd --version 2>/dev/null | head -1 | grep -oE '[0-9]+\.[0-9]+$' || true)"
if [ -n "$glibc" ]; then
  major="${glibc%%.*}"; minor="${glibc##*.}"
  if [ "$major" -lt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -lt 17 ]; }; then
    die "glibc $glibc is too old (need 2.17 or newer)"
  fi
  info "glibc $glibc"
fi

info "verifying checksums"
( cd "$HERE" && sha256sum -c --quiet SHA256SUMS ) || die "checksum mismatch: the bundle is incomplete or was modified"

DEST="$PREFIX/releases/$VERSION"
info "installing VEAT Collector $VERSION to $DEST"
mkdir -p "$DEST/bin" "$DEST/docs" "$DEST/examples"
install -m 0755 "$HERE/bin/veat-collector" "$DEST/bin/veat-collector"
install -m 0644 "$HERE/README.md" "$HERE/CHANGELOG.md" "$HERE/VERSION" "$DEST/"
install -m 0644 "$HERE"/docs/*.md "$DEST/docs/"
install -m 0644 "$HERE/examples/vcenters.csv" "$DEST/examples/"
ln -sfn "releases/$VERSION" "$PREFIX/current"
mkdir -p "$BIN_DIR"
ln -sfn "$PREFIX/current/bin/veat-collector" "$BIN_DIR/veat-collector"

# Credentials live here: readable by root only. An existing file is never overwritten.
mkdir -p "$ETC_DIR"; chmod 0700 "$ETC_DIR"
if [ ! -e "$ETC_DIR/vcenters.csv" ]; then
  install -m 0600 "$HERE/examples/vcenters.csv" "$ETC_DIR/vcenters.csv"
  info "created $ETC_DIR/vcenters.csv (mode 0600) - edit it with your vCenters"
else
  chmod 0600 "$ETC_DIR/vcenters.csv"
  info "kept existing $ETC_DIR/vcenters.csv"
fi
mkdir -p "$DATA_DIR/exports"; chmod 0750 "$DATA_DIR" "$DATA_DIR/exports"

"$BIN_DIR/veat-collector" --version >/dev/null || die "the installed binary does not run on this system"
info "installed: $("$BIN_DIR/veat-collector" --version)"
cat <<MSG

Next steps:
  1. Edit $ETC_DIR/vcenters.csv (fqdn,ip,username,password) - use a Read-only account.
  2. veat-collector check   -i $ETC_DIR/vcenters.csv --ca-bundle <vmca-root.pem>
  3. veat-collector collect -i $ETC_DIR/vcenters.csv -o $DATA_DIR/exports --ca-bundle <vmca-root.pem>
     (or --bypass-ssl-check instead of --ca-bundle)
MSG
