#!/usr/bin/env bash
# Verifies each release archive against the per-build SHA-256 file produced by
# its own build job before assembling the combined sha256.sum manifest.
#
# Usage: scripts/assemble-checksums.sh <dist dir> <archive1> [<archive2> ...]
set -euo pipefail
shopt -s nullglob

if [ "$#" -lt 2 ]; then
  echo "usage: assemble-checksums.sh <dist dir> <archive1> [<archive2> ...]" >&2
  exit 2
fi

dist=$1
shift
expected=("$@")

if [ ! -d "$dist" ] || [ -L "$dist" ]; then
  echo "dist directory missing or symlink: $dist" >&2
  exit 1
fi

export LC_ALL=C

check_sha256() {
  local sumfile=$1
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum --check --strict "$sumfile" >/dev/null
  else
    shasum -a 256 --check "$sumfile" >/dev/null
  fi
}

cd "$dist"

# Verify the directory holds exactly the expected archives and their per-build
# .sha256 files (no missing, empty, symlinked, or unexpected files).
expected_all=()
for file in "${expected[@]}"; do
  expected_all+=("$file" "${file}.sha256")
done

expected_sorted="$(printf '%s\n' "${expected_all[@]}" | LC_ALL=C sort)"
actual_arr=(*)
actual_sorted="$(printf '%s\n' "${actual_arr[@]}" | LC_ALL=C sort)"
if [ "$actual_sorted" != "$expected_sorted" ]; then
  echo "expected exact archive and checksum files, found: ${actual_arr[*]:-(empty)}" >&2
  exit 1
fi

for file in "${expected[@]}"; do
  sumfile="${file}.sha256"
  if [ ! -f "$file" ] || [ -L "$file" ] || [ ! -s "$file" ]; then
    echo "missing, symlinked, or empty archive: $file" >&2
    exit 1
  fi
  if [ ! -f "$sumfile" ] || [ -L "$sumfile" ] || [ ! -s "$sumfile" ]; then
    echo "missing, symlinked, or empty per-build checksum: $sumfile" >&2
    exit 1
  fi
  line_count="$(wc -l < "$sumfile" | tr -d '[:space:]')"
  if [ "$line_count" -ne 1 ]; then
    echo "per-build checksum must have exactly one line: $sumfile" >&2
    exit 1
  fi
  escaped_file="$(printf '%s' "$file" | sed 's/[.[\\*^$()+?{}|]/\\&/g')"
  if ! grep -Eq "^[0-9a-f]{64}  ${escaped_file}$" "$sumfile"; then
    echo "malformed per-build checksum line in $sumfile" >&2
    exit 1
  fi
  if ! check_sha256 "$sumfile"; then
    echo "archive checksum mismatch before assembly: $file" >&2
    exit 1
  fi
done

tmp="$(mktemp .sha256.sum-XXXXXX)"
trap 'rm -f "${tmp:-}"' EXIT

for file in "${expected[@]}"; do
  cat "${file}.sha256" >> "$tmp"
done

if ! check_sha256 "$tmp"; then
  echo "assembled sha256.sum failed verification" >&2
  exit 1
fi

mv "$tmp" sha256.sum
tmp=
for file in "${expected[@]}"; do
  rm -f "${file}.sha256"
done
