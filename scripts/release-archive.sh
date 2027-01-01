#!/usr/bin/env bash
# Builds `lore` for one target with machine paths remapped out, packs the
# release archive into a temporary file beside the output using CodeFlow's
# naming (`lore-cli-<triple>.tar.xz` on Unix, `.zip` on Windows), verifies that
# the archive and program hold no home path or user name, runs a smoke check
# from the unpacked archive, and renames the archive into place only at the end.
# It publishes nothing.
#
# Usage: scripts/release-archive.sh <target> <output folder> [<licence file>]
#
# The licence file holds the licence texts of the third-party crates. The
# release workflow always passes one. Without it the archive is for local
# trial only.
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  echo "usage: release-archive.sh <target> <output folder> [<licence file>]" >&2
  exit 2
fi

# Refuse caller build/linker flag variables so no external flags enter the
# binary; unset empty ones as well before invoking Cargo.
while IFS= read -r var; do
  case "$var" in
    RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_BUILD_RUSTFLAGS|LDFLAGS|CARGO_TARGET_*_RUSTFLAGS|CARGO_TARGET_*_LINKER)
      if [ -n "${!var:-}" ]; then
        echo "unset $var before running release-archive.sh so no caller build or linker flags enter the binary." >&2
        exit 1
      fi
      unset "$var"
      ;;
  esac
done < <(compgen -e | LC_ALL=C sort)

target=$1
mkdir -p "$2"
output=$(cd "$2" && pwd)
licences=${3:-}
if [ -n "$licences" ]; then
  test -s "$licences"
  licences=$(cd "$(dirname "$licences")" && pwd)/$(basename "$licences")
fi
cd "$(dirname "$0")/.."

case "$target" in
  *-windows-*) program=lore.exe ending=zip ;;
  *) program=lore ending=tar.xz ;;
esac

# The package id ends in `#lore-cli@0.1.0` or `#0.1.0`.
version=$(cargo pkgid --locked --package lore-cli)
version=${version##*[@#]}
name="lore-cli-$target"

# Fixed commit timestamp so repeated builds on the same machine produce
# identical archives.
epoch=$(git log -1 --format=%ct HEAD)
touch_ts=$(TZ=UTC git log -1 --format=%cd --date=format-local:%Y%m%d%H%M.%S HEAD)

# Remap machine paths (home, source tree, Cargo home, rustup and toolchain
# sysroot) out of the compiled program. Put broader prefixes first because
# rustc applies the last matching --remap-path-prefix.
sep=$'\x1f'
encoded_flags=""
add_remap() {
  local from=$1 to=$2
  [ -n "$from" ] || return 0
  encoded_flags="${encoded_flags:+$encoded_flags$sep}--remap-path-prefix=$from=$to"
}

repo_root=$(pwd)
repo_real=$(pwd -P)
home_dir=${HOME:-}
home_real=""
if [ -n "$home_dir" ] && [ -d "$home_dir" ]; then
  home_real=$(cd "$home_dir" && pwd -P)
fi
cargo_home=${CARGO_HOME:-${home_dir:+$home_dir/.cargo}}
cargo_home_real=""
if [ -n "${cargo_home:-}" ] && [ -d "$cargo_home" ]; then
  cargo_home_real=$(cd "$cargo_home" && pwd -P)
fi
rustup_home=${RUSTUP_HOME:-${home_dir:+$home_dir/.rustup}}
rustup_home_real=""
if [ -n "${rustup_home:-}" ] && [ -d "$rustup_home" ]; then
  rustup_home_real=$(cd "$rustup_home" && pwd -P)
fi
rustc_sysroot=$(rustc --print sysroot)
user_name=$(id -un 2>/dev/null || printf '%s' "${USER:-}")

add_remap "$home_dir" "/build-home"
[ "$home_real" = "$home_dir" ] || add_remap "$home_real" "/build-home"
add_remap "$repo_root" "/lore"
[ "$repo_real" = "$repo_root" ] || add_remap "$repo_real" "/lore"
add_remap "$cargo_home" "/cargo"
[ "$cargo_home_real" = "$cargo_home" ] || add_remap "$cargo_home_real" "/cargo"
add_remap "$rustup_home" "/rustup"
[ "$rustup_home_real" = "$rustup_home" ] || add_remap "$rustup_home_real" "/rustup"
add_remap "$rustc_sysroot" "/rustc"

CARGO_ENCODED_RUSTFLAGS="$encoded_flags" \
  cargo build --release --locked --package lore-cli --target "$target"

work=$(mktemp -d "$output/.work-XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/pack/$name" "$work/unpacked"
cp "${CARGO_TARGET_DIR:-target}/$target/release/$program" "$work/pack/$name/"
cp LICENSE README.md CHANGELOG.md "$work/pack/$name/"
if [ -n "$licences" ]; then
  cp "$licences" "$work/pack/$name/THIRD-PARTY-LICENSES.txt"
else
  echo "no licence file given: this archive is for local trial only" >&2
fi

# Normalize permissions and modification times to the commit timestamp.
chmod 0755 "$work/pack/$name" "$work/pack/$name/$program"
chmod 0644 "$work/pack/$name/LICENSE" "$work/pack/$name/README.md" "$work/pack/$name/CHANGELOG.md"
if [ -f "$work/pack/$name/THIRD-PARTY-LICENSES.txt" ]; then
  chmod 0644 "$work/pack/$name/THIRD-PARTY-LICENSES.txt"
fi
find "$work/pack/$name" -type f | LC_ALL=C sort | while IFS= read -r item; do
  TZ=UTC touch -t "$touch_ts" "$item"
done
TZ=UTC touch -t "$touch_ts" "$work/pack/$name"

# Pack into a staged archive beside the target; rename only after all checks pass.
staged="$work/$name.$ending"
archive="$output/$name.$ending"
if [ "$ending" = zip ]; then
  (cd "$work/pack" && 7z a -tzip "$staged" "$name" >/dev/null)
  (cd "$work/unpacked" && 7z x "$staged" >/dev/null)
else
  # Pack sorted entries with uid=0, gid=0, no user/group names, fixed commit
  # mtime, and no macOS metadata/xattrs so repeated runs on the same machine
  # give the same checksum.
  tar_version=$(tar --version 2>&1 || true)
  case "$tar_version" in
    *'GNU tar'*)
      (cd "$work/pack" && find "$name" | LC_ALL=C sort | \
        LC_ALL=C tar --format=ustar --owner=0 --group=0 --numeric-owner \
          --mtime="@$epoch" --no-recursion -T - -cJf "$staged")
      ;;
    *)
      (cd "$work/pack" && find "$name" | LC_ALL=C sort | \
        COPYFILE_DISABLE=1 LC_ALL=C tar --format=ustar --uid=0 --gid=0 --uname= --gname= \
          --no-mac-metadata --no-xattrs --no-recursion -T - -cJf "$staged")
      ;;
  esac
  tar -C "$work/unpacked" -xJf "$staged"
fi

started="$work/unpacked/$name/$program"

# Verify that neither the archive nor the unpacked program holds a home path,
# build-machine path, or user name (and for tar.xz, zero uid/gid, blank owner
# names, sorted entries, and fixed commit mtime). Never print raw values.
check_no_machine_paths() {
  python3 - "$staged" "$started" "$ending" "$epoch" \
    "$home_dir" "$home_real" "$repo_root" "$repo_real" \
    "$cargo_home" "$cargo_home_real" "$rustup_home" "$rustup_home_real" \
    "$rustc_sysroot" "$user_name" <<'PY'
import lzma, re, sys, tarfile, zipfile

(
    staged,
    program,
    ending,
    epoch_s,
    home_dir,
    home_real,
    repo_root,
    repo_real,
    cargo_home,
    cargo_home_real,
    rustup_home,
    rustup_home_real,
    rustc_sysroot,
    user_name,
) = sys.argv[1:]
epoch = int(epoch_s)
errors = []

if ending == "tar.xz":
    with tarfile.open(staged, "r:xz") as tf:
        members = tf.getmembers()
        names = [m.name for m in members]
        if names != sorted(names):
            errors.append("archive entries are not sorted")
        for m in members:
            if m.uid != 0 or m.gid != 0 or m.uname or m.gname:
                errors.append(f"archive member {m.name} carries owner or group metadata")
            if m.mtime != epoch:
                errors.append(f"archive member {m.name} does not carry the commit timestamp")
    with lzma.open(staged, "rb") as fh:
        archive_bytes = fh.read()
else:
    chunks = []
    with zipfile.ZipFile(staged, "r") as zf:
        for info in zf.infolist():
            chunks.append(zf.read(info.filename))
    archive_bytes = b"\n".join(chunks)

with open(program, "rb") as fh:
    program_bytes = fh.read()

labeled_paths = [
    ("home-path", home_dir),
    ("home-path", home_real),
    ("repo-path", repo_root),
    ("repo-path", repo_real),
    ("cargo-home", cargo_home),
    ("cargo-home", cargo_home_real),
    ("rustup-home", rustup_home),
    ("rustup-home", rustup_home_real),
    ("rustc-sysroot", rustc_sysroot),
]
if user_name:
    labeled_paths.extend([
        ("user-home-path", f"/Users/{user_name}"),
        ("user-home-path", f"/home/{user_name}"),
        ("user-home-path", f"\\Users\\{user_name}"),
    ])

home_re = re.compile(rb"/(?:Users|home)/[A-Za-z0-9._-]+/")

for target_label, data in (("archive", archive_bytes), ("program", program_bytes)):
    seen = set()
    for kind, value in labeled_paths:
        if not value or value == "/":
            continue
        needle = value.encode("utf-8", "surrogateescape")
        if needle in data and kind not in seen:
            errors.append(f"{target_label} holds a machine {kind}")
            seen.add(kind)
    if home_re.search(data) and "unix-home-path" not in seen:
        errors.append(f"{target_label} holds a home path")
        seen.add("unix-home-path")

if errors:
    for err in errors:
        sys.stderr.write(f"release-archive check failed: {err}\n")
    sys.exit(1)
PY
}

check_no_machine_paths

said=$("$started" --version)
if [ "$said" != "lore $version" ]; then
  echo "the program in the archive says '$said', not 'lore $version'" >&2
  exit 1
fi
"$started" check fixtures/check/links/pass --as-of 2026-06-30

if [ -L "$archive" ] || [ -d "$archive" ]; then
  echo "refusing to overwrite link or folder: $archive" >&2
  exit 1
fi
mv -f "$staged" "$archive"
echo "built and verified: $name.$ending"
