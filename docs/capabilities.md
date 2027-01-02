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

## CAP-001: Check of a collection

```yaml
id: CAP-001
name: Check of a collection
area: core
status: building
verified_by:
  - crates/lore-cli/tests/types.rs::check_1_the_three_sets_pass_their_own_check
  - crates/lore-cli/tests/types.rs::check_2_a_missing_label_stops_with_file_and_line
  - crates/lore-cli/tests/links.rs::check_35_exactly_the_broken_link_of_every_kind
  - crates/lore-cli/tests/layers.rs::the_nearer_layer_wins_for_each_key
  - crates/lore-cli/tests/layers.rs::g19_and_find_12_a_record_is_read_and_never_judged
  - crates/lore-cli/tests/addresses.rs::check_13_a_mapped_address_leads_to_its_file
  - crates/lore-cli/tests/changed.rs::check_45_every_document_that_links_to_a_deleted_one
  - crates/lore-cli/tests/privacy.rs::check_4_and_privacy_7_private_data_stops_whatever_is_enforced
  - crates/lore-cli/tests/every_command.rs::g22_check_reports_one_fault_with_the_call
  - crates/lore-cli/tests/cli.rs::exit_codes_follow_findings
  - crates/lore-cli/tests/golden.rs::frontmatter_golden
  - crates/lore-cli/tests/golden.rs::provenance_golden
  - crates/lore-cli/tests/golden.rs::freshness_golden
  - crates/lore-cli/tests/golden.rs::links_golden
  - crates/lore-cli/tests/golden.rs::orphans_golden
  - crates/lore-cli/tests/journey.rs::check_fix_recheck_journey
  - crates/lore-cli/tests/edge_cases.rs::a_check_writes_nothing
  - crates/lore-cli/tests/fix.rs::check_6_one_candidate_is_shown_and_written_only_if_it_is_accepted
  - crates/lore-cli/tests/style.rs::check_36_each_fault_of_style_is_listed_on_one_line
  - crates/lore-cli/tests/style.rs::check_37_a_missing_section_is_listed
  - crates/lore-cli/tests/determinism_and_speed.rs::reports_are_byte_identical_across_runs
  - crates/lore-cli/tests/exchanged_folder.rs::documents_are_read_from_the_folder_itself
  - crates/lore-cli/tests/standalone.rs::sources_have_no_write_network_or_process_calls
epics: []
adrs: [ADR-0003]
```

`lore check` reads the Markdown documents of a folder with a `lore.yaml` and
checks their labels, links, review dates, names and folders, and private data. It
tells faults, which stop, from hints, which are only listed, as text or as
`lore-report/v2` JSON. `--changed` checks only the files that a hook names, and
the documents whose links a deleted file broke. `--style`, or a setting, also lists
what is wrong with headings, code blocks and the sections of a type. The same files and the same day
give the same bytes. It makes no network or model calls. `--fix` names the files that
a broken link may mean, and changes a link only with `--write` and if the call names
its place and its target. Without that, a check writes no files. Begun by TSK-001.
How often its reports were true on four repositories is counted in
[the count of reports](count-of-reports.md).

## CAP-002: Deterministic index and manifest generation

```yaml
id: CAP-002
name: Deterministic index and manifest generation
area: core
status: building
verified_by:
  - crates/lore-core/src/index.rs::tests::markdown_renders_empty_and_escaped_tables
  - crates/lore-core/src/index.rs::tests::manifest_json_is_canonical_and_sorted
  - crates/lore-core/src/index.rs::tests::a_drift_report_says_what_is_wrong_with_each_file
  - crates/lore-core/src/index_form.rs::tests::every_rendered_index_is_recognised
  - crates/lore-cli/tests/index_cases.rs::index_1_a_run_writes_index_md_and_only_when_something_changed
  - crates/lore-cli/tests/index_cases.rs::index_4_faults_do_not_stop_the_index_and_what_was_not_read_is_named
  - crates/lore-cli/tests/index_cases.rs::index_5_a_note_and_its_files_stand_in_one_row
  - crates/lore-cli/tests/index_cases.rs::index_14_the_manifest_has_tags_files_and_what_is_not_labelled
  - crates/lore-edit/src/outputs.rs::tests::the_way_back_keeps_a_save_made_into_the_new_output
  - crates/lore-core/src/markdown.rs::tests::extracts_first_non_empty_h1_as_title
  - crates/lore-cli/tests/index.rs::stdout_modes_render_markdown_and_manifest_without_writing
  - crates/lore-cli/tests/index.rs::output_directory_and_single_file_modes_and_drift_check
  - crates/lore-cli/tests/index.rs::in_tree_output_is_self_excluded_and_idempotent
  - crates/lore-cli/tests/index.rs::an_ordinary_file_outside_the_tree_is_never_overwritten
  - crates/lore-cli/tests/generated_in_tree.rs::an_index_in_the_tree_passes_every_later_check
  - crates/lore-cli/tests/index.rs::an_invalid_tree_gets_its_index_and_every_fault_is_named
  - crates/lore-cli/tests/index.rs::index_generate_drift_regenerate_journey
  - crates/lore-cli/tests/index.rs::documents_without_labels_stand_in_the_last_part
  - crates/lore-cli/tests/every_command.rs::g22_index_writes_nothing_and_leaves_the_old_index
  - crates/lore-cli/tests/index.rs::index_on_two_thousand_clean_documents_is_deterministic_and_fast
  - crates/lore-cli/tests/standalone.rs::sources_have_no_write_network_or_process_calls
epics: []
adrs: [ADR-0003]
```

`lore index` lists the documents of a collection in `index.md` and, if asked, in a
`lore-manifest/v2` JSON manifest. A note and its files stand in one row; replaced
documents, what is not labelled yet and what could not be read have parts of their
own. Faults do not stop it; an unfinished run does. It exits 0 when everything was
read and 2 when something was not. It replaces only an empty file or one that Lore
made and nobody changed, refuses an existing output larger than 64 MiB without
reading it whole, and `--check` says without writing whether the files fit
the documents: if not, it exits 1. A generated index or manifest inside the
collection is not a document for `lore index` or `lore check`. Built by TSK-002,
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
  - crates/lore-core/src/privacy.rs::tests::json_and_text_reports_are_canonical_and_hide_paths_when_asked
  - crates/lore-core/src/privacy.rs::tests::privacy_11_private_values_in_names_are_found_with_their_kind
  - crates/lore-cli/tests/privacy.rs::privacy_help_and_bad_arguments
  - crates/lore-cli/tests/privacy.rs::detects_all_categories_and_never_echoes_raw_secrets
  - crates/lore-cli/tests/privacy.rs::allowlists_in_cli_and_config_suppress_expected_matches
  - crates/lore-cli/tests/privacy.rs::works_with_and_without_settings_and_respects_scope
  - crates/lore-cli/tests/privacy.rs::check_and_privacy_never_disagree
  - crates/lore-cli/tests/privacy.rs::symlink_safety_non_utf8_and_oversized_files
  - crates/lore-cli/tests/exchanged_folder.rs::private_data_is_searched_in_the_folder_itself
  - crates/lore-cli/tests/privacy.rs::privacy_scan_fix_rescan_journey
  - crates/lore-cli/tests/privacy.rs::privacy_on_two_thousand_clean_documents_is_deterministic_and_fast
  - crates/lore-cli/tests/standalone.rs::sources_have_no_write_network_or_process_calls
epics: []
adrs: [ADR-0003]
```

`lore privacy` searches the Markdown documents of a folder, and their names, for
private data: Tailscale `*.ts.net` hosts, addresses in `100.64.0.0/10` and the
private IPv4 ranges, home paths, common tokens, the first line of a private key,
and email addresses. `lore.yaml` and options allow single values, files or kinds.
It prints text or `lore-privacy/v2` JSON, and never a value that it found. `lore
check` runs the same search and stops on each finding. It works with or without
settings, writes no files, follows no symbolic links and makes no network calls.
Begun by TSK-003.

## CAP-004: Questions by label and by words

```yaml
id: CAP-004
name: Questions by label and by words
area: core
status: building
verified_by:
  - crates/lore-cli/tests/find.rs::find_14_affairs_1
  - crates/lore-cli/tests/find.rs::find_2_words_best_match_first
  - crates/lore-cli/tests/find.rs::find_10_g4_and_g5_a_document_that_could_not_be_read
  - crates/lore-cli/tests/find.rs::find_13_what_has_ended_is_named_apart
  - crates/lore-cli/tests/find.rs::g29_json_holds_what_the_text_says
  - crates/lore-cli/tests/find.rs::two_thousand_documents_in_under_two_seconds_and_the_same_bytes_twice
epics: []
adrs: [ADR-0003]
```

`lore find` lists the documents of a collection that fit a question by label, by
date or by words, best match first when words are asked. It says how many match,
and names what it left out or could not read. It writes no files and makes no
network or model calls.

## CAP-005: What comes due

```yaml
id: CAP-005
name: What comes due
area: core
status: building
verified_by:
  - crates/lore-cli/tests/due.rs::the_examples_for_personal_affairs_on_24_december
  - crates/lore-cli/tests/due.rs::due_3_what_is_overdue_stands_at_the_top
  - crates/lore-cli/tests/due.rs::due_8_g4_g5_and_g16_a_date_that_does_not_exist_is_named
  - crates/lore-cli/tests/due.rs::due_11_the_settings_say_which_labels_count
  - crates/lore-cli/tests/due.rs::g29_json_holds_what_the_text_says
epics: []
adrs: [ADR-0003]
```

`lore due` lists the dates in the labels of a collection that come due in the time
asked, the nearest first, and what is overdue before them. The settings say for
each type which labels count. It writes no files and makes no network or model
calls.

## CAP-006: Change single labels

```yaml
id: CAP-006
name: Change single labels
area: core
status: building
verified_by:
  - crates/lore-cli/tests/set.rs::two_labels_change_and_nothing_else
  - crates/lore-cli/tests/set.rs::mixed_line_ends_stay
  - crates/lore-cli/tests/set.rs::one_faulty_document_stops_all_of_them
  - crates/lore-cli/tests/set.rs::a_saved_preview_is_written_exactly_or_not_at_all
  - crates/lore-cli/tests/set.rs::a_private_value_can_be_removed_without_being_printed
  - crates/lore-cli/tests/set.rs::records_of_codeflow_are_not_written
  - crates/lore-cli/tests/set.rs::only_a_file_named_as_a_record_of_codeflow_is_one
  - crates/lore-edit/src/write.rs::tests::a_text_saved_at_any_moment_is_there_afterwards
epics: []
adrs: [ADR-0003]
```

`lore set` changes, adds, removes and renames single labels in one or many
documents and keeps every other byte. It shows the change first and writes it only
with `--write`. A value that `lore check` would stop at is refused. A text that
another program saves meanwhile is kept and named.

## CAP-007: Start a collection and its documents

```yaml
id: CAP-007
name: Start a collection and its documents
area: core
status: building
verified_by:
  - crates/lore-cli/tests/init.rs::init_1_and_g1_the_preview_shows_every_file_and_writes_none
  - crates/lore-cli/tests/init.rs::init_7_folders_and_files_that_exist_are_kept
  - crates/lore-cli/tests/init_stopped.rs::init_14_and_g25_a_stop_after_any_single_write_is_finished
  - crates/lore-cli/tests/init.rs::init_14_a_collection_that_was_moved_can_be_finished
  - crates/lore-cli/tests/new.rs::new_1_and_g1_a_document_with_its_labels
  - crates/lore-cli/tests/new.rs::new_3_and_g3_an_existing_name_is_refused
  - crates/lore-cli/tests/new.rs::from_an_empty_folder_to_a_document_that_only_needs_its_labels
epics: []
adrs: [ADR-0003]
```

`lore init` makes a folder a collection: settings from a ready set, the folders of
its types, one line in `AGENTS.md` and a skill for Claude and Codex. If it stops in
the middle, the same call finishes it, or `lore init --moved` after the whole folder
was moved. `lore new` makes a document with the labels
that its type needs. Both show what they would write, write it only with `--write`,
and never replace a file.

## CAP-008: Move a document with its links

```yaml
id: CAP-008
name: Move a document with its links
area: core
status: building
verified_by:
  - crates/lore-cli/tests/relocate.rs::move_1_a_document_with_its_files_and_every_label
  - crates/lore-cli/tests/relocate.rs::move_2_every_kind_of_link_to_the_document_and_out_of_it
  - crates/lore-cli/tests/relocate.rs::move_16_links_in_files_that_lore_may_not_write
  - crates/lore-cli/tests/relocate.rs::move_8_a_killed_run_is_finished_by_the_same_call
  - crates/lore-edit/src/relocate.rs::tests::move_8_and_g25_a_stop_at_every_step_is_finished
epics: []
adrs: [ADR-0003]
```

`lore move` moves or renames one document with the files of its note, and corrects the
links to it and out of it. Links that Lore may not change stop it, unless the call says
`--leave-broken`. A file that another note needs always stops it. If the run stops in
the middle, the same call finishes it.

## CAP-009: Take over an existing folder

```yaml
id: CAP-009
name: Take over an existing folder
area: core
status: building
verified_by:
  - crates/lore-cli/tests/adopt.rs::adopt_1_and_g1_the_first_run_only_shows_folder_by_folder
  - crates/lore-cli/tests/adopt.rs::adopt_2_a_folder_with_several_types_is_never_labelled_as_a_whole
  - crates/lore-cli/tests/adopt.rs::adopt_13_only_missing_labels_are_added_at_the_end
  - crates/lore-cli/tests/adopt.rs::a_collection_of_247_documents_stays_readable_and_quick
  - crates/lore-edit/src/adopt.rs::tests::adopt_6_g6_and_g8_a_step_that_fails_loses_no_text_and_the_same_call_goes_on
epics: []
adrs: [ADR-0003]
```

`lore adopt` shows folder by folder what a folder holds and which type it proposes. With
`--write` it adds the missing labels `type`, `title` and `date` and writes a note for each
file that needs one, where the type is sure or the call names it. No line that is there
changes and nothing is moved. A second run changes nothing.

## CAP-010: File a paper and name a successor

```yaml
id: CAP-010
name: File a paper and name a successor
area: core
status: building
verified_by:
  - crates/lore-cli/tests/put.rs::put_1_and_g1_a_scan_gets_its_place_and_its_note
  - crates/lore-cli/tests/put.rs::put_8_and_g17_a_paper_from_outside_leaves_its_old_place
  - crates/lore-edit/src/put.rs::tests::put_14_g2_g20_and_g25_a_stop_at_every_step_is_finished
  - crates/lore-edit/src/put.rs::tests::put_16_and_g6_a_new_scan_saved_during_the_run_is_kept
  - crates/lore-cli/tests/replace.rs::replace_1_14_and_g1_a_new_paper_takes_the_place_of_an_old_one
  - crates/lore-cli/tests/replace.rs::replace_13_a_circle_is_refused
  - crates/lore-edit/src/put.rs::tests::replace_12_g2_g20_and_g25_a_stop_at_every_step_is_finished
epics: []
adrs: [ADR-0003]
```

`lore put` files a paper: the file moves to the folder of its type and gets a note with
its labels. `lore replace` lets a new document take the place of an old one, which stays
and names its successor. A paper can be the only copy there is, so its old file goes last,
after the new one was read again and written through to the disk, and only if it is still
the file that was copied. Files larger than 64 MiB are refused with their name, size,
and the limit without writing anything. If a run stops in the middle, the same call
finishes it.
