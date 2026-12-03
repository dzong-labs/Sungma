#!/usr/bin/env bash
#   NIGHTLY=nightly-2026-10-01 scripts/fuzz.sh 30
#
# The target is named because a prebuilt cargo-fuzz defaults to musl,
# which the address sanitizer can't build for.
set -euo pipefail

seconds="${1:?usage: scripts/fuzz.sh <seconds per target>}"
cd "$(dirname "$0")/.."
for target in document fact schema ntp nts_ke nts_fields nts_verify; do
  # Inputs up to 64 KiB reach the documents' larger shapes and the NTS
  # size caps. An NTP reply is 48 bytes, after the 16 of send and receive
  # times.
  max_len=65536
  if [ "$target" = ntp ]; then
    max_len=64
  fi
  options=(-max_len="$max_len" -max_total_time="$seconds")
  if [ -f "fuzz/$target.dict" ]; then
    options+=(-dict="fuzz/$target.dict")
  fi
  mkdir -p "fuzz/corpus/$target" "fuzz/seeds/$target"
  echo "fuzzing $target for ${seconds}s"
  cargo "+${NIGHTLY:?set NIGHTLY to the pinned nightly}" fuzz run \
    --debug-assertions --target x86_64-unknown-linux-gnu "$target" \
    "fuzz/corpus/$target" "fuzz/seeds/$target" -- "${options[@]}"
done
