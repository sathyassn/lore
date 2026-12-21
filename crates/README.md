# Crates

The Rust workspace for Lore lives here:

- `lore-core`: config, tree walk, the five checks and the canonical report.
- `lore-cli`: the `lore check` command (binary `lore`).

`crates/lore-cli/tests/standalone.rs` keeps every crate free of other
projects' crates and holds the reviewed dependency list (ADR-0003).
