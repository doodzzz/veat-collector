#!/usr/bin/env bash
# VEAT Collector installer for Photon OS (3, 4, 5) and other x86_64 Linux with glibc >= 2.17.
# Works offline: nothing is downloaded.
#
#   sudo ./install.sh [options]
#     --port N            HTTPS port of the web service (default 8443; kept on upgrades)
#     --cert-name NAME    extra DNS name or IP for the self-signed web certificate (repeatable)
#     --no-web            command line only: do not install or start the web service
#     --no-firewall       do not open the web port in iptables
#     -y, --yes           no questions (a random web password is generated and printed)
#     --prefix DIR        default /opt/veat-collector
#     --bin-dir DIR       default /usr/local/bin
set -euo pipefail
umask 022

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
VERSION="$(cat "$HERE/VERSION")"
PREFIX=/opt/veat-collector
BIN_DIR=/usr/local/bin
ETC_DIR=/etc/veat-collector
DATA_DIR=/var/lib/veat-collector
SVC_USER=veat-collector
UNIT=veat-collector-web
PORT=""
WEB=1
FIREWALL=1
ASSUME_YES=0
CERT_NAMES=()

die() { echo "install.sh: $*" >&2; exit 1; }
info() { echo "==> $*"; }
warn() { echo "    warning: $*" >&2; }

while [ $# -gt 0 ]; do
  case "$1" in
    --port) PORT="${2:?}"; shift 2 ;;
    --cert-name) CERT_NAMES+=("${2:?}"); shift 2 ;;
    --no-web) WEB=0; shift ;;
    --no-firewall) FIREWALL=0; shift ;;
    -y|--yes) ASSUME_YES=1; shift ;;
    --prefix) PREFIX="${2:?}"; shift 2 ;;
    --bin-dir) BIN_DIR="${2:?}"; shift 2 ;;
    -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done
if [ -n "$PORT" ]; then
  [[ "$PORT" =~ ^[0-9]+$ ]] && [ "$PORT" -ge 1 ] && [ "$PORT" -le 65535 ] || die "--port must be a number from 1 to 65535"
fi

[ "$(id -u)" -eq 0 ] || die "run as root (sudo ./install.sh), or run bin/veat-collector directly from this folder"
[ "$(uname -m)" = "x86_64" ] || die "this build is for x86_64; found $(uname -m) (rebuild with scripts/build-from-source.sh)"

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

# ------------------------------------------------------------------ program
DEST="$PREFIX/releases/$VERSION"
info "installing VEAT Collector $VERSION to $DEST"
rm -rf "$DEST.new"
mkdir -p "$DEST.new/bin" "$DEST.new/docs" "$DEST.new/examples" "$DEST.new/packaging"
install -m 0755 "$HERE/bin/veat-collector" "$DEST.new/bin/veat-collector"
install -m 0644 "$HERE/README.md" "$HERE/CHANGELOG.md" "$HERE/VERSION" "$DEST.new/"
install -m 0644 "$HERE"/docs/*.md "$DEST.new/docs/"
install -m 0644 "$HERE/examples/vcenters.csv" "$HERE/examples/vcd.csv" "$HERE/examples/vcfops.csv" "$DEST.new/examples/"
install -m 0644 "$HERE"/packaging/* "$DEST.new/packaging/"
rm -rf "$DEST"; mv "$DEST.new" "$DEST"
chmod 0755 "$PREFIX" "$PREFIX/releases"
ln -sfn "releases/$VERSION" "$PREFIX/current"
mkdir -p "$BIN_DIR"
ln -sfn "$PREFIX/current/bin/veat-collector" "$BIN_DIR/veat-collector"
"$BIN_DIR/veat-collector" --version >/dev/null || die "the installed binary does not run on this system"

# ------------------------------------------------------------------ service account and folders
HAVE_USER=0
if [ "$WEB" -eq 1 ]; then
  for t in groupadd useradd getent; do
    command -v "$t" >/dev/null 2>&1 || die "'$t' is needed for the web service account (tdnf install -y shadow), or install with --no-web"
  done
  # Photon OS does not create a user-private group with useradd: create the group first.
  getent group "$SVC_USER" >/dev/null 2>&1 || groupadd --system "$SVC_USER"
  if ! id "$SVC_USER" >/dev/null 2>&1; then
    useradd --system --gid "$SVC_USER" --home-dir "$DATA_DIR" --no-create-home --shell /sbin/nologin --comment "VEAT Collector web service" "$SVC_USER"
    info "created service account '$SVC_USER'"
  fi
  HAVE_USER=1
fi

mkdir -p "$ETC_DIR" "$DATA_DIR/exports"
if [ "$HAVE_USER" -eq 1 ]; then
  chown root:"$SVC_USER" "$ETC_DIR"; chmod 0750 "$ETC_DIR"
  chown "$SVC_USER:$SVC_USER" "$DATA_DIR"; chmod 0750 "$DATA_DIR"
  # exports: shared by the web service and root's command-line runs (setgid keeps the group)
  chown "$SVC_USER:$SVC_USER" "$DATA_DIR/exports"; chmod 2770 "$DATA_DIR/exports"
  chgrp -R "$SVC_USER" "$DATA_DIR/exports"
  chmod -R g+rwX "$DATA_DIR/exports"
  find "$DATA_DIR/exports" -type d -exec chmod g+s {} +
else
  chmod 0700 "$ETC_DIR"; chmod 0750 "$DATA_DIR" "$DATA_DIR/exports"
fi

# Credentials for command-line runs: readable by root only. An existing file is never overwritten.
if [ ! -e "$ETC_DIR/vcenters.csv" ]; then
  install -m 0600 -o root -g root "$HERE/examples/vcenters.csv" "$ETC_DIR/vcenters.csv"
  info "created $ETC_DIR/vcenters.csv (mode 0600) for command-line runs"
else
  chown root:root "$ETC_DIR/vcenters.csv"; chmod 0600 "$ETC_DIR/vcenters.csv"
fi

# ------------------------------------------------------------------ web service
WEB_PW=""; WEB_PW_GENERATED=0; SERVICE_UP=0; FW_HINT=""; OLD_PORT=""
if [ "$WEB" -eq 1 ]; then
  CONF="$ETC_DIR/web.toml"
  if [ ! -e "$CONF" ]; then
    PORT="${PORT:-8443}"
    sed "s/@PORT@/$PORT/" "$HERE/packaging/web.toml.template" > "$CONF"
    info "created $CONF (port $PORT)"
  else
    old="$(sed -n 's/^listen *= *"[^"]*:\([0-9]*\)".*/\1/p' "$CONF" | head -1)"
    if [ -n "$PORT" ] && [ "$PORT" != "$old" ]; then
      sed -i "s/^listen *= *\"\(.*\):[0-9]*\"/listen = \"\1:$PORT\"/" "$CONF"
      info "web port changed to $PORT in $CONF"
      OLD_PORT="$old"
    fi
    PORT="${PORT:-${old:-8443}}"
    info "kept $CONF (port $PORT)"
  fi
  chown root:"$SVC_USER" "$CONF"; chmod 0640 "$CONF"

  # folders, certificate and administrator password (the binary hands its files to the service account)
  CN_ARGS=(); for n in "${CERT_NAMES[@]}"; do CN_ARGS+=(--name "$n"); done
  "$BIN_DIR/veat-collector" web-cert --config "$CONF" "${CN_ARGS[@]}" | sed 's/^/    /'
  if "$BIN_DIR/veat-collector" web-password --config "$CONF" --if-missing --generate >/dev/null 2>&1 </dev/null; then :; fi
  if [ -f "$DATA_DIR/web/initial-admin-password" ]; then
    if [ "$ASSUME_YES" -eq 0 ] && [ -t 0 ]; then
      echo "    Choose the password of the web administrator 'admin' (12+ characters),"
      echo "    or press Enter to keep a generated one (it must be changed at the first sign-in)."
      while true; do
        read -r -s -p "    Password: " P1; echo
        [ -z "$P1" ] && break
        read -r -s -p "    Repeat:   " P2; echo
        if [ "$P1" = "$P2" ] && [ "${#P1}" -ge 12 ]; then
          printf '%s\n' "$P1" | "$BIN_DIR/veat-collector" web-password --config "$CONF" --password-stdin 2>/dev/null && break
        fi
        warn "the passwords differ or are shorter than 12 characters"
      done
    fi
    if [ -f "$DATA_DIR/web/initial-admin-password" ]; then
      WEB_PW="$(cat "$DATA_DIR/web/initial-admin-password")"; WEB_PW_GENERATED=1
    fi
  fi
  chown -R "$SVC_USER:$SVC_USER" "$DATA_DIR/web" 2>/dev/null || true
  for d in inputs ca keys maps runs tmp; do
    [ -d "$DATA_DIR/$d" ] && chown -R "$SVC_USER:$SVC_USER" "$DATA_DIR/$d"
  done

  CAPS=""
  if [ "$PORT" -lt 1024 ]; then CAPS=$'AmbientCapabilities=CAP_NET_BIND_SERVICE\nCapabilityBoundingSet=CAP_NET_BIND_SERVICE'; else CAPS="CapabilityBoundingSet="; fi
  if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    awk -v caps="$CAPS" '{ if ($0 == "@CAPS@") print caps; else print }' "$HERE/packaging/$UNIT.service" > "/etc/systemd/system/$UNIT.service"
    chmod 0644 "/etc/systemd/system/$UNIT.service"
    systemctl daemon-reload
    systemctl enable "$UNIT" >/dev/null 2>&1
    systemctl restart "$UNIT"
    for _ in $(seq 1 40); do
      if (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null; then SERVICE_UP=1; break; fi
      sleep 0.5
    done
    if [ "$SERVICE_UP" -eq 1 ]; then
      info "web service $UNIT is running"
    else
      journalctl -u "$UNIT" -n 20 --no-pager 2>/dev/null || true
      warn "the web service did not start (see above: journalctl -u $UNIT)"
    fi
  else
    warn "systemd not found: start the web service yourself: sudo -u $SVC_USER $BIN_DIR/veat-collector serve --config $CONF"
  fi

  if command -v iptables >/dev/null 2>&1; then
    if [ "$FIREWALL" -eq 1 ] && [ -n "$OLD_PORT" ]; then
      while iptables -C INPUT -p tcp --dport "$OLD_PORT" -j ACCEPT 2>/dev/null; do iptables -D INPUT -p tcp --dport "$OLD_PORT" -j ACCEPT || break; done
      [ -f /etc/systemd/scripts/ip4save ] && sed -i "/^-A INPUT -p tcp -m tcp --dport $OLD_PORT -j ACCEPT$/d" /etc/systemd/scripts/ip4save
      info "firewall: tcp/$OLD_PORT closed (old web port)"
    fi
    if [ "$FIREWALL" -eq 1 ]; then
      if iptables -C INPUT -p tcp --dport "$PORT" -j ACCEPT 2>/dev/null || iptables -I INPUT -p tcp --dport "$PORT" -j ACCEPT 2>/dev/null; then
        SAVE=/etc/systemd/scripts/ip4save   # Photon OS keeps its iptables rules here
        if [ -f "$SAVE" ] && ! grep -q -- "--dport $PORT -j ACCEPT" "$SAVE"; then
          sed -i "/^COMMIT/i -A INPUT -p tcp -m tcp --dport $PORT -j ACCEPT" "$SAVE"
        fi
        info "firewall: tcp/$PORT allowed"
      else
        warn "could not add the iptables rule; open tcp/$PORT yourself"
      fi
    elif ! iptables -C INPUT -p tcp --dport "$PORT" -j ACCEPT 2>/dev/null && iptables -S INPUT 2>/dev/null | grep -q -- '-P INPUT DROP'; then
      FW_HINT="iptables -I INPUT -p tcp --dport $PORT -j ACCEPT"
    fi
  fi
fi

info "installed: $("$BIN_DIR/veat-collector" --version)"
echo
if [ "$WEB" -eq 1 ]; then
  IP="$(ip -4 -o addr show scope global 2>/dev/null | awk '{print $4}' | cut -d/ -f1 | head -1 || true)"
  [ -n "$IP" ] || IP="$(hostname -I 2>/dev/null | awk '{print $1}' || true)"
  echo "Web page : https://${IP:-$(hostname -f 2>/dev/null || hostname)}:$PORT   (user: admin)"
  if [ "$WEB_PW_GENERATED" -eq 1 ]; then
    echo "Password : $WEB_PW   (generated; you will be asked to change it at the first sign-in;"
    echo "           also stored in $DATA_DIR/web/initial-admin-password until then)"
  fi
  [ -n "$FW_HINT" ] && echo "Firewall : tcp/$PORT is closed - run: $FW_HINT"
  echo "Service  : systemctl status $UNIT   |   journalctl -u $UNIT -f"
  echo "Exports  : $DATA_DIR/exports (web and command-line runs)"
fi
cat <<MSG
Command line:
  veat-collector check   -i $ETC_DIR/vcenters.csv --ca-bundle <vmca-root.pem>
  veat-collector collect -i $ETC_DIR/vcenters.csv -o $DATA_DIR/exports --ca-bundle <vmca-root.pem>
  VMware Cloud Director: the same commands with --source vcd (template: $PREFIX/current/examples/vcd.csv)
  VCF Operations 9.1+:   the same commands with --source vcfops (template: $PREFIX/current/examples/vcfops.csv)
MSG
