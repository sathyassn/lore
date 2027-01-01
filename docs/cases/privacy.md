---
type: reference
title: Cases of lore privacy
date: 2026-12-24
status: stable
---

# Cases of lore privacy

`lore privacy` searches Markdown documents for private data.

- **State:** built.
- **Cases:** 12, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| privacy-1 | Nothing found | Exit 0. Says what was read and what was not. | `14 documents read, 0 findings. Not read: 6 files that are not Markdown.` | crates/lore-cli/tests/privacy.rs::privacy_1_and_5_nothing_found_says_what_was_not_read |
| privacy-2 | A key or token in a document | Exit 1. File, line and kind. The value itself is never printed. The next step follows, as with every finding. It names the settings file that the call reads, also one given with --config. Without settings it says to create lore.yaml with at least one type in the searched folder and to add the exception there. | `stops   guides/deploy.md:41: secret (github-token), value hidden. Remove it, or allow it under privacy in lore.yaml.` | crates/lore-cli/tests/privacy.rs::privacy_2_the_next_step_names_the_settings_in_use, crates/lore-cli/tests/privacy.rs::privacy_2_3_and_8_a_finding_names_file_line_and_kind, crates/lore-cli/tests/privacy.rs::detects_all_categories_and_never_echoes_raw_secrets, crates/lore-core/src/privacy.rs::tests::detects_all_six_github_token_kinds |
| privacy-3 | An address, a home path or a private network address | Reported by kind. In the two personal sets the kinds address and home path are off. Spelled-out home placeholders that cannot be an account (such as `/home/<user>`), full placeholders or `[bot]` addresses at `users.noreply.github.com`, documentation IP ranges (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24, 2001:db8::/32), and `example.com` and its like do not stop and are listed in `lore privacy --help`. Real account home paths, real `users.noreply.github.com` addresses (also in file names), and private RFC 1918 addresses stay a finding. | `stops   guides/setup.md:12: path (linux-home-path). Remove it, or allow it under privacy in lore.yaml.` | crates/lore-cli/tests/privacy.rs::privacy_2_3_and_8_a_finding_names_file_line_and_kind, crates/lore-cli/tests/privacy.rs::privacy_3_the_personal_sets_do_not_look_for_addresses_and_home_paths, crates/lore-cli/tests/privacy.rs::privacy_3_common_sample_values_do_not_stop_and_help_lists_them, crates/lore-cli/tests/privacy.rs::privacy_3_github_noreply_exempts_only_placeholders_and_bots_and_masks_real_names |
| privacy-4 | A report that is not a fault | Allowed by one line in lore.yaml that names file and kind. No mark inside the document. | `privacy: allow: [{file: guides/setup.md, kind: email-address}]` | crates/lore-cli/tests/privacy.rs::privacy_4_one_line_allows_one_kind_in_one_file |
| privacy-5 | PDFs, pictures and other files | Not read, and the count is said every time. Silence would look like a clean result. | `Not read: 6 files that are not Markdown.` | crates/lore-cli/tests/privacy.rs::privacy_1_and_5_nothing_found_says_what_was_not_read |
| privacy-6 | A file that is not UTF-8 or too large | Reported, not searched. Exit 2, as with privacy-12. | `unread  notes/old-letter.md: not UTF-8. Save it as UTF-8.` | crates/lore-cli/tests/privacy.rs::privacy_6_a_file_that_cannot_be_searched_is_named, crates/lore-cli/tests/privacy.rs::symlink_safety_non_utf8_and_oversized_files |
| privacy-7 | A taken-over folder | Private data stops from the first day, also with enforce: list. Old findings are shown by adopt in its first step. | `stops   docs/plan/servers.md:7: network (rfc1918-ip). Remove it, or allow it under privacy in lore.yaml.` | crates/lore-cli/tests/privacy.rs::check_4_and_privacy_7_private_data_stops_whatever_is_enforced, crates/lore-cli/tests/privacy.rs::check_changed_stops_on_private_data_in_the_named_files |
| privacy-8 | Older versions in the Git history | Not searched. | `Only the files as they are now were read. Older versions in Git were not searched.` | crates/lore-cli/tests/privacy.rs::privacy_2_3_and_8_a_finding_names_file_line_and_kind |
| privacy-9 | No lore.yaml | Works without settings: every Markdown file below the folder is read. | `9 documents read (no lore.yaml), 0 findings. Not read: 0 files that are not Markdown.` | crates/lore-cli/tests/privacy.rs::privacy_9_without_settings_every_document_is_read |
| privacy-10 | allow_emails, allow_private_ips, allow_paths | All three settings of main stay beside the new form. | `0 found, 2 allowed by lore.yaml` | crates/lore-cli/tests/privacy.rs::privacy_10_the_three_older_settings_stay, crates/lore-cli/tests/privacy.rs::allowlists_in_cli_and_config_suppress_expected_matches |
| privacy-11 | A private value stands in a file name | Hidden for kinds the settings search for, also now that names are shown. | `stops   guides/[hidden].md:1: private data in the file name (email-address). Rename it, or allow it under privacy in lore.yaml.` | crates/lore-cli/tests/privacy.rs::privacy_11_a_private_value_in_a_name_is_found_and_hidden, crates/lore-cli/tests/privacy.rs::check_errors_never_show_a_private_value, crates/lore-core/src/privacy.rs::tests::privacy_11_private_values_in_names_are_found_with_their_kind |
| privacy-12 | A folder that cannot be read | Exit 2, also when nothing was found elsewhere. | `Scan incomplete. Could not read drafts/private/.` | crates/lore-cli/tests/privacy.rs::privacy_12_a_folder_that_cannot_be_read_ends_with_2, crates/lore-cli/tests/types.rs::privacy_12_a_folder_that_cannot_be_read_ends_check_with_2 |
