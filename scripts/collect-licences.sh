#!/usr/bin/env bash
# Collects the licence texts and notices of vendored crates into one file for
# inclusion in release archives.
#
# Usage: scripts/collect-licences.sh <packages folder> <result file>
#
# The packages folder comes from `cargo vendor --locked --versioned-dirs`.
# Any crate with a missing or broken Cargo.toml, or without a licence text,
# stops the script and is listed on stderr.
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

# Validates that Cargo.toml is readable, valid TOML, and declares [package]
# with a non-empty name (and a valid relative string license-file if present).
# Prints the validated [package] license-file value on stdout (empty if absent).
check_manifest() {
  local manifest=$1
  if [ ! -f "$manifest" ] || [ ! -r "$manifest" ] || [ ! -s "$manifest" ]; then
    echo "$manifest is missing, empty, or unreadable" >&2
    return 1
  fi
  python3 - "$manifest" <<'PY'
import os, re, sys

path = sys.argv[1]
try:
    with open(path, "rb") as fh:
        raw = fh.read()
except OSError as exc:
    sys.stderr.write(f"{path} cannot be read: {exc}\n")
    sys.exit(1)

def validate_license_file(lf):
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
    return norm

toml_mod = None
for mod_name in ("tomllib", "tomli"):
    try:
        toml_mod = __import__(mod_name)
        break
    except ImportError:
        pass

if toml_mod is not None:
    try:
        doc = toml_mod.loads(raw.decode("utf-8"))
    except Exception as exc:
        sys.stderr.write(f"{path} is broken TOML: {exc}\n")
        sys.exit(1)
    pkg = doc.get("package")
    if not isinstance(pkg, dict) or not isinstance(pkg.get("name"), str) or not pkg["name"].strip():
        sys.stderr.write(f"{path} is missing [package] name\n")
        sys.exit(1)
    lf = pkg.get("license-file")
    if lf is not None:
        sys.stdout.write(validate_license_file(lf) + "\n")
    sys.exit(0)

# Fallback structural validator for Python < 3.11 without tomllib/tomli.
try:
    text = raw.decode("utf-8")
except UnicodeDecodeError as exc:
    sys.stderr.write(f"{path} is not valid UTF-8: {exc}\n")
    sys.exit(1)

section = None
has_package = False
has_name = False
license_file = None
in_triple = None
depth = 0
table_re = re.compile(r"^\[(\[)?\s*[^\[\]#]+?\s*(\])?\]\s*(#.*)?$")
key_re = re.compile(r"^[A-Za-z0-9_.\-\"']+\s*=\s*.+$")

for lineno, line in enumerate(text.splitlines(), 1):
    s = line.strip()
    if in_triple is not None:
        if in_triple in line:
            in_triple = None
        continue
    if not s or s.startswith("#"):
        continue
    if depth == 0:
        if s.startswith("["):
            if not table_re.match(s) or (s.startswith("[[") != s.endswith("]]")):
                sys.stderr.write(f"{path}:{lineno}: broken table header\n")
                sys.exit(1)
            header = s.split("#", 1)[0].strip()
            if '"' in header or "'" in header:
                sys.stderr.write(
                    f"{path}:{lineno}: unsupported quoted table header without tomllib/tomli\n"
                )
                sys.exit(1)
            section = header.strip("[]").strip()
            if section == "package":
                has_package = True
            continue
        if not key_re.match(s):
            sys.stderr.write(f"{path}:{lineno}: broken TOML line\n")
            sys.exit(1)
        key, val = [p.strip() for p in s.split("=", 1)]
        if section in (None, "package") and ("." in key or '"' in key or "'" in key):
            if re.fullmatch(r'"[A-Za-z0-9_-]+"', key) or re.fullmatch(r"'[A-Za-z0-9_-]+'", key):
                key = key[1:-1]
            else:
                sys.stderr.write(
                    f"{path}:{lineno}: unsupported TOML key without tomllib/tomli: {key}\n"
                )
                sys.exit(1)
        if section == "package" and key == "name":
            if re.match(r'^"[^"]+"(\s*#.*)?$', val) or re.match(r"^'[^']+'(\s*#.*)?$", val):
                has_name = True
            else:
                sys.stderr.write(f"{path}:{lineno}: invalid package name\n")
                sys.exit(1)
        if section == "package" and key == "license-file":
            m_dq = re.match(r'^"([^"\\]+)"(\s*#.*)?$', val)
            m_sq = re.match(r"^'([^']+)'(\s*#.*)?$", val)
            if m_dq:
                license_file = m_dq.group(1)
            elif m_sq:
                license_file = m_sq.group(1)
            else:
                sys.stderr.write(f"{path}:{lineno}: invalid license-file\n")
                sys.exit(1)
    # Scan quotes and brackets on this line.
    i = 0
    in_str = None
    while i < len(line):
        ch = line[i]
        if in_str is not None:
            if ch == "\\" and in_str == '"':
                i += 2
                continue
            if ch == in_str:
                in_str = None
            i += 1
            continue
        if line[i:i + 3] in ('"""', "'''"):
            delim = line[i:i + 3]
            end = line.find(delim, i + 3)
            if end == -1:
                in_triple = delim
                break
            i = end + 3
            continue
        if ch == "#":
            break
        if ch in ('"', "'"):
            in_str = ch
        elif ch in ("[", "{"):
            depth += 1
        elif ch in ("]", "}"):
            depth -= 1
            if depth < 0:
                sys.stderr.write(f"{path}:{lineno}: unexpected closing bracket\n")
                sys.exit(1)
        i += 1
    if in_str is not None:
        sys.stderr.write(f"{path}:{lineno}: unclosed string\n")
        sys.exit(1)

if in_triple is not None or depth != 0:
    sys.stderr.write(f"{path}: unclosed string or bracket\n")
    sys.exit(1)
if not has_package or not has_name:
    sys.stderr.write(f"{path} is missing [package] name\n")
    sys.exit(1)
if license_file is not None:
    sys.stdout.write(validate_license_file(license_file) + "\n")
PY
}

texts_in() {
  find "$1" -type f ! -iname '*.rs' \
    \( -iname '*licen[cs]e*' -o -iname 'copying*' -o -ipath '*/licen[cs]es/*' \) | LC_ALL=C sort
}

notices_in() {
  find "$1" -type f ! -iname '*.rs' \
    \( -iname 'notice*' -o -iname 'copyright*' \) ! -ipath '*/licen[cs]es/*' | LC_ALL=C sort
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
  named=$(check_manifest "$package/Cargo.toml")
  count=$((count + 1))
  texts=$(texts_in "$package")
  if [ -n "$named" ]; then
    if [ ! -s "$package/$named" ]; then
      missing="$missing  $name: license-file names $named, which is not there"$'\n'
      continue
    fi
    if ! grep -Fxq -- "$package/$named" <<< "$texts"; then
      texts="$package/$named"$'\n'"$texts"
    fi
  fi
  {
    printf '\n==== %s\n' "$name"
    if license_line=$(grep -m 1 '^license *=' "$package/Cargo.toml"); then
      printf '%s\n' "$license_line"
    else
      rc=$?
      if [ "$rc" -ne 1 ]; then
        echo "$package/Cargo.toml could not be read" >&2
        exit 1
      fi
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
