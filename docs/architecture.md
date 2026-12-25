# lore: architecture

<!-- HOW layer. Updated only inside the ship flow, in the same PR as the code,
     when an ADR declares architecture impact. Link to decisions by ADR id,
     never duplicate their content here.
     When an area outgrows this file, graduate it to docs/architecture/<area>.md
     and leave a one-line pointer behind. -->

## Overview

<!-- One or two paragraphs: the major components and how they relate.
     What runs where, what owns what state, what talks to what. -->

Lore is one command-line binary, `lore`, built from a Rust workspace of two
crates (ADR-0003). `lore-cli` parses arguments, loads `lore.json`, calls
`lore-core` and maps the result to exit codes `0` (clean or up to date), `1`
(findings or drift) and `2` (bad input, config or output error). `lore-core`
walks the tree without following symbolic links and reads only the files a
configured type puts in scope; `lore privacy` without a config reads every
`*.md` and `*.markdown` file instead. `lore-core` runs the five checks
(frontmatter, provenance, freshness, links, orphans), renders the
`lore-report/v1` JSON report or a text summary, builds deterministic Markdown
indexes, `lore-manifest/v1` JSON manifests and read-only drift reports, and
runs the read-only `lore privacy` scanner producing redacted `lore-privacy/v1`
JSON or text reports. It treats an index or manifest that an earlier run wrote
into the tree as generated, not as a document. `lore-core`
holds no state between runs, writes no files, opens no network connection and
starts no process; only `lore-cli`'s `lore index --output`/`--manifest` path
writes generated output files, and `crates/lore-cli/tests/standalone.rs`
enforces these boundaries and the dependency set.

`document-types/` holds three ready sets of document types as plain files:
settings in YAML, pages, made-up example documents, and questions with their
answers. No crate reads this folder. The settings are separate from `lore.json`,
which refuses keys it does not know, because it is not decided whether Lore or
another program will use them. The reasons are in
[`document-types/README.md`](../document-types/README.md#what-was-decided-and-why).

## Areas

<!-- One subsection per entry in project.toml areas[]. For each: its
     responsibility in one sentence, key paths/modules, and the ADRs that
     shaped it. -->

### core

Checks a documentation tree, reports problems, generates deterministic
indexes and manifests, and scans for privacy and secret leaks.

- `crates/lore-core/src/config.rs`: `lore.json` parsing and validation (including optional `privacy` allowlists).
- `crates/lore-core/src/walk.rs`: the sorted, read-only tree walk.
- `crates/lore-core/src/frontmatter.rs` and `markdown.rs`: frontmatter fields,
  first H1 titles, links and GitHub heading anchors.
- `crates/lore-core/src/lib.rs`: shared analysis, link resolution and the five checks.
- `crates/lore-core/src/report.rs`: findings, path redaction and `lore-report/v1`.
- `crates/lore-core/src/index.rs`: Markdown index, `lore-manifest/v1` and drift checks.
- `crates/lore-core/src/privacy.rs`: read-only privacy and secret scanner and `lore-privacy/v1`.
- `crates/lore-cli/src/main.rs`: the `lore check`, `lore index` and `lore privacy` commands.
- `crates/lore-cli/src/outputs.rs`: writes the files of `lore index`; no other code changes a file.

Shaped by ADR-0003.
