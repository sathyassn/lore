# lore: capabilities

<!-- WHAT layer: the registry of what the system does. The agent's index:
     consult it before building anything ("does this exist? what does it
     touch?"). Updated in the same PR that ships the work. `codeflow validate
     --docs` checks record shape, shipped-entry evidence, and links among the
     capability/epic/ADR layers that are present; same-PR completeness remains
     a workflow and review responsibility.

     One entry per user-meaningful capability. Statuses:
     planned → building → shipped → deprecated (deprecate, never delete).
     At ~15 entries, graduate to docs/capabilities/CAP-*.md with this file as
     the index.

     Entry format: a heading, a yaml block with exactly these fields, and one
     paragraph of prose:

     ## CAP-001: <name>

     ```yaml
     id: CAP-001
     name: <name>
     area: <area from project.toml areas[]>
     status: planned          # planned | building | shipped | deprecated
     verified_by: []          # named tests or evidence; required when shipped
     epics: []                # EPC-### that built or changed it
     adrs: []                 # ADR ids that shaped it
     ```

     One paragraph: what the capability does, from the outside.
-->

## CAP-001: Read-only tree check

```yaml
id: CAP-001
name: Read-only tree check
area: core
status: building
verified_by:
  - crates/lore-cli/tests/cli.rs::exit_codes_follow_findings
  - crates/lore-cli/tests/golden.rs::frontmatter_golden
  - crates/lore-cli/tests/golden.rs::provenance_golden
  - crates/lore-cli/tests/golden.rs::freshness_golden
  - crates/lore-cli/tests/golden.rs::links_golden
  - crates/lore-cli/tests/golden.rs::orphans_golden
  - crates/lore-cli/tests/journey.rs::check_fix_recheck_journey
  - crates/lore-cli/tests/edge_cases.rs::a_check_writes_nothing
  - crates/lore-cli/tests/determinism_and_speed.rs::reports_are_byte_identical_across_runs
  - crates/lore-cli/tests/standalone.rs::sources_have_no_write_network_or_process_calls
epics: []
adrs: [ADR-0003]
```

`lore check` reads a declared Markdown tree and reports frontmatter,
provenance, freshness, link and orphan problems as a deterministic
`lore-report/v1` JSON report or a short text summary, with paths redacted by
default. It writes no files and makes no network or model calls. Built by
TSK-001.

## CAP-002: Deterministic index and manifest generation

```yaml
id: CAP-002
name: Deterministic index and manifest generation
area: core
status: building
verified_by:
  - crates/lore-core/src/index.rs::tests::markdown_renders_empty_and_escaped_tables
  - crates/lore-core/src/index.rs::tests::manifest_json_is_canonical_and_sorted
  - crates/lore-core/src/index.rs::tests::drift_report_redacts_paths_by_default_and_reveals_when_requested
  - crates/lore-core/src/markdown.rs::tests::extracts_first_non_empty_h1_as_title
  - crates/lore-cli/tests/index.rs::stdout_modes_render_markdown_and_manifest_without_writing
  - crates/lore-cli/tests/index.rs::output_directory_and_single_file_modes_and_drift_check
  - crates/lore-cli/tests/index.rs::in_tree_output_is_self_excluded_and_idempotent
  - crates/lore-cli/tests/index.rs::an_ordinary_file_outside_the_tree_is_never_overwritten
  - crates/lore-cli/tests/generated_in_tree.rs::an_index_in_the_tree_passes_every_later_check
  - crates/lore-cli/tests/index.rs::invalid_tree_is_rejected_and_writes_nothing
  - crates/lore-cli/tests/index.rs::index_generate_drift_regenerate_journey
  - crates/lore-cli/tests/index.rs::index_on_two_thousand_clean_documents_is_deterministic_and_fast
  - crates/lore-cli/tests/standalone.rs::sources_have_no_write_network_or_process_calls
epics: []
adrs: [ADR-0003]
```

`lore index` validates a declared Markdown tree using the Slice 1 frontmatter,
provenance, freshness, link and orphan checks and produces a deterministic
Markdown documentation index and `lore-manifest/v1` JSON manifest. It supports
stdout rendering, explicit `--output` and `--manifest` writes that replace only
an empty or generated file, and read-only `--check` drift detection that exits 1
when generated files are missing or stale. A generated index or manifest inside
the tree is not a document for `lore index` or `lore check`. Built by TSK-002,
repaired by TSK-004 and TSK-005.

## CAP-003: Read-only privacy and secret scanner

```yaml
id: CAP-003
name: Read-only privacy and secret scanner
area: core
status: building
verified_by:
  - crates/lore-core/src/privacy.rs::tests::detects_tailscale_cgnat_and_rfc1918_and_skips_public_or_doc_ips
  - crates/lore-core/src/privacy.rs::tests::ip_allowlist_supports_exact_glob_and_cidr
  - crates/lore-core/src/privacy.rs::tests::detects_local_home_paths_and_ignores_placeholders_and_urls
  - crates/lore-core/src/privacy.rs::tests::detects_secrets_and_redacts_all_secret_payloads
  - crates/lore-core/src/privacy.rs::tests::detects_emails_with_allowlist_and_skips_assets
  - crates/lore-core/src/privacy.rs::tests::json_and_text_reports_are_canonical_and_redact_paths_by_default
  - crates/lore-cli/tests/privacy.rs::privacy_help_and_bad_arguments
  - crates/lore-cli/tests/privacy.rs::detects_all_categories_and_never_echoes_raw_secrets
  - crates/lore-cli/tests/privacy.rs::allowlists_in_cli_and_config_suppress_expected_matches
  - crates/lore-cli/tests/privacy.rs::works_with_and_without_lore_json_and_respects_scope
  - crates/lore-cli/tests/privacy.rs::symlink_safety_non_utf8_and_oversized_files
  - crates/lore-cli/tests/privacy.rs::privacy_scan_fix_rescan_journey
  - crates/lore-cli/tests/privacy.rs::privacy_on_two_thousand_clean_documents_is_deterministic_and_fast
  - crates/lore-cli/tests/standalone.rs::sources_have_no_write_network_or_process_calls
epics: []
adrs: [ADR-0003]
```

`lore privacy` scans repository Markdown files without writing to disk or
following symbolic links, detecting Tailscale `*.ts.net` hosts, CGNAT
`100.64.0.0/10` and RFC 1918 IPv4 literals, local workstation home paths,
common secret tokens and private key headers, and email addresses. It supports
CLI and `lore.json` allowlists and emits a deterministic text summary or
`lore-privacy/v1` JSON report that redacts file paths by default and always
redacts matched sensitive snippets. Built by TSK-003.
