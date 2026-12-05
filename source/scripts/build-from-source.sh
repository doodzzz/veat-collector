#!/usr/bin/env bash
# Rebuilds bin/veat-collector from source/ with the vendored crates (no internet access needed).
# Needs a Rust toolchain >= 1.88 (cargo, rustc) and a C compiler on the build machine.
# With cargo-zigbuild and zig installed, --glibc217 builds a binary for glibc 2.17+ (the release build).
#
#   ./scripts/build-from-source.sh [--glibc217]
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$HERE/source"
command -v cargo >/dev/null || { echo "build: cargo not found - install Rust >= 1.88 (https://rustup.rs) on the build machine" >&2; exit 1; }
ver="$(rustc --version | awk '{print $2}')"
major="${ver%%.*}"; rest="${ver#*.}"; minor="${rest%%.*}"
if [ "$major" -lt 1 ] || { [ "$major" -eq 1 ] && [ "$minor" -lt 88 ]; }; then
  echo "build: rustc $ver is too old; need 1.88 or newer" >&2; exit 1
fi
if [ "${1:-}" = "--glibc217" ]; then
  cargo zigbuild --release --frozen --offline --target x86_64-unknown-linux-gnu.2.17
  out=target/x86_64-unknown-linux-gnu/release/veat-collector
else
  cargo build --release --frozen --offline
  out=target/release/veat-collector
fi
install -m 0755 "$out" "$HERE/bin/veat-collector"
( cd "$HERE" && sha256sum bin/veat-collector )
echo "built $HERE/bin/veat-collector ($("$HERE/bin/veat-collector" --version)); update SHA256SUMS if you ship it"
