#!/usr/bin/env bash
# The paths that differ between machines are remapped, in the Rust code
# and in the C code of native dependencies, so that two builds of one
# commit are identical, as scripts/reproducible.sh checks.
#
#   scripts/release-build.sh dist
set -euo pipefail

out="$(mkdir -p "${1:?usage: scripts/release-build.sh <directory>}" && cd "$1" && pwd)"
cd "$(dirname "$0")/.."
here="$(pwd)"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
binaries=(sungma-check sungma-read sungma-write sungma-author)
packages=()
features=()
for binary in "${binaries[@]}"; do
  packages+=(-p "$binary")
  features+=("$binary/server")
done
features="$(IFS=,; echo "${features[*]}")"
RUSTFLAGS="--remap-path-prefix=$here=/build --remap-path-prefix=$cargo_home=/cargo" \
  CFLAGS="-ffile-prefix-map=$here=/build -ffile-prefix-map=$cargo_home=/cargo" \
  cargo build --release --locked --features "$features" "${packages[@]}"
for binary in "${binaries[@]}"; do
  cp "target/release/$binary" "$out/$binary"
done
