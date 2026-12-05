#!/usr/bin/env bash
# Builds the release bundle in the Holbrix layout:
#   <out>/veat-collector-<ver>/  <out>/veat-collector-<ver>.tar.gz  <out>/veat-collector-<ver>.SHA256SUMS
# Needs: Rust, cargo-zigbuild + zig (glibc 2.17 target), cargo-vendor-filterer.
#
#   scripts/build-release.sh <out-dir>
set -euo pipefail
umask 022
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$(mkdir -p "${1:?usage: build-release.sh <out-dir>}" && cd "$1" && pwd)"
VER="$(cat "$ROOT/VERSION")"
NAME="veat-collector-$VER"
STAGE="$OUT/$NAME"
cd "$ROOT"
grep -q "^version = \"$VER\"" Cargo.toml || { echo "VERSION ($VER) and Cargo.toml disagree" >&2; exit 1; }

echo "==> tests"
cargo test --quiet
echo "==> release binary (x86_64, glibc 2.17+)"
cargo zigbuild --release --locked --target x86_64-unknown-linux-gnu.2.17
BIN=target/x86_64-unknown-linux-gnu/release/veat-collector

rm -rf "$STAGE" "$OUT/$NAME.tar.gz" "$OUT/$NAME.SHA256SUMS"
mkdir -p "$STAGE"/{bin,docs,examples,scripts,source/.cargo}
install -m 0755 "$BIN" "$STAGE/bin/veat-collector"
install -m 0755 packaging/install.sh packaging/uninstall.sh "$STAGE/"
install -m 0755 scripts/build-from-source.sh "$STAGE/scripts/"
install -m 0644 README.md CHANGELOG.md VERSION "$STAGE/"
install -m 0644 docs/*.md "$STAGE/docs/"
install -m 0644 examples/vcenters.csv "$STAGE/examples/"

echo "==> source with vendored crates"
cp -r Cargo.toml Cargo.lock src README.md VERSION CHANGELOG.md scripts packaging docs examples "$STAGE/source/"
( cd "$STAGE/source" && cargo vendor-filterer --platform=x86_64-unknown-linux-gnu vendor >/dev/null )
cat > "$STAGE/source/.cargo/config.toml" <<'CFG'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"

[net]
offline = true
CFG

echo "==> checksums"
( cd "$STAGE" && find bin docs examples scripts install.sh uninstall.sh README.md CHANGELOG.md VERSION -type f -print0 \
    | sort -z | xargs -0 sha256sum > SHA256SUMS )
( cd "$OUT" && tar --owner=0 --group=0 --numeric-owner -czf "$NAME.tar.gz" "$NAME" && sha256sum "$NAME.tar.gz" > "$NAME.SHA256SUMS" )
echo "==> $OUT/$NAME.tar.gz"
cat "$OUT/$NAME.SHA256SUMS"
