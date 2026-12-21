# Lore

Lore (`docorg`) checks the written record across repositories, bot homes and vaults:
Markdown and YAML hygiene, provenance, freshness, the link and orphan graph,
generated indexes, a privacy scanner and structured local search.

Lore is a standalone, lowest-layer tool. It depends on no other project: never on
CodeFlow, Agent Fleet, the Workstation Kit or cf-acct. Other tools call Lore, never
the reverse. Its core is deterministic and makes no model calls.

## Status

Bootstrap only. Nothing is built yet.

## First slice: `docorg check`

Reads a declared tree, writes no files, and gives a deterministic report.

- Config: `docorg.json` at the tree root (`types`, `required`, `entry_points`,
  `exempt_status`); `--as-of <YYYY-MM-DD>` is required in CI.
- Checks: frontmatter, provenance, freshness, links and orphans.
- Output: canonical `docorg-report/v1` JSON, a short text summary, and exit `0`
  clean, `1` findings, `2` bad input or config. Paths are redacted.

## Layout

- `crates/`: the Rust workspace crates (planned: `docorg-core`, `docorg-cli`).
- `schemas/`: vendored schema snapshots, each with its SHA-256 recorded.
- `fixtures/`: synthetic test fixtures only.

## License

Apache-2.0. See `LICENSE`.
