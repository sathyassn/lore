# Crates

The Rust workspace for Lore lives here:

- `lore-core`: config, tree walk, the five checks, `lore-report/v1`, Markdown index, `lore-manifest/v1` and drift checks.
- `lore-cli`: the `lore check` and `lore index` commands (binary `lore`).

`crates/lore-cli/tests/standalone.rs` keeps every crate free of other
projects' crates and holds the reviewed dependency list (ADR-0003).
