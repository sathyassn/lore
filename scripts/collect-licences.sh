#!/usr/bin/env bash
# Collects the licence texts and notices of vendored crates into one file for
# inclusion in release archives.
#
# Usage: scripts/collect-licences.sh <packages folder> <result file>
#
# The packages folder comes from `cargo vendor --locked --versioned-dirs`.
# Manifests are parsed with Python's tomllib (or tomli); only licence and
# notice files belonging to each package itself (never nested foreign folders)
# are collected. Any crate with a missing or broken Cargo.toml, or without a
# licence text, stops the script and is listed on stderr.
# Writes to a temporary file and moves it into place only when all checks pass.
set -euo pipefail
shopt -s nullglob

if [ "$#" -ne 2 ]; then
  echo "usage: collect-licences.sh <packages folder> <result file>" >&2
  exit 2
fi
packages=$1
result=$2

if [ ! -d "$packages" ]; then
  echo "$packages is not a folder" >&2
  exit 1
fi

export LC_ALL=C
dirs=("$packages"/*/)
if [ "${#dirs[@]}" -eq 0 ]; then
  echo "$packages is empty: no packages found" >&2
  exit 1
fi

# Packages allowed without a licence text file, with version and reason.
# Review every new version before adding an entry.
reason_without_text() {
  case "$1" in
    *) return 1 ;;
  esac
}

# Reads Cargo.toml with Python's real TOML parser (tomllib or tomli) and prints
# two lines:
#   license=<value of [package].license or empty>
#   license_file=<validated relative path of [package].license-file or empty>
read_manifest() {
  local manifest=$1
  if [ ! -f "$manifest" ] || [ ! -r "$manifest" ] || [ ! -s "$manifest" ]; then
    echo "$manifest is missing, empty, or unreadable" >&2
    return 1
  fi
  python3 - "$manifest" <<'PY'
import os, sys

path = sys.argv[1]
toml_mod = None
for mod_name in ("tomllib", "tomli"):
    try:
        toml_mod = __import__(mod_name)
        break
    except ImportError:
        pass

if toml_mod is None:
    sys.stderr.write(
        "Python tomllib (Python 3.11+) or tomli is required to read Cargo.toml\n"
    )
    sys.exit(1)

try:
    with open(path, "rb") as fh:
        raw = fh.read()
except OSError as exc:
    sys.stderr.write(f"{path} cannot be read: {exc}\n")
    sys.exit(1)

try:
    doc = toml_mod.loads(raw.decode("utf-8"))
except Exception as exc:
    sys.stderr.write(f"{path} is broken TOML: {exc}\n")
    sys.exit(1)

pkg = doc.get("package")
if not isinstance(pkg, dict) or not isinstance(pkg.get("name"), str) or not pkg["name"].strip():
    sys.stderr.write(f"{path} is missing [package] name\n")
    sys.exit(1)

lic = pkg.get("license")
if lic is not None:
    if not isinstance(lic, str) or "\n" in lic or "\r" in lic or "\0" in lic:
        sys.stderr.write(f"{path} has invalid [package] license\n")
        sys.exit(1)
else:
    lic = ""

lf = pkg.get("license-file")
norm_lf = ""
if lf is not None:
    if not isinstance(lf, str) or not lf.strip() or "\n" in lf or "\r" in lf or "\0" in lf:
        sys.stderr.write(f"{path} has invalid license-file\n")
        sys.exit(1)
    pkg_dir = os.path.realpath(os.path.dirname(path))
    if os.path.isabs(lf):
        sys.stderr.write(f"{path} has absolute license-file: {lf}\n")
        sys.exit(1)
    norm = os.path.normpath(lf)
    if norm in (".", "..") or norm.startswith(".." + os.sep):
        sys.stderr.write(f"{path} has escaping license-file: {lf}\n")
        sys.exit(1)
    resolved = os.path.realpath(os.path.join(pkg_dir, norm))
    if resolved != pkg_dir and not resolved.startswith(pkg_dir + os.sep):
        sys.stderr.write(f"{path} has escaping license-file: {lf}\n")
        sys.exit(1)
    norm_lf = norm

sys.stdout.write(f"license={lic}\n")
sys.stdout.write(f"license_file={norm_lf}\n")
PY
}

# Returns 0 if a lowercase filename has a plain licence/notice ending:
# no extension (including version dots like `license-apache-2.0`), `.txt`, or
# (when $2 = 1) `.md`. Rejects `.json`, `.rs`, `.toml`, etc.
has_text_ending() {
  local low=$1 allow_md=$2
  case "$low" in
    *.txt) return 0 ;;
    *.md)
      if [ "$allow_md" -eq 1 ]; then
        return 0
      else
        return 1
      fi
      ;;
    *.*)
      local tail=${low##*.}
      case "$tail" in
        [0-9]*) return 0 ;;
        *) return 1 ;;
      esac
      ;;
    *) return 0 ;;
  esac
}

# Lists only licence files belonging to the package itself:
# top-level LICENSE*, LICENCE*, COPYING*, UNLICENSE* files (no ending, .txt, or
# .md) plus plain regular files inside a top-level LICENSES/ or licenses/ folder
# (no Cargo.toml inside, no README, and .txt or no ending only).
texts_in() {
  local pkg=$1 entry base low subdir
  {
    for entry in "$pkg"/*; do
      [ -f "$entry" ] && [ ! -L "$entry" ] || continue
      base=$(basename "$entry")
      low=$(printf '%s' "$base" | tr '[:upper:]' '[:lower:]')
      case "$low" in
        license*|licence*|copying*|unlicense*)
          if has_text_ending "$low" 1; then
            printf '%s\n' "$entry"
          fi
          ;;
      esac
    done
    for subdir in "$pkg"/*; do
      [ -d "$subdir" ] && [ ! -L "$subdir" ] || continue
      [ ! -e "$subdir/Cargo.toml" ] || continue
      base=$(basename "$subdir" | tr '[:upper:]' '[:lower:]')
      case "$base" in
        licenses|licences)
          for entry in "$subdir"/*; do
            [ -f "$entry" ] && [ ! -L "$entry" ] || continue
            low=$(basename "$entry" | tr '[:upper:]' '[:lower:]')
            case "$low" in
              readme|readme.*) continue ;;
            esac
            if has_text_ending "$low" 0; then
              printf '%s\n' "$entry"
            fi
          done
          ;;
      esac
    done
  } | LC_ALL=C sort -u
}

# Lists only top-level NOTICE* and COPYRIGHT* files of the package itself
# (no ending, .txt, or .md).
notices_in() {
  local pkg=$1 entry low
  {
    for entry in "$pkg"/*; do
      [ -f "$entry" ] && [ ! -L "$entry" ] || continue
      low=$(basename "$entry" | tr '[:upper:]' '[:lower:]')
      case "$low" in
        notice*|copyright*)
          if has_text_ending "$low" 1; then
            printf '%s\n' "$entry"
          fi
          ;;
      esac
    done
  } | LC_ALL=C sort -u
}

mkdir -p "$(dirname "$result")"
tmp=$(mktemp "$(dirname "$result")/.collect-licences-XXXXXX")
trap 'rm -f "${tmp:-}"' EXIT

count=0
missing=
echo "Lore is built with the packages below. Their licences follow." > "$tmp"
for package in "${dirs[@]}"; do
  package=${package%/}
  name=$(basename "$package")
  if [ ! -f "$package/Cargo.toml" ]; then
    echo "$package holds no package" >&2
    exit 1
  fi
  manifest_info=$(read_manifest "$package/Cargo.toml")
  license_expr=$(printf '%s\n' "$manifest_info" | sed -n 's/^license=//p')
  named=$(printf '%s\n' "$manifest_info" | sed -n 's/^license_file=//p')
  count=$((count + 1))
  texts=$(texts_in "$package")
  if [ -n "$named" ]; then
    if [ ! -f "$package/$named" ] || [ ! -s "$package/$named" ]; then
      missing="$missing  $name: license-file names $named, which is not there"$'\n'
      continue
    fi
    if ! grep -Fxq -- "$package/$named" <<< "$texts"; then
      texts="$package/$named"$'\n'"$texts"
    fi
  fi
  {
    printf '\n==== %s\n' "$name"
    if [ -n "$license_expr" ]; then
      printf 'license = "%s"\n' "$license_expr"
    fi
  } >> "$tmp"
  found=
  while IFS= read -r text; do
    [ -s "$text" ] || continue
    found=yes
    printf '\n-- %s\n\n' "${text#"$package"/}" >> "$tmp"
    cat "$text" >> "$tmp"
  done <<< "$texts"
  notices=$(notices_in "$package")
  while IFS= read -r text; do
    [ -s "$text" ] || continue
    if grep -Fxq -- "$text" <<< "$texts"; then
      continue
    fi
    printf '\n-- %s\n\n' "${text#"$package"/}" >> "$tmp"
    cat "$text" >> "$tmp"
  done <<< "$notices"
  if [ -z "$found" ]; then
    if reason=$(reason_without_text "$name"); then
      printf '\nThis package brings no licence text: %s.\n' "$reason" >> "$tmp"
    else
      missing="$missing  $name: no licence text found"$'\n'
    fi
  fi
done

if [ -n "$missing" ]; then
  printf 'These packages stop the release:\n%s' "$missing" >&2
  echo "Find the text at the package source, or add the package and reason to reason_without_text in scripts/collect-licences.sh." >&2
  exit 1
fi
mv "$tmp" "$result"
tmp=
echo "licence texts of $count packages collected"
