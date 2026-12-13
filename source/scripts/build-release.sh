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
mkdir -p "$STAGE"/{bin,docs,examples,packaging,scripts,source/.cargo}
install -m 0755 "$BIN" "$STAGE/bin/veat-collector"
install -m 0755 packaging/install.sh packaging/uninstall.sh "$STAGE/"
install -m 0755 scripts/build-from-source.sh "$STAGE/scripts/"
install -m 0644 README.md CHANGELOG.md VERSION "$STAGE/"
install -m 0644 docs/*.md "$STAGE/docs/"
install -m 0644 examples/vcenters.csv examples/vcd.csv examples/vcfops.csv "$STAGE/examples/"
install -m 0644 packaging/veat-collector-web.service packaging/web.toml.template "$STAGE/packaging/"

echo "==> source with vendored crates"
cp -r Cargo.toml Cargo.lock src web README.md VERSION CHANGELOG.md scripts packaging docs examples "$STAGE/source/"
# Linux x86_64 only, without the crates' own test suites and benchmarks (not needed to build);
# linux-raw-sys keeps only its x86_64 kernel bindings.
EXCL=(--exclude-crate-path='*#tests' --exclude-crate-path='*#benches' --exclude-crate-path='tracing#test-macros')
for a in aarch64 arm csky hexagon loongarch64 m68k mips mips32r6 mips64 mips64r6 powerpc powerpc64 riscv32 riscv64 s390x sparc sparc64 x32 x86; do
  EXCL+=(--exclude-crate-path="linux-raw-sys#src/$a")
done
( cd "$STAGE/source" && cargo vendor-filterer --platform=x86_64-unknown-linux-gnu "${EXCL[@]}" vendor >/dev/null )
cat > "$STAGE/source/.cargo/config.toml" <<'CFG'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"

[net]
offline = true
CFG

echo "==> checksums"
( cd "$STAGE" && find bin docs examples packaging scripts install.sh uninstall.sh README.md CHANGELOG.md VERSION -type f -print0 \
    | sort -z | xargs -0 sha256sum > SHA256SUMS )
( cd "$OUT" && tar --sort=name --owner=0 --group=0 --numeric-owner -cf - "$NAME" | gzip -9 -n > "$NAME.tar.gz" && sha256sum "$NAME.tar.gz" > "$NAME.SHA256SUMS" )
echo "==> $OUT/$NAME.tar.gz"
cat "$OUT/$NAME.SHA256SUMS"
