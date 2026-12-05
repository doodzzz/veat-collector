#!/usr/bin/env bash
# Removes VEAT Collector (program, web service, firewall rule).
# --purge also removes /etc/veat-collector (credentials, web settings), /var/lib/veat-collector
# (exports, uploaded lists, keys, run history) and the veat-collector service account.
#
#   sudo ./uninstall.sh [--purge] [--prefix /opt/veat-collector] [--bin-dir /usr/local/bin]
set -euo pipefail
PREFIX=/opt/veat-collector
BIN_DIR=/usr/local/bin
UNIT=veat-collector-web
PURGE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --purge) PURGE=1; shift ;;
    --prefix) PREFIX="${2:?}"; shift 2 ;;
    --bin-dir) BIN_DIR="${2:?}"; shift 2 ;;
    -h|--help) sed -n '2,6p' "$0"; exit 0 ;;
    *) echo "uninstall.sh: unknown option: $1" >&2; exit 1 ;;
  esac
done
[ "$(id -u)" -eq 0 ] || { echo "uninstall.sh: run as root" >&2; exit 1; }

PORT="$(sed -n 's/^listen *= *"[^"]*:\([0-9]*\)".*/\1/p' /etc/veat-collector/web.toml 2>/dev/null | head -1)"
if command -v systemctl >/dev/null 2>&1 && [ -f "/etc/systemd/system/$UNIT.service" ]; then
  systemctl disable --now "$UNIT" >/dev/null 2>&1 || true
  rm -f "/etc/systemd/system/$UNIT.service"
  systemctl daemon-reload || true
  echo "==> removed the web service"
fi
if [ -n "$PORT" ] && command -v iptables >/dev/null 2>&1; then
  while iptables -C INPUT -p tcp --dport "$PORT" -j ACCEPT 2>/dev/null; do iptables -D INPUT -p tcp --dport "$PORT" -j ACCEPT; done
  [ -f /etc/systemd/scripts/ip4save ] && sed -i "/^-A INPUT -p tcp -m tcp --dport $PORT -j ACCEPT$/d" /etc/systemd/scripts/ip4save
  echo "==> closed tcp/$PORT"
fi
if [ -L "$BIN_DIR/veat-collector" ]; then rm -f "$BIN_DIR/veat-collector"; fi
rm -rf "$PREFIX"
echo "==> removed $PREFIX and $BIN_DIR/veat-collector"
if [ "$PURGE" -eq 1 ]; then
  rm -rf /etc/veat-collector /var/lib/veat-collector
  if id veat-collector >/dev/null 2>&1; then userdel veat-collector 2>/dev/null || true; fi
  if getent group veat-collector >/dev/null 2>&1; then groupdel veat-collector 2>/dev/null || true; fi
  echo "==> purged /etc/veat-collector, /var/lib/veat-collector and the veat-collector account"
else
  echo "    kept /etc/veat-collector and /var/lib/veat-collector (exports, lists, keys); use --purge to remove them"
fi
