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
`lore-core` and maps the result to exit codes `0` (clean), `1` (findings) and
`2` (bad input or config). `lore-core` walks the tree without following
symbolic links, reads only the files a configured type puts in scope, runs the
five checks (frontmatter, provenance, freshness, links, orphans) and renders
the `lore-report/v1` JSON report or a text summary. It holds no state between
runs, writes no files, opens no network connection and starts no process;
tests in `crates/lore-cli/tests/standalone.rs` enforce this and the
dependency set.

## Areas

<!-- One subsection per entry in project.toml areas[]. For each: its
     responsibility in one sentence, key paths/modules, and the ADRs that
     shaped it. -->

### core

Checks a documentation tree and reports problems deterministically.

- `crates/lore-core/src/config.rs`: `lore.json` parsing and validation.
- `crates/lore-core/src/walk.rs`: the sorted, read-only tree walk.
- `crates/lore-core/src/frontmatter.rs` and `markdown.rs`: frontmatter fields,
  links and GitHub heading anchors.
- `crates/lore-core/src/lib.rs`: link resolution and the five checks.
- `crates/lore-core/src/report.rs`: findings, path redaction and the report.
- `crates/lore-cli/src/main.rs`: the `lore check` command.

Shaped by ADR-0003.
