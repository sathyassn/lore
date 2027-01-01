# Changelog

This file says what changes for the users of Lore, newest version first.
It follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/) and
[Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2027-01-01

First release of Lore for macOS (Apple silicon) and Linux (x86-64) only.

### Added

- `lore init` sets up a collection from one of four built-in sets while preserving existing files, adding a line to `AGENTS.md` and `/index.md` to `.gitignore` in Git repositories. `lore new` creates a document with the required labels for its type, and both commands preview changes before `--write`.
- `lore adopt` proposes a type for each folder, adds missing `type`, `title`, and `date` labels, and writes notes for PDF, photo, and office files without changing existing lines. Without `--write` it only prints a preview.
- `lore set` adds, changes, removes, and renames single labels in one or many documents while keeping every other byte as found. `--save-preview FILE` saves a preview file even without `--write`, and `--preview FILE --write` applies only the exact reviewed change.
- `lore move` moves or renames a document with its attached files and updates links pointing to and from it after showing a preview without `--write`. Links Lore cannot rewrite stop the move unless `--leave-broken` is passed, and repeating the call finishes an interrupted run.
- `lore put` moves a paper into its type folder with a companion note and removes the old file only after the copy is read back and flushed to disk. Repeating the same call finishes an interrupted run.
- `lore replace` records a successor for an older document, updates the old document's closing status, and refuses circular replacement chains. When the replacement is a paper file, it files the paper and its note on the way as `lore put` does.
- `lore find` searches documents by label, date, and words. It reports what was omitted and exits `2` when a document cannot be read or compared.
- `lore due` lists upcoming dates from document labels with overdue items first. It names unreadable dates and exits `2` when any appear.
- `lore check --style` lists document style issues including a wrong first heading, multiple level-1 headings, skipped heading levels, empty sections, code blocks without a language, and missing required sections. Turn it on for every run with `checks: {style: list}` or `checks: {style: stop}` in `lore.yaml`.
- `lore check --fix` lists candidate targets for broken links. It rewrites a link only with `--write` and `--accept FILE:LINE=TARGET`.
- `lore check --changed FILE...` checks only the named files plus any document whose links a deleted file broke. `lore check` also accepts a single document path in place of a folder.
- `lore check` lists PDF, photo, and office files without a note and inbox papers older than 7 days, configurable with `note_for`, `inbox`, and `checks: without_note` in `lore.yaml`. `lore find` and `lore due` count unnoted files, and `lore due` lists inbox papers.
- `lore check` verifies files named in `about`, `replaced_by`, and `resource`. It stops on missing files, duplicate `resource` notes for one file, and circular replacement chains.
- `lore check` verifies HTML `href` and `src` links, headings in `[[Name#Heading]]`, and reference links `[text][name]` with no definition.
- `lore check` lists without stopping links to replaced documents, unchecked block marks, and symbolic links that leave the collection. A table row that links to a replaced document alongside a visible navigable link to its successor is left out of the replaced-document hint (an image, empty link, or HTML link with `hidden` does not count).
- `lore check` runs the same privacy scan as `lore privacy` and stops on private data even under `enforce: list`.
- `lore privacy` applies `privacy: allow` and `privacy: off` from `lore.yaml` and scans file and folder names for private values.
- `extends` in `lore.yaml` layers settings on a built-in set or another file in the collection up to three levels deep. Reports name the layer that supplied each rule.
- Four built-in sets cover a technical project, a personal project, personal affairs, and a CodeFlow project, each with Open Knowledge Format 0.2 examples. The `codeflow` set assigns document types by folder, leaves CodeFlow records read-only, resolves file names and successors by id, and places generated `docs-portal/` outputs under `exclude_checks` so non-privacy checks skip them while privacy scanning stays on.
- `addresses` in `lore.yaml` maps site URLs such as `/docs/css/Color` to collection folders for `lore check`. `heading_space` sets how a site encodes spaces in heading anchors.
- While a `lore init` run is unfinished, commands name the call that resumes it, writing commands refuse to start, `lore check` reports a fault, and `lore index` keeps the old index. `lore init --moved` finishes an interrupted setup after the collection folder was moved.
- `lore set` preserves edits saved by another program while writing and reports them. On macOS and Linux this requires a disk that supports atomic two-file exchange.
- Cross-platform checks refuse backslashes, Windows drive letters, and UNC shares in portable collection paths, including `[[wikilinks]]`. Full Windows support waits for a Windows machine to try it on; on Windows, reading, checking, and `lore new --write` into existing folders are implemented while creating missing folders and all other writing commands refuse before changing anything on disk.

### Changed

- **Breaking:** `lore index` now writes `index.md` at the top of the collection instead of printing to standard output. Pass `--format markdown` or `--format json` to print to standard output.
- **Breaking:** `lore index` now writes the index even when documents have faults, names what it could not read, and exits `0` when all files are read, `2` when anything cannot be read, and `1` only when `--check` finds drift. Run `lore check` when a pipeline needs document faults to fail with exit `1`.
- **Breaking:** `lore index` now writes a new Markdown layout putting each note and its attached files in one row with sections for "Replaced", "Not labelled yet", and "Could not be read", plus `lore-manifest/v2` JSON with tags, attached files, and unlabelled documents. Update manifest readers to `lore-manifest/v2`; earlier generated index files are still recognised and replaced.
- **Breaking:** `lore index` now shows file names in its messages instead of redacting them by default. Pass `--hide-paths` to hide paths; `--reveal-paths` is accepted with no effect.
- **Breaking:** `lore.json` is no longer read, and every command exits `2` while it is present except `lore init`, which writes `lore.yaml` beside it. Move your settings into `lore.yaml` and remove `lore.json`.
- **Breaking:** Document types now come from the `type` label rather than file paths, `include` is removed, and every non-excluded Markdown file needs `type`, `title`, and `date`. Remove `include` from `lore.yaml` and add the required labels to your documents.
- **Breaking:** `lore check` now separates stopping faults from non-stopping hints such as stale review dates and orphans, and exits `2` when a file or folder cannot be read. Update scripts for exit `2`, or raise specific checks to `stop` in `lore.yaml`.
- **Breaking:** `lore check` and `lore privacy` now show file names by default, refuse `--reveal-paths`, and `lore check` emits `lore-report/v2` JSON. Remove `--reveal-paths`, pass `--hide-paths` when redaction is needed, and update JSON readers to `lore-report/v2`.
- **Breaking:** `lore check` can now exit `1` on collections that passed before because it enforces the new label, link, and privacy checks. Fix the reported findings or set `enforce: list` where only warnings are wanted, noting that privacy findings and unfinished runs still stop.
- **Breaking:** `lore privacy` now exits `2` instead of `1` when a file or folder cannot be read. Update callers to treat exit `2` as an unreadable input error.
- **Breaking:** `lore privacy --format json` now emits `lore-privacy/v2`, renaming `summary.files` to `summary.documents`, moving unreadable paths to `not_read`, and setting `paths` to `shown` or `hidden`. Update JSON readers to the `lore-privacy/v2` fields.
- **Breaking:** Links to regular files ending with a slash, such as `guide.md/`, now fail `lore check` in every folder. Remove the trailing slash from links that point to files.
- **Breaking:** `lore index` now exits `2` instead of overwriting an existing file that is neither empty nor an unmodified Lore output (so an index with an added line is kept too), and on Linux and macOS restores any save made meanwhile using atomic file exchange. Move or delete non-generated files at the output path, and keep outputs on a supported disk.
- **Breaking:** Every command now exits `2` instead of `0` or `1` when writing its output fails, while keeping its normal status on a closed pipe. Ensure standard output is writable in scripts; a standard output closed before start or opened only for reading is not noticed.
- **Breaking:** Settings passed through a named pipe or device, including `--config <(command)`, now fail with exit `2`. Save the settings as a regular file before passing `--config`.
- **Breaking:** `lore index` now exits `2` before reporting document findings or `--check` drift when an output path is a folder, named pipe, device, or lies below a regular file. Point `--output` and `--manifest` at regular file paths.
- **Breaking:** `lore index` now exits `2` when `--output` and `--manifest` resolve to the same file or when creating a new output on a disk without hard links. Choose two distinct output paths on a disk that supports hard links.
- **Breaking:** `lore privacy` now exits `2` when the target folder or its in-tree settings file is a symbolic link. Name the real folder the link points to, or pass settings with `--config`.
- **Breaking:** `lore check` and `lore index` now report links that pass through a missing folder, such as `missing/../page.md`, as broken. Rewrite those links to existing relative paths.
- `lore index` refuses an existing output larger than 64 MiB (both on write and in `--check` when the file starts with Lore's mark), exiting `2` with the file name and limit without reading the file whole or writing anything. `lore put` and other writing commands also refuse files larger than 64 MiB with the file name, size, and limit, writing nothing, and `max_file_bytes` in `lore.yaml` is capped at 64 MiB.
- A document whose `replaced_by` target does not exist no longer counts as replaced, so `lore find` and `lore due` keep it in their results and report the missing target.
- `lore index` skips rewriting files when only the date would change, and `--check` reports how many documents and files changed.
- Links in an index written to another folder now resolve relative to that folder instead of the collection root, and output paths sharing no folder with the collection are refused.
- `lore check` now stops when an attached file matches two notes, such as `car.pdf` beside both `car.md` and `car.markdown`.
- `lore check` no longer looks for a file path when a document type names its successor by id.
- Links to existing files elsewhere in the same repository now pass `lore check`, while links leaving a collection outside any repository are listed without stopping.
- Links starting with `/` that match no file or folder in the collection no longer stop `lore check` and are counted once per prefix.
- Wikilinks now match case-insensitively, find excluded pages, and accept dots in names such as `[[Release 1.2]]`, while `[[1]](notes.md)` counts as an ordinary link.
- Anchors declared with `{#name}`, `id`, and `<a name>` now resolve as `#anchor` targets.
- Unused link reference definitions no longer count as links, so they cannot fail as broken links or keep a document from being reported as an orphan.

### Fixed

- A document or parent folder replaced by a symbolic link while Lore reads is no longer followed, and what could not be read is reported with exit `2`.
- Links using `..` behind a symbolic link now follow the path the same way the file system does.
- `lore check` now skips index and manifest files written by `lore index` unless they exceed `max_file_bytes`, and documents linked only from such an index are still reported as orphans.
- `lore index` now accepts links to the index and manifest it is about to write, including through linked folders, and reports an ambiguous `[[wikilink]]` before writing.
- `lore index --check` now reports findings for a source document and links to it when that document is passed as `--output` or `--manifest`.
- `lore index --check` no longer hangs when an output is a named pipe and now exits `2`.
- `lore --help` and `lore --version` no longer panic when the reader closes the pipe.
- `lore index` no longer overwrites settings or non-empty source documents.
- `lore index` now writes each output to a temporary file before replacing the target so interrupted runs leave the old file whole and keep its permission bits.
- With `--hide-paths`, `lore privacy` now hides paths, invalid values, and invalid patterns in error messages as `path#<sha256-12>`. Even without `--hide-paths`, errors hide private values in file and folder names, and reports hide the kinds that the settings search for.
- `lore privacy` now finds home paths with non-ASCII user names and Windows home paths that mix `\` and `/`.
- Very long glob patterns and patterns with many wildcards no longer exhaust the stack or run without end.
- `lore move` now links an unchanged attached file directly to the destination instead of creating a temporary file beside it first.

### Known limits

- A kill while Lore writes or renews its unfinished-run record, or in the moment between renaming its own temporary file for removal and removing it, can leave a hidden `.lore-*.tmp` file behind. Document contents stay whole, though an interrupted move can leave the moved document with narrower permissions (`0600`), which a repeat run keeps. A later run removes some leftover `.lore-*.tmp` files, not all; inspect any remaining one before deleting it.
- Do not let another program change the same files while `lore move` runs: Lore checks files before acting on them, not in the same instant.

[Unreleased]: https://github.com/sathyassn/lore/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/sathyassn/lore/releases/tag/v0.1.0
