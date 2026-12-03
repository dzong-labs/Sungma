#!/usr/bin/env bash
# The two copies sit in different directories, so a path that reaches a
# binary shows as a difference.
#
#   scripts/reproducible.sh
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

for copy in a b; do
  mkdir -p "$work/$copy"
  git -C "$repo" archive HEAD | tar -x -C "$work/$copy"
  "$work/$copy/scripts/release-build.sh" "$work/$copy-out"
done

(cd "$work/a-out" && sha256sum *)
if diff -r "$work/a-out" "$work/b-out"; then
  echo "the two builds are identical"
else
  echo "the two builds differ" >&2
  exit 1
fi
