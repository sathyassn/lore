---
id: ADR-0003
uid: 8393bddd-94a1-4f87-b8b0-d6142068bb11
title: Rust workspace and parser dependencies for lore check
date: 2026-12-21
status: accepted
superseded_by: null
architecture_impact: fills the overview and the core area in architecture.md with the two crates and their boundary
---

# ADR-0003: Rust workspace and parser dependencies for lore check

## Context

Slice 1 (TSK-001) builds `lore check`, a read-only, deterministic check of a
Markdown tree. ADR-0001 left the stack unset. The check has to parse YAML
frontmatter (and catch duplicate keys), CommonMark with reference links and
wikilinks, and JSON config, and it has to hash paths for redaction. Lore must
depend on no other project (never CodeFlow, Agent Fleet, the Workstation Kit,
cf-acct or agent-ops) and must make no network or model calls.

## Decision

Lore is a Rust workspace with two crates: `lore-core` (config, tree walk, the
checks and the report) and `lore-cli` (the `lore` binary, argument parsing and
exit codes). ADR-0004 replaces this count of two with three: the crate
`lore-edit` is the only one that creates, changes or removes files. `lore-core` takes four direct dependencies, chosen because each
replaces a parser that is easy to get subtly wrong: `pulldown-cmark` 0.13
(CommonMark, reference definitions, wikilinks, source offsets),
`yaml-rust2` 0.13 (its event parser reports duplicate keys and line numbers),
`serde_json` 1 (config input and canonical, key-sorted report output) and
`sha2` 0.11 (path redaction). Globs and dates are small enough to write in
the crate. `Cargo.lock` is committed, and the test
`dependency_set_is_the_reviewed_one` lists every locked package. A new
dependency fails this test, and with it the full gate, until it is reviewed.
The build itself does not check the list.

## Consequences

- The tool builds to one binary with no runtime services. The build does not
  ask for static linking, so the binary may use libraries of the system.
- Every locked package is pure Rust; none performs I/O on its own.
- Glob syntax is lore's own documented subset, not gitignore or globset.
- A dependency change now means editing the allowlist test and this record's
  successor ADR, which is deliberate friction.
- ADR-0001 should be marked `superseded_by: ADR-0003` once this record is
  accepted.

## Architecture impact

`docs/architecture.md` gains its overview and the `core` area: the two
crates, the read-only boundary and the dependency rule.
