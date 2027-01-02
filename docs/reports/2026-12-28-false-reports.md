---
type: report
title: False reports on Lore, CodeFlow, and invented texts
date: 2026-12-28
kind: measurement
---

# False reports on Lore, CodeFlow, and invented texts

This report counts every finding of `lore check --style --as-of 2026-12-28` on a fixed set of repository documents in Lore and CodeFlow plus synthetic fixtures, proves against a pre-repair list of all 286 true reports that zero true reports were lost, records three targeted repairs plus orphan mention reporting, and enforces a test-suite ceiling.

## Task record check

Checked `project-management/tasks/` (`TSK-001` through `TSK-018`). `TSK-012` (`status: todo`, "Count the false reports again on five collections") covers re-counting the five external public collections (`rust-lang/rfcs`, `mdn/content`, `obsidianmd/obsidian-help`, `adr/madr`, `basecamp/handbook`) against `5620b92a8e71`. No existing task record covers counting and repairing false reports on Lore, CodeFlow, and invented texts, so no new task number was created.

## Who judged and how

Every judgment of true versus wrong was made by hand by the worker session during this run against the raw JSON output of the unmodified baseline binary (`fa16f197e23c`) and the repository files on disk, without using any repair's code rule to classify findings:

- **Pre-repair true-report list:** Every finding judged true on the baseline `fa16f197e23c` run is recorded with its suite, path, line, check/code, report count, and match count (`matches`) in `docs/reports/2026-12-28-baseline-true-reports.tsv` (286 true reports across all five suites). Running `./scripts/count-false-reports.sh` requires that baseline file (a missing list exits with an error) and exits non-zero if either the report count or the `matches` count drops for any baseline true report.
- **Audit of `codeflow/docs-portal/` by real folder:** Every finding under `docs-portal/` (831 total in the baseline run) was inspected against `codeflow/docs-portal/.gitignore` and `git ls-files docs-portal`:
  - 830 of 831 came from untracked generated build outputs listed in `docs-portal/.gitignore` (`docs-portal/src/content/docs/`: 280, `docs-portal/dist/markdown/`: 277, `docs-portal/public/markdown/`: 273). All 830 were judged wrong as generated build copies of `docs/` and `project-management/`.
  - 1 of 831 (`docs-portal/tests/fixtures/policy-reference-prose.md`, `orphans/orphan`) is a git-tracked hand-written file outside the generated folders; it was judged true and remains checked and reported.
- **Strict true-report rule:** No true report is dropped to make counts smaller. Unlinked documents mentioned only in inline code remain true `orphans/orphan` reports (they now name where they are mentioned in code). Links to replaced documents in `codeflow/docs/decision-map.md` whose table rows write the successor id as plain text (`ADR-0006`) without a real link remain true `links/links-to-replaced` reports. All privacy findings on real home paths, non-sample emails, and host/subnet IPs remain true.

### How the true-report count moved from 215 to 286

The first round (`3e6a114`) counted 215 true reports. After outside review tightened the four judgment rules, 69 baseline findings moved from wrong to true and 2 true-fault sentinels were added to the invented corpus:

| Step | Change | Group | Why |
|---|---:|---|---|
| First round (`3e6a114`) | 215 | Baseline true reports | Initial judgment before review |
| CodeFlow inline-code orphans | +59 | `codeflow` `orphans/orphan` | Inline code is not a link; these stay true orphans |
| Lore inline-code orphan | +1 | `lore-repo` `orphans/orphan` (`docs/release.md`) | Cited only in inline code in `TSK-014.md`; stays a true orphan |
| Plain-text successor rows | +8 | `codeflow` `links/links-to-replaced` (`docs/decision-map.md`) | Plain-text successor id without a link is not enough |
| Hand-written portal fixture | +1 | `codeflow` `orphans/orphan` (`docs-portal/tests/fixtures/policy-reference-prose.md`) | Git-tracked hand-written file outside generated portal folders |
| New invented true sentinels | +2 | `invented-true` (`fixtures/false-reports/true-faults/`) | Added inline-code orphan and RFC range with trailing letters (24 to 26) |
| **Second round** | **286** | **All five suites** | **`215 + 59 + 1 + 8 + 1 + 2 = 286`** |

## Fixed corpus and one-command repeat

No private collection and no names from any private collection are used. The fixed corpus has five suites:

1. `lore-docs`: `docs/` in Lore using `docs/lore.yaml` (22 documents at `fa16f197e23c`, 23 with this report).
2. `lore-repo`: git-tracked project docs of Lore (`README.md`, `AGENTS.md`, `docs/`, `project-management/`) checked with `extends: codeflow` excluding `fixtures/**`, `sets/**`, `crates/**`, `integrations/**` (46 documents at baseline, 47 with this report).
3. `invented-clean`: synthetic tricky-but-clean collection under `fixtures/false-reports/clean/` covering all eight checks and all repaired patterns (10 documents before excluding generated portal outputs, 9 after).
4. `invented-true`: synthetic true-fault sentinels under `fixtures/false-reports/true-faults/` covering all eight checks (10 documents, 26 true reports).
5. `codeflow`: CodeFlow at commit `383d0611f0fb34195970cbfe15374d5b56f9ede6`, checked with `extends: codeflow` excluding `crates/**`, `assets/**`, `evals/**` (1,711 documents on disk before excluding generated portal outputs, 1,310 after).

Repeat the full count and pre-repair true-report comparison with one command:

```sh
./scripts/count-false-reports.sh --list-wrong
```

The script invokes `python3 -I`, reads only regular files via `lstat` + `O_NOFOLLOW` (refusing symlinks and pipes), and prints all paths with control characters escaped.

## Baseline vs post-repair counts

Baseline binary: Lore at `fa16f197e23c79f3077e91a96e8b7cc5d7b41e5f` (excluding this report file, which did not exist at baseline). Post-repair binary: branch `feat/false-reports-20261228`.

### Totals by suite

| Suite | Docs (before / after) | Reports (before / after) | True (before / after) | Wrong (before / after) |
|---|---|---|---|---|
| `lore-docs` | 22 / 23 | 0 / 0 | 0 / 0 | 0 / 0 |
| `lore-repo` | 46 / 47 | 23 / 16 | 3 / 3 | 20 / 13 |
| `invented-clean` | 10 / 9 | 7 / 0 | 0 / 0 | 7 / 0 |
| `invented-true` | 10 / 10 | 26 / 26 | 26 / 26 | 0 / 0 |
| `codeflow` | 1711 / 1310 | 1104 / 274 | 257 / 257 | 847 / 17 |
| **Together** | **1799 / 1399** | **1160 / 316** | **286 / 286** | **874 / 30** |

**True-report proof:** `286 / 286` baseline true reports preserved and `288 / 288` matches preserved (`0` missing).

### Totals by check

| Check | Reports before | Wrong before | Reports after | Wrong after | True kept |
|---|---|---|---|---|---|
| `frontmatter` | 1 | 0 | 1 | 0 | 1 / 1 |
| `labels` | 9 | 0 | 9 | 0 | 9 / 9 |
| `links` | 33 | 22 | 28 | 17 | 11 / 11 |
| `orphans` | 529 | 402 | 127 | 0 | 127 / 127 |
| `freshness` | 1 | 0 | 1 | 0 | 1 / 1 |
| `privacy` | 77 | 11 | 66 | 0 | 66 / 66 |
| `files` | 14 | 13 | 14 | 13 | 1 / 1 |
| `style` | 493 | 423 | 70 | 0 | 70 / 70 |
| **Together** | **1160** | **874** | **316** | **30** | **286 / 286** |

## Changes made and true cases preserved

### 1. Exclude only generated `docs-portal/` outputs in `sets/codeflow/lore.yaml` (`afc84cf`, narrowed in `d60d706` and this commit)

- **Named generated folders excluded:** `docs-portal/dist/**`, `docs-portal/.astro/**`, `docs-portal/.portal/generated/**`, `docs-portal/.portal/browser-evidence/**`, `docs-portal/.portal/.workflow-lock-candidate-*/**`, `docs-portal/src/content/docs/**` (written by the portal, which refuses unknown files in it), `docs-portal/public/markdown/**`, and `docs-portal/public/media/**` (matching `docs-portal/.gitignore`).
- **Wrong reports removed:** 832 total (830 in `codeflow` generated portal folders plus 2 in `invented-clean`).
- **True cases that stay:** Hand-written files under `docs-portal/` (such as `docs-portal/README.md`, `docs-portal/.portal/notes.md`, and `docs-portal/tests/fixtures/policy-reference-prose.md`) remain checked and privacy-scanned, alongside all files in `docs/` and `project-management/`.
- **Test:** `crates/lore-cli/tests/layers.rs::codeflow_set_excludes_generated_docs_portal_and_keeps_source_faults`.

### 2. Keep inline-code path mentions as orphans and name them (`33701e2`, revised in `7713167`)

- **Behavior:** A path in inline code does not count as a link. The document stays reported as `orphans/orphan`, and its message names where it is mentioned in code via `say_path` (redacted under `--hide-paths`).
- **True cases that stay:** All 127 true orphans across the five suites remain reported (including all 59 inline-code-mentioned documents in `codeflow`, `docs/release.md` in `lore-repo`, and `code-cited-orphan.md` in `invented-true`).
- **Test:** `crates/lore-cli/tests/types.rs::a_document_mentioned_only_in_inline_code_stays_orphan_and_names_mention`.

### 3. Skip `links-to-replaced` only when the same table row links to the successor itself (`aed2423`, tightened in `9113981` and this commit)

- **Behavior:** Tracks Markdown table-row and non-table uses across inline, wiki, HTML, and reference-style links. Skips `links-to-replaced` only when every use of the link is in a table row that also holds a real non-image resolved link to the successor document itself (images do not count).
- **Wrong reports removed:** 1 in `invented-clean` (where `docs/references/decision-map.md` links both `ADR-0001` and `ADR-0002` in the same row).
- **True cases that stay:** All 8 `links/links-to-replaced` in `codeflow/docs/decision-map.md` (which write `ADR-0006` etc. as plain text without a link), prose links (`check_41_links_to_a_replaced_document`), table rows with only plain-text id, filename, or image embeds of the successor, and reference definitions also used in prose all remain reported.
- **Test:** `crates/lore-cli/tests/links_labels_and_hints.rs::check_41_table_row_linking_successor_is_not_reported_as_replaced`.

### 4. Exempt exact whole-word RFC private-range CIDR block definitions (`d70dc4c`, tightened in `55e7c1f` and this commit)

- **Behavior:** Exempts only the four exact standalone IANA/RFC block names (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `100.64.0.0/10`) in running text when both the character before and the character after are on a short fixed allowlist (start or end of line, whitespace, quotes, apostrophe, backtick, round/square/angle brackets, comma, semicolon, colon, table bar, or a sentence-ending full stop).
- **Wrong reports removed:** 11 total (7 in `lore-repo`: `README.md:966`, `docs/capabilities.md:153`, `project-management/tasks/TSK-003.md:24,53`; plus 4 in `invented-clean`).
- **True cases that stay:** Non-allowlisted neighbors before or after (except the pre-existing IPv4 scanner limit for ASCII alphanumerics, `.`, or `_` directly before an IPv4 address noted under Open points below; verified in `privacy::tests` and `fixtures/false-reports/true-faults/docs/guides/private-leaks.md`), bare network bases without the exact RFC mask, narrower subnets, and all private host IP addresses remain stopping findings.
- **Test:** `crates/lore-core/src/privacy.rs::tests::rfc_specification_cidr_blocks_are_exempt_while_hosts_and_subnets_still_stop`.

## Remaining wrong reports (30)

Every wrong report remaining after the repairs is named below. None was suppressed in code because doing so would hide true faults or override repository-specific settings.

### Quoted link excerpts in CodeFlow (`links/broken-link`, 17)

- `docs/verification/tsk-129-duty-map.md`: lines 215, 222, 302, 341, 541, 554, 567, 713, 756, 779, 797, 807, 824, 831 (`>` blockquotes copying relative skill links verbatim from skill files in another folder).
- `docs/verification/tsk-131-duty-map.md`: lines 53, 56 (quoted sentences inside Markdown table cells citing relative skill links).
- `docs/verification/tsk-150-byte-cut-audit.md`: line 273 (audit table row quoting a skill link from an archived commit).

### Set-only folder mismatch in Lore (`files/wrong-folder`, 13)

When `lore-repo` is checked with bare `extends: codeflow` instead of `docs/lore.yaml` (which adds `also_in: [cases]` for `reference`), the 13 files under `docs/cases/` report `files/wrong-folder` (`adopt.md`, `check.md`, `due.md`, `every-command.md`, `find.md`, `index.md`, `init.md`, `move.md`, `new.md`, `privacy.md`, `put.md`, `replace.md`, `set.md`). Checking `docs/` with `docs/lore.yaml` produces 0 reports.

## Open points (not in this version)

- **A privacy check that also covers left-out folders:** Lore's `exclude` list leaves paths out of both checks and `lore privacy`, as stated in `README.md`. Adding a mode or rule so privacy checks also scan left-out folders is not in this version.
- **ASCII letter or underscore glued directly before a private IP or range name in prose:** In `crates/lore-core/src/privacy.rs`, `scan_private_ips` skips any IPv4 literal preceded by an ASCII alphanumeric character, `.`, or `_` via `is_ip_left_neighbor` before checking `is_rfc_spec_cidr`. `main` (`e0a6ff7c0593`, `crates/lore-core/src/privacy.rs:1148,1176-1178`) already skips that form as well, so it is older than this branch and no report is lost by it.

## Test-suite ceiling

`crates/lore-cli/tests/false_reports.rs` enforces both bounds on every test run:

- Per-check ceiling of 0 wrong reports on `lore/docs` and `fixtures/false-reports/clean` (any increase fails the suite).
- All 26 true-report sentinels across all 8 checks (including an RFC range with trailing letters, `code-cited-orphan.md` naming `README.md`, and `links-to-replaced` counting plain-text successor table rows) must remain reported on `fixtures/false-reports/true-faults`.
