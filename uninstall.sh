#!/usr/bin/env bash
# Removes VEAT Collector. --purge also removes /etc/veat-collector (credentials) and /var/lib/veat-collector (exports).
#
#   sudo ./uninstall.sh [--purge] [--prefix /opt/veat-collector] [--bin-dir /usr/local/bin]
set -euo pipefail
PREFIX=/opt/veat-collector
BIN_DIR=/usr/local/bin
PURGE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --purge) PURGE=1; shift ;;
    --prefix) PREFIX="${2:?}"; shift 2 ;;
    --bin-dir) BIN_DIR="${2:?}"; shift 2 ;;
    -h|--help) sed -n '2,4p' "$0"; exit 0 ;;
    *) echo "uninstall.sh: unknown option: $1" >&2; exit 1 ;;
  esac
done
[ "$(id -u)" -eq 0 ] || { echo "uninstall.sh: run as root" >&2; exit 1; }
if [ -L "$BIN_DIR/veat-collector" ]; then rm -f "$BIN_DIR/veat-collector"; fi
rm -rf "$PREFIX"
echo "==> removed $PREFIX and $BIN_DIR/veat-collector"
if [ "$PURGE" -eq 1 ]; then
  rm -rf /etc/veat-collector /var/lib/veat-collector
  echo "==> purged /etc/veat-collector and /var/lib/veat-collector"
else
  echo "    kept /etc/veat-collector (credentials) and /var/lib/veat-collector (exports); use --purge to remove them"
fi
