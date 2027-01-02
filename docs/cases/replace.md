---
type: reference
title: Cases of lore replace
date: 2026-12-24
status: stable
---

# Cases of lore replace

`lore replace` lets a new document take the place of an old one. The old one stays and names its successor.

- **State:** built.
- **Cases:** 14, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| replace-1 | A new paper replaces an old one | Files the new paper under its own name and writes replaced_by into the old one. The text of the old one stays. | `move inbox/scan-0633.pdf -> insurance/car-from-2028.pdf; write insurance/car-from-2028.md / insurance/car.md: + replaced_by: car-from-2028.md (new line 6)` | crates/lore-cli/tests/replace.rs::replace_1_14_and_g1_a_new_paper_takes_the_place_of_an_old_one, crates/lore-cli/tests/replace.rs::replace_1_replaced_document_is_left_out_by_lore_find |
| replace-2 | No name for the new one | Stops. Lore never invents "v2". | `Give the new one a name with --name.` | crates/lore-cli/tests/replace.rs::replace_2_and_g4_no_name_for_the_new_one |
| replace-3 | The old one is already replaced | Stops and names the successor. A matching record of an unfinished replace is looked at first (G20); then the call finishes instead. | `insurance/car.md was replaced by car-from-2028.md. Replace that one.` | crates/lore-cli/tests/replace.rs::replace_3_the_old_one_is_replaced_already |
| replace-4 | The new name exists | Stops. | `insurance/car-from-2028.md exists. Give another name with --name.` | crates/lore-cli/tests/replace.rs::replace_4_g3_g15_and_g34_the_new_name_exists |
| replace-5 | Old and new are the same file | Stops. | `A document cannot replace itself. Nothing written. Name another file as NEW.` | crates/lore-cli/tests/replace.rs::replace_5_a_document_cannot_replace_itself |
| replace-6 | The types differ | Stops unless --type is given. | `insurance/car.md is an insurance. The new one would be a contract. Give --type to allow it.` | crates/lore-cli/tests/replace.rs::replace_6_the_types_differ |
| replace-7 | The new one is already filed | Only the label of the old one is written. A new Markdown document that still lies in the inbox is refused: file it first with lore put. | `insurance/car.md: + replaced_by: car-from-2028.md (new line 6)` | crates/lore-cli/tests/replace.rs::replace_7_the_new_one_is_filed_already, crates/lore-cli/tests/replace.rs::replace_7_a_document_in_the_inbox_is_filed_first |
| replace-8 | The type has a status | The old one also gets its closing status, the word set in lore.yaml. | `decisions/store-readings-in-one-file.md:5: status: stable -> deprecated / decisions/store-readings-in-one-file.md: + replaced_by: store-readings-in-a-database.md (new line 6)` | crates/lore-cli/tests/replace.rs::replace_8_the_old_one_gets_its_closing_status |
| replace-9 | A decision in a CodeFlow project | Uses CodeFlow's label and words, set in the set "codeflow". | `docs/decisions/ADR-0007.md:5: status: accepted -> superseded / docs/decisions/ADR-0007.md: + superseded_by: ADR-0012 (new line 6)` | crates/lore-cli/tests/replace.rs::replace_9_a_decision_names_the_id_of_its_successor |
| replace-10 | The old one is read-only | Found first. The new paper is not filed either. | `insurance/car.md is read-only. Nothing written. Make it writable or leave it out.` | crates/lore-cli/tests/replace.rs::replace_10_g7_and_g27_what_cannot_be_written_is_found_first |
| replace-11 | Links to the old one | Not changed; the old one stays. check lists them. | `listed: 2 links lead to a replaced document (insurance/car.md).` | crates/lore-cli/tests/replace.rs::replace_11_links_to_the_old_one_are_listed_and_stay |
| replace-12 | The run stops in the middle | The matching record is looked at before the ordinary refusals, so the label replaced_by that is already written does not stop the call (replace-3). The same call again finishes it. | `An earlier replace stopped after filing insurance/car-from-2028.pdf, insurance/car-from-2028.md. Run the same command again to finish.` | crates/lore-cli/tests/replace.rs::replace_12_g20_g21_and_g22_an_unfinished_replace_is_named_and_finished, crates/lore-edit/src/put.rs::tests::replace_12_g2_g20_and_g25_a_stop_at_every_step_is_finished, crates/lore-edit/src/put.rs::tests::replace_12_a_run_that_stops_twice_is_finished_1, crates/lore-edit/src/put.rs::tests::replace_12_a_run_that_stops_twice_is_finished_2, crates/lore-edit/src/put.rs::tests::replace_12_a_run_that_stops_twice_is_finished_3, crates/lore-edit/src/put.rs::tests::replace_12_an_edit_of_the_old_document_after_a_stop_is_kept, crates/lore-edit/src/put.rs::tests::replace_12_no_text_is_lost_if_a_person_changes_the_papers_after_a_stop |
| replace-13 | The new one is replaced by the old one already, or the chain would close a circle | Refused: they would point at each other, and both could vanish from find and due. A label counts however it spells the path, as in find. If two documents in the circle have the same name, the message gives their folders too. | `This replacement would create a cycle (car-from-2028.md -> car.md). Nothing written. Check the successor labels, or name another document.` | crates/lore-cli/tests/replace.rs::replace_13_a_circle_is_refused, crates/lore-cli/tests/replace.rs::replace_13_a_circle_is_found_in_every_spelling, crates/lore-cli/tests/replace.rs::replace_13_a_circle_names_the_folders_of_equal_names |
| replace-14 | The new paper needs labels | Given as in put. The type comes from the old one, dates never do. | `The type insurance comes from insurance/car.md. / insurance/car-from-2028.md: date, ends are missing. An insurance needs: type, title, date, ends.` | crates/lore-cli/tests/replace.rs::replace_1_14_and_g1_a_new_paper_takes_the_place_of_an_old_one, crates/lore-cli/tests/replace.rs::replace_14_no_label_but_the_type_comes_from_the_old_one |
