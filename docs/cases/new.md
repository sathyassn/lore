---
type: reference
title: Cases of lore new
date: 2026-12-24
status: stable
---

# Cases of lore new

`lore new` makes a new document with its labels.

- **State:** built.
- **Cases:** 12, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| new-1 | A normal call | Shows path and labels. With --write it makes the file with type, title and the needed labels of the type, the open ones empty. | `Would write docs/guides/replace-the-battery.md (type guide; to fill in: date, status).` | crates/lore-cli/tests/new.rs::new_1_and_g1_a_document_with_its_labels, crates/lore-cli/tests/new.rs::from_an_empty_folder_to_a_document_that_only_needs_its_labels |
| new-2 | The type is unknown | Stops and names the nearest type. | `Type "guid" is not in lore.yaml. Did you mean "guide"?` | crates/lore-cli/tests/new.rs::new_2_an_unknown_type_is_refused_with_the_nearest |
| new-3 | The name exists | Stops. Never adds a number or "v2" by itself. | `docs/guides/replace-the-battery.md exists. Give another name with --name.` | crates/lore-cli/tests/new.rs::new_3_and_g3_an_existing_name_is_refused |
| new-4 | The name differs from an existing one only in capitals | Treated as the same name. | `docs/guides/Replace-the-battery.md exists (capitals differ). Give another name with --name.` | crates/lore-cli/tests/new.rs::new_4_and_g15_a_name_in_other_capitals_is_the_same, crates/lore-cli/tests/new.rs::new_4_and_g34_an_umlaut_stored_in_another_way_is_the_same |
| new-5 | The title has signs that do not fit a file name | The name keeps letters, digits and hyphens; letters such as ä, ö, ü stay. The title in the frontmatter keeps every sign and is put in quotes if YAML needs them. | `Title "Replace the battery: station 2/3" -> replace-the-battery-station-2-3.md` | crates/lore-cli/tests/new.rs::new_5_a_title_keeps_every_sign_and_its_name_does_not, crates/lore-edit/src/new.rs::tests::new_5_a_name_keeps_letters_digits_and_hyphens |
| new-6 | The title is empty or only signs | Stops. | `A title needs at least one letter or digit.` | crates/lore-cli/tests/new.rs::new_6_a_title_without_a_letter_or_digit_is_refused |
| new-7 | The title is very long | The name is cut at a word, at most 80 signs. The title stays whole. | `Name cut to 80 signs: replace-the-battery-of-the-station-in-the-cellar.md` | crates/lore-cli/tests/new.rs::new_7_a_long_name_is_cut_at_a_word, crates/lore-edit/src/new.rs::tests::new_7_a_long_name_is_cut_at_a_word |
| new-8 | The folder of the type is missing | Made in the same change and shown in the preview. | `Would make the folder docs/guides/.` | crates/lore-cli/tests/new.rs::new_8_a_missing_folder_is_made |
| new-9 | The type asks for a day or a month in front of the name | Bills, health and tax papers begin with the day of --date, statements with the month. Without --date it stops: a name with today's day and an empty date would contradict each other. | `Would write bills/2026-12-08-electricity.md (type bill; to fill in: progress). / A bill needs --date.` | crates/lore-cli/tests/new.rs::new_9_a_day_or_month_in_front_comes_from_date |
| new-10 | The type has needed sections | The headings are written empty. check lists an empty section until it is filled. | `Would write 3 headings: Context, Decision, Consequences.` | crates/lore-cli/tests/new.rs::new_10_needed_sections_are_written_empty |
| new-11 | The type belongs to CodeFlow | Stops. The same holds for a decision in a CodeFlow project or with the set codeflow. A type of one's own with file_name: id stops too, but is not sent to CodeFlow: Lore gives no ids. | `Tasks are made by codeflow task new.` / `Decisions are made in the CodeFlow project, with: codeflow adr new "Decision title"` / `A decision gets its name from an id, such as ADR-0007, and Lore gives no ids. Make the file by hand.` | crates/lore-cli/tests/new.rs::new_11_a_type_of_ones_own_with_an_id_is_not_sent_to_codeflow, crates/lore-cli/tests/new.rs::new_11_a_type_of_codeflow_is_refused_in_its_project, crates/lore-cli/tests/new.rs::new_11_what_codeflow_makes_or_names_is_refused_with_its_set |
| new-12 | Reserved names of Windows, con or aux | Refused on every system, so that a folder can move between them. | `"con" is a reserved name on Windows. Give another name.` | crates/lore-cli/tests/new.rs::new_12_reserved_names_of_windows_are_refused, crates/lore-edit/src/new.rs::tests::new_12_the_names_of_devices |
