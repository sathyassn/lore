# Crates

The Rust workspace for Lore lives here:

- `lore-core`: reads a collection, checks it, answers questions and makes the text
  of the index. It never writes.
- `lore-edit`: the only crate that creates, changes or removes files.
- `lore-cli`: the binary `lore`, with one file for each command.

[`docs/architecture.md`](../docs/architecture.md) names the files of each crate.
`crates/lore-cli/tests/standalone.rs` keeps every crate free of other
projects' crates and holds the reviewed dependency list (ADR-0003).
