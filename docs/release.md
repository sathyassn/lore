# Release guide

This guide describes how Lore builds release archives and checksums. The
workflow `.github/workflows/release.yml` runs on manual dispatch only, builds
archives for each supported system, verifies `sha256.sum`, and uploads the
artifact `release-files`. It publishes nothing and sets no tag.

## Release files

Archive names follow the CodeFlow naming convention (`<package>-<triple>` and
`sha256.sum`), so CodeFlow and users check downloads the same way:

| File | System |
|---|---|
| `lore-cli-aarch64-apple-darwin.tar.xz` | macOS on Apple processors |
| `lore-cli-x86_64-unknown-linux-gnu.tar.xz` | Linux on x86-64 |
| `sha256.sum` | SHA-256 checksums of the archives |

Windows (`lore-cli-x86_64-pc-windows-msvc.zip`) is left out of the build matrix
until TSK-013 lands and Windows tests pass.

Each Unix archive unpacks to one folder named `lore-cli-<triple>/` holding the
`lore` binary, `LICENSE`, `README.md`, `CHANGELOG.md`, and
`THIRD-PARTY-LICENSES.txt`.

The binaries are not code-signed. Checking an archive against `sha256.sum`
downloaded from the same place shows only that the download is whole and
uncorrupted in transit, not who built it. For a build you can trust
independently, build from a verified Git commit yourself with
`cargo install --locked --path crates/lore-cli` (or run
`scripts/release-archive.sh` from a verified checkout), or wait for signed
releases (TSK-016).

Two runs of `scripts/release-archive.sh` on the same machine produce identical
archive bytes (fixed commit timestamp, sorted entries, zero owner and group
without names, and remapped build paths). Bit-for-bit equality across different
machines has not been checked.

## Run a trial build

Run the trial workflow on `main` after any change to
`.github/workflows/release.yml`, `scripts/release-archive.sh`,
`scripts/collect-licences.sh`, or the pinned Rust version:

1. Start the workflow `release` by hand under GitHub Actions, or run:

   ```sh
   gh workflow run release.yml --ref main
   ```

2. Wait for all jobs (`source`, `build`, and `checksums`) to pass. No tag or
   GitHub release is created.
3. Download the `release-files` artifact from that run into a clean folder.
4. Verify `sha256.sum` and start the binary for your system as shown in
   [Check and install an archive](#check-and-install-an-archive).

## Check and install an archive

Put the archive and `sha256.sum` in one folder and run the block for your
system. Each block unpacks and runs `lore` only if the checksum matches.

macOS on Apple processors:

```sh
(tmp=$(mktemp -d) && trap 'rm -rf "$tmp"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-aarch64-apple-darwin\.tar\.xz$' sha256.sum > "$tmp/lore.sum" &&
  shasum -a 256 --check "$tmp/lore.sum" &&
  tar -xJf lore-cli-aarch64-apple-darwin.tar.xz &&
  ./lore-cli-aarch64-apple-darwin/lore --version)
```

Because the binary is unsigned, macOS may block a browser download with a
quarantine attribute. After verifying the checksum, remove the attribute before
starting `lore`:

```sh
(tmp=$(mktemp -d) && trap 'rm -rf "$tmp"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-aarch64-apple-darwin\.tar\.xz$' sha256.sum > "$tmp/lore.sum" &&
  shasum -a 256 --check "$tmp/lore.sum" &&
  tar -xJf lore-cli-aarch64-apple-darwin.tar.xz &&
  xattr -d com.apple.quarantine lore-cli-aarch64-apple-darwin/lore &&
  ./lore-cli-aarch64-apple-darwin/lore --version)
```

Linux on x86-64:

```sh
(tmp=$(mktemp -d) && trap 'rm -rf "$tmp"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-x86_64-unknown-linux-gnu\.tar\.xz$' sha256.sum > "$tmp/lore.sum" &&
  sha256sum --check "$tmp/lore.sum" &&
  tar -xJf lore-cli-x86_64-unknown-linux-gnu.tar.xz &&
  ./lore-cli-x86_64-unknown-linux-gnu/lore --version)
```

If a checksum fails, do not unpack or run the archive. Delete it and download
it again.

To install Lore, copy `lore` into a folder on your `PATH`. To update or roll
back, replace that binary with the binary from another verified archive.

## Try an archive locally

Build and smoke-test one target archive on your own machine without publishing
anything:

```sh
scripts/release-archive.sh aarch64-apple-darwin target/release-trial
```

Without a third argument pointing to `THIRD-PARTY-LICENSES.txt`, the local
archive omits third-party licence texts and is for local trial only. Release
archives are built by the GitHub Actions workflow on a clean runner without
local Cargo configuration files outside the repository.

## Publication boundary

This workflow does not create tags or GitHub releases. Publication authority,
release notes, tagging, and public release verification belong to the owner
(TSK-016). Never move or reuse a published tag, and never replace an asset of a
published release.
