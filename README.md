# Lore

Lore (`lore`) checks the written record across repositories, bot homes and vaults:
Markdown and YAML hygiene, provenance, freshness and the link and orphan graph.
It also generates indexes and scans for private data. It cannot search documents
yet.

Lore is a standalone, lowest-layer tool. It depends on no other project: never on
CodeFlow, Agent Fleet, the Workstation Kit, cf-acct or agent-ops. Other tools
call Lore, never the reverse. Its core is deterministic and makes no model calls.

## Status

Slice 1 (`lore check`, TSK-001), Slice 2 (`lore index`, TSK-002) and Slice 3
(`lore privacy`, TSK-003) are built. Structured local search comes in a later
slice.

Lore supports macOS and Linux. Windows is not supported: `lore index` cannot
tell there whether two names are one file.

## Install

There are no released binaries yet. Lore is built from a checkout of this
repository with Rust 1.88 or later. In the folder of the checkout:

```text
cargo install --locked --path crates/lore-cli
lore --version
```

`--locked` builds with exactly the dependencies in `Cargo.lock`. Cargo puts the
program into its `bin` folder, `~/.cargo/bin` unless configured otherwise; that
folder must be on your `PATH`.

## First run

These two commands run in the folder of the checkout, on test documents that
come with it. The fixed date keeps the result the same on every day. The first
tree is clean (exit `0`), the second has five different problems (exit `1`):

```console
$ lore check fixtures/check/links/pass --as-of 2026-06-30
lore check: 0 findings in 4 documents (as of 2026-06-30)
input 0, frontmatter 0, provenance 0, freshness 0, links 0, orphans 0
$ lore check fixtures/journey/before --as-of 2026-06-30 --reveal-paths
lore check: 5 findings in 5 documents (as of 2026-06-30)
input 0, frontmatter 1, provenance 1, freshness 1, links 1, orphans 1
guide.md provenance/missing-field field=source
guide.md:9 links/broken-anchor target=setup.md#install
notes/today.md:5 freshness/stale type=note last_reviewed=2026-06-01 age_days=29 max_age_days=14
old-plan.md orphans/orphan type=guide
setup.md frontmatter/missing-frontmatter
```

For your own documents, put a [`lore.json`](#config-lorejson) into their folder
and run `lore check` there. `lore privacy` also runs without one.

## Update and undo

- **Update:** `git pull` in the checkout, then the install command again. Read
  [`CHANGELOG.md`](CHANGELOG.md) for changes that need action.
- **Back to an earlier version:** `git checkout <commit>` in the checkout, then
  the install command again.
- **Remove:** `cargo uninstall lore-cli`. Lore stores no settings or data
  outside the files you name; `lore.json` and generated files stay.
- **Undo a generated index:** delete the index and the manifest, or restore
  their earlier version from your version control. Lore keeps no copy of a
  file it replaces.

## Output errors

Every command, `--help` and `--version` included, exits `2` when its output
cannot be written, for example on a full disk. What did arrive may then be cut
off. When this happens to the last line of `lore index --output`, the files are
already in place. A closed pipe, as in `lore check | head -1`, is not an error:
the command prints no message and exits as it would have without the pipe.
Known limit: Lore does not notice a standard output that is closed before the
start (`>&-`) or open only for reading; it then behaves as with `/dev/null`.

## First slice: `lore check`

Reads a declared tree, writes no files, opens no network connection and gives
a deterministic report.

```text
lore check [PATH] [--as-of YYYY-MM-DD] [--format text|json] [--config FILE] [--reveal-paths]
```

- `PATH` defaults to the current folder; `--config` defaults to
  `PATH/lore.json`.
- `--as-of` defaults to today in UTC. Pass it in CI so results do not change
  with the calendar.
- Exit `0` clean, `1` findings, `2` bad input or config (a missing tree, an
  unreadable or invalid config, a bad argument).

### Config: `lore.json`

The config must be a regular file or a symbolic link to one (`lore privacy`
accepts a link only when it is named with `--config`). A folder, a named pipe or
a device is refused with exit `2`, so `--config <(command)` does not work.

```json
{
  "types": [
    {"name": "runbook", "include": ["runbooks/**/*.md"], "max_age_days": 90},
    {"name": "doc", "include": ["**/*.md"], "max_age_days": 365}
  ],
  "exclude": ["drafts/**"],
  "required": ["owner", "status", "source", "last_reviewed"],
  "entry_points": ["README.md", "index.md"],
  "exempt_status": ["archived", "superseded"],
  "max_file_bytes": 16777216
}
```

- `types` (required): an ordered list. The first type whose `include` matches
  a file owns it; a file no type matches is out of scope, never read and
  never counted as a document. A document may still link to it.
- `exclude`: applied before every type.
- `required`: frontmatter fields every document needs. Default shown.
- `entry_points`: documents allowed to have no inbound link. Default
  `README.md` and `index.md` at the root.
- `exempt_status`: `status` values the freshness check skips. Default shown.
- `max_file_bytes`: a larger document is reported as `input/file-too-large`
  and not read. Default 16 MiB.
- `privacy` (optional): allowlists for `lore privacy` (`allow_emails`,
  `allow_private_ips` supporting exact IP, glob or CIDR, and `allow_paths`
  tree-relative globs).
- Unknown keys are errors. Globs match the whole tree-relative path with `/`
  separators: `*` and `?` stay inside one segment, `**` spans segments, and
  `[a-z]`, `[!a-z]` and `{a,b}` are supported.

### Checks

| Check | Codes | Rule |
|---|---|---|
| frontmatter | `missing-frontmatter`, `malformed-frontmatter`, `duplicate-field` | A YAML mapping between `---` lines at the start of the file (a UTF-8 BOM and CRLF are fine). |
| provenance | `missing-field`, `invalid-date` | Every `required` field is present and not empty: null, blank text, `[]` and `{}` count as empty. `last_reviewed` is a real `YYYY-MM-DD` date with no time. |
| freshness | `stale`, `future-date` | `age = as_of - last_reviewed` in whole days. Stale when `age > max_age_days`; equal is fresh. A missing or invalid date is a provenance finding only. `exempt_status` documents are skipped. |
| links | `broken-link`, `link-escapes-root`, `broken-anchor`, `wikilink-unresolved`, `wikilink-ambiguous` | Inline, image and reference-style links and `[[wikilinks]]`, outside code. A reference definition counts only when a link or image uses it. URLs with a scheme (`https:`, `mailto:` and so on) are skipped. Relative targets resolve from the document's folder, through symbolic links; a leading `/` means the tree root. `#anchor` must match a GitHub heading slug of the target (repeats take `-1`, `-2`) if the target is a document in scope; in any other file it is not checked. Letter case must match exactly. Wikilinks match a file name or stem, or a path suffix such as `[[area/topic]]`. |
| orphans | `orphan` | An in-scope document that is not an entry point and has no inbound link from another in-scope document. Self links do not count. |
| input | `not-utf8`, `file-too-large`, `unreadable-file`, `unreadable-directory` | A file or folder the check could not read. |

The walk never follows symbolic links and skips `.git` folders.

### Report

`--format json` prints `lore-report/v1`: `schema`, `as_of`, `paths`,
`summary` (`documents`, `findings`, `by_check`) and `findings`, with keys
sorted and findings ordered by path, line, check and code. The same tree and
`--as-of` give the same bytes. Paths and link targets are shown as
`path#<first 12 hex digits of SHA-256>`; `--reveal-paths` shows them as
written, for local use. A tree path is hashed and ordered by its exact bytes,
so file names that are not valid UTF-8 keep distinct identities; revealed,
each such byte is shown as `\xNN`.

Error messages of `lore check` and `lore index` (exit `2`) are not redacted:
they name the tree, config or output as it was given.

## Second slice: `lore index`

Validates the tree with the Slice 1 checks and builds a deterministic Markdown
documentation index and `lore-manifest/v1` JSON manifest. It looks at the outputs
first. A symbolic link, a named pipe or another output that is not a regular file
ends the run with exit `2` before any document is checked. Without `--check`, so
does an existing file that is not empty and that Lore does not recognize as its
own; Lore keeps that file. If validation then reports any finding, `lore index`
prints the findings to standard error, writes nothing and exits `1`.

```text
lore index [PATH] [--as-of YYYY-MM-DD] [--format markdown|json] [--config FILE] [--output PATH] [--manifest FILE] [--check] [--reveal-paths]
```

- Without `--output` or `--manifest`, `lore index` writes nothing to disk and
  prints the Markdown index (default) or `lore-manifest/v1` JSON manifest to
  standard output.
- `--output DIR` writes (or `--check`s) both `DIR/index.md` and
  `DIR/manifest.json` (pass `--format markdown` or `--format json` to select
  only one). `--output FILE.md` writes Markdown, `--output FILE.json` writes
  the manifest, and `--manifest FILE` sets the manifest file path explicitly.
- Links in an index written inside `PATH` are relative to its folder; elsewhere
  they are relative to `PATH`.
- A renderer that shows an index saved outside `PATH` must resolve its links from
  `PATH`, not from the folder of the index.
- An index or manifest inside `PATH` is not a document, for `lore index` and
  `lore check` alike: it is not counted, needs no frontmatter, and its links do
  not save a document from being an orphan. Documents may link to it. For
  `lore index`, such a link is valid before the first run has written the file;
  `lore check` reports it until then. `lore privacy` scans a generated index
  like any other Markdown file.
- A file counts as generated only if its whole content has the form that
  `lore index` writes now or wrote before, and its numbers fit its entries, in a
  manifest also for each type. The first line of an index or the `schema` field
  of a manifest alone is not enough. An index with an added line, or a manifest
  with an added field or a `sha256` that is not 64 lowercase hexadecimal digits,
  is an ordinary file: it is checked like any document, and `lore index` does not
  replace it. An edit that keeps the form, such as another
  title, is overwritten at the next run.
- An empty file that an interrupted run left counts as an output only for a run
  that names it; `lore check` checks it like a document. An index above
  `max_file_bytes` is reported as `input/file-too-large` by later checks.
- An output must be missing, empty or a generated file, inside and outside
  `PATH`. `lore index` exits `2` and keeps any other file. It does the same for
  an output that is a symbolic link, a read-only file or not a regular file. To
  use the place of such a file, move or delete the file first.
- At the start, `lore index` checks for symbolic links, for outputs that are not
  regular files and for files that are not empty and that it does not recognize
  as its own. An empty file is replaced, whoever made it. Whether it can write an
  output is checked only after the scan, before any content is written. Right
  before an existing output is replaced, all of this is checked again, and it
  must still be the file found at the start (same disk and file number);
  otherwise the run exits `2`.
- An existing output that disappears during the run is written as a new one. A
  new output needs a disk with hard links: without them it is not written and
  the run exits `2`. A file that appears at its place during the run is kept,
  and the run exits `2`.
- Known limits: when another program changes what is at the place of an output
  in the very short time around the last check, even by putting a link to the
  same file there, `lore index` does not notice and may overwrite the change.
  The new file keeps the permission bits of the old one, not its owner, group or
  access list.
- `lore index` exits `2` and writes no content when both outputs are one file.
  The file system decides: `lore index` first creates each missing output as an
  empty file, so two names that differ only in letter case or Unicode form are
  refused where they are one file and accepted where they are two. `--check`
  creates nothing, so it reports both as missing while neither exists.
- Each output is completed in a temporary file in the same folder and then
  moved into place, so an interrupted run leaves the old file whole. It may
  leave an empty output, which the next run uses again, or a
  `.lore-index-*.tmp` file. A run that fails removes its empty and temporary
  files but may leave folders it created. Either may leave a new index beside
  an old or missing manifest.
- Two `lore index` runs that write the same output at the same time are not
  supported.
- `--check` compares existing output files byte-for-byte without writing
  anything: exit `0` when up to date, `1` when missing or stale (paths redacted
  unless `--reveal-paths` is passed), `2` on bad input or config, or when an
  output is not a regular file. A document named as an output stays in the
  check: its findings are reported as without `--check`.
- Generated files depend only on validated document content and `lore.json`
  (not on `--as-of`), so `--check` does not drift with the calendar while
  documents remain fresh.

### Manifest: `lore-manifest/v1`

Canonical sorted-key JSON with `schema` (`lore-manifest/v1`), `summary`
(`documents`, `by_type`, `links`) and `documents` ordered by exact tree path
bytes. Each document entry records `path`, `type`, `title` (frontmatter
`title`, else first H1 heading, else file stem), `entry_point`, `sha256`,
top-level scalar `frontmatter`, sorted `headings`, `links_out` and `links_in`.

## Third slice: `lore privacy`

Read-only privacy and secret scanner over Markdown documentation trees. It
writes no files, never follows symbolic links, skips `.git` directories, and
never echoes raw matched secret or personal values.

```text
lore privacy [PATH] [--format text|json] [--config FILE] [--allow-email PATTERN]... [--allow-private-ip RULE]... [--reveal-paths]
```

- `PATH` defaults to the current folder. When `--config` is passed, or when
  `PATH/lore.json` exists, `lore privacy` uses its `types`, `exclude`,
  `max_file_bytes` and optional `privacy` allowlists. When no `lore.json` is
  present, it scans `**/*.md` and `**/*.markdown`.
- A `PATH` or a `PATH/lore.json` that is itself a symbolic link is refused with
  exit `2`. A config named with `--config` may be one.
- `--allow-email PATTERN` (repeatable) allows emails matching a
  case-insensitive glob such as `*@example.com`.
- `--allow-private-ip RULE` (repeatable) allows private or CGNAT IPv4 literals
  matching an exact IP, glob or CIDR block such as `10.0.0.0/24`.
- Exit `0` clean, `1` findings, `2` bad input, flag or config.

### Privacy categories

| Category | Codes | Rule |
|---|---|---|
| network | `tailscale-host`, `cgnat-ip`, `rfc1918-ip` | `*.ts.net` hosts, CGNAT `100.64.0.0/10` and RFC 1918 private IPv4 literals (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`). |
| path | `macos-home-path`, `linux-home-path`, `windows-home-path` | Local workstation home paths (`/Users/<name>/`, `/home/<name>/`, `C:\Users\<name>\`); placeholders like `<name>` are ignored. |
| secret | `github-token`, `gitlab-token`, `api-key-sk`, `aws-access-key`, `private-key` | Common token prefixes (`ghp_`, `gho_`, `github_pat_`, `glpat-`, `sk-`, `AKIA`/`ASIA`) and PEM `BEGIN ... PRIVATE KEY` headers. |
| email | `email-address` | Email addresses not matched by configured or CLI `allow_emails` patterns. |
| input | `not-utf8`, `file-too-large`, `unreadable-file`, `unreadable-directory` | A file or folder the scanner could not read. |

### Privacy report: `lore-privacy/v1`

`--format json` prints canonical sorted-key `lore-privacy/v1` JSON with
`schema`, `paths`, `summary` (`files`, `findings`, `by_category`) and
`findings` ordered by path, line, column, category and code. File paths are
shown as `path#<sha256-12>` unless `--reveal-paths` is passed. Errors of
`lore privacy` show paths, invalid option values and invalid config patterns the
same way; config keys, type names and option names only when they hold a slash,
a backslash or a private value.

The value of a finding is always redacted (for example `ghp_[REDACTED]`,
`[REDACTED].ts.net`, `/Users/[REDACTED]/`, `[REDACTED]@[REDACTED]`), even with
`--reveal-paths`. In a revealed path, a file or folder name stays
`path#<sha256-12>` when it holds a value of a category above, allowlisted or
not, or when it follows `Users/` or `home/` at the start of the path. Other
names are shown as they are, whatever they say.

## Layout

- `crates/`: the Rust workspace crates, `lore-core` and `lore-cli`.
- `schemas/`: reserved for copies of external schemas; it holds none yet.
- `fixtures/`: synthetic test fixtures only.
- `document-types/`: three ready sets of document types to copy, for a technical
  project, a personal project and personal affairs, with made-up examples. Lore
  does not read their settings files. See
  [`document-types/README.md`](document-types/README.md).

## Development

Rust 1.88 or later (the workspace `rust-version`, set by the locked
dependencies).

```text
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Contributors turn on the Git hooks once in each clone; Git does not do it when
it clones:

```text
git config core.hooksPath .codeflow/git-hooks
```

The hooks check commits and branch names. They need the separate `codeflow`
program and refuse a commit without it; the message says how to install it.
Work on a branch such as `fix/<name>`, since a commit on `main` is refused.
Building, testing and running Lore need neither the hooks nor `codeflow`.

`LORE_BLESS=1 cargo test --test golden` rewrites the golden reports in
`fixtures/check/`; review the diff before committing it.

## License

Apache-2.0. See `LICENSE`.
