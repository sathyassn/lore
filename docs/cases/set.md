---
type: reference
title: Cases of lore set
date: 2026-12-24
status: stable
---

# Cases of lore set

`lore set` changes labels at the top of documents and leaves every other byte as it is.

- **State:** built.
- **Cases:** 19, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| set-1 | Two labels of one document | Shows the old and the new line. With --write only these lines change; every other byte stays. | `insurance/car.md:5: ends: 2027-03-31 -> 2028-03-31 / insurance/car.md:6: cancel_by: 2027-02-28 -> 2028-02-28` | crates/lore-cli/tests/set.rs::two_labels_change_and_nothing_else |
| set-2 | Byte for byte: one test for each of eight shapes around the line | An indented comment below; several blanks around the value; a value in double or single quotes; a name in quotes; a number with a comment behind it (n: 1 #c, and n gets no quotes); mixed line ends inside the block; a byte order mark; no line end at the end. All stay. Only the bytes of the value are replaced; the block is never written anew from a parsed form. These are the faults of the outside library. | `Would change 2 lines in 1 document, 0 other bytes.` | crates/lore-cli/tests/set.rs::an_indented_comment_below_stays, crates/lore-cli/tests/set.rs::several_blanks_around_the_value_stay, crates/lore-cli/tests/set.rs::quotes_around_the_value_stay, crates/lore-cli/tests/set.rs::quotes_around_the_name_stay, crates/lore-cli/tests/set.rs::a_comment_behind_a_number_stays, crates/lore-cli/tests/set.rs::mixed_line_ends_stay, crates/lore-cli/tests/set.rs::a_byte_order_mark_stays, crates/lore-cli/tests/set.rs::a_missing_last_line_end_stays_missing |
| set-3 | The label is not allowed for the type | Stops and names the labels of the type. | `insurance/car.md: An insurance has no label "progress". Labels: type, title, date, ends, kind, provider, cancel_by, tags, resource, replaced_by, year.` | crates/lore-cli/tests/set.rs::a_label_that_the_type_does_not_have_is_refused |
| set-4 | The word is not allowed | Stops and names the allowed words. | `bills/2026-12-08-electricity.md:5: progress "paid" is not allowed for a bill. Allowed: open, done.` | crates/lore-cli/tests/set.rs::a_word_that_is_not_allowed_is_refused, crates/lore-core/src/labels.rs::tests::set_4_and_set_5_a_wrong_new_value_stops |
| set-5 | The date does not exist | Stops. | `insurance/car.md:5: ends "2027-02-30" is not a date. Write a real day as YYYY-MM-DD.` | crates/lore-cli/tests/set.rs::a_day_that_does_not_exist_is_refused, crates/lore-core/src/labels.rs::tests::set_4_and_set_5_a_wrong_new_value_stops |
| set-6 | A needed label would be removed | Stops. An optional label is removed with an empty value. | `insurance/car.md:5: ends is needed for an insurance and cannot be removed.` | crates/lore-cli/tests/set.rs::a_needed_label_is_not_removed |
| set-7 | The value needs quotes | Written in quotes. The preview shows the exact line. | `insurance/car.md:3: title: Car insurance -> "Car insurance: second car"` | crates/lore-cli/tests/set.rs::a_value_that_needs_quotes_gets_them |
| set-8 | The frontmatter is broken or a label stands twice | Refuses this file and names the line. | `insurance/car.md:7: ends stands twice (lines 5 and 7). Remove one.` | crates/lore-cli/tests/set.rs::broken_labels_are_refused_with_their_line |
| set-9 | The value spans several lines | tags with one item in each line is allowed: the item is added or removed as a line, comments stay. Refused only: a list in brackets over several lines, a text over several lines, a nested value, a whole block in braces. | `insurance/car.md:8: tags is a list in brackets over several lines. Change it by hand.` | crates/lore-cli/tests/set.rs::a_list_over_several_lines_changes_by_whole_lines |
| set-10 | The document has no frontmatter | Refuses. Labels are added by hand or with lore adopt. | `notes/hours-of-sun.md has no labels yet. Add them by hand at the very top: a line ---, the labels, and another line ---.` | crates/lore-cli/tests/set.rs::a_document_without_labels_is_refused |
| set-11 | Many documents in one call | Shows every file first. One faulty file stops the whole run before the first write. | `14 documents would change. 1 cannot: bills/2026-11-12-water.md:3. Nothing written.` | crates/lore-cli/tests/set.rs::one_faulty_document_stops_all_of_them |
| set-12 | The label is type | Allowed. The document stays where it is. check lists it while it lies in another folder than its type. | `notes/battery.md:2: type: note -> guide / notes/battery.md: lies outside guides/. Move it with lore move.` | crates/lore-cli/tests/set.rs::a_new_type_leaves_the_document_where_it_is |
| set-13 | Add or remove one tag | `tags+=storage` and `tags-=storage`. `tags: [a,  "b"]` becomes `[a,  "b", storage]`; the double blank stays. | `insurance/car.md:7: tags: [a,  "b"] -> [a,  "b", storage]` | crates/lore-cli/tests/set.rs::one_tag_is_added_and_removed |
| set-14 | The label is not there yet | It becomes the last line before the closing ---, after a comment that stands there. | `insurance/car.md: + cancel_by: 2028-02-28 (new line 9)` | crates/lore-cli/tests/set.rs::a_new_label_becomes_the_last_line |
| set-15 | The block ends with ...; another label uses a YAML anchor | Changed; both stay. If the label itself has an anchor: refused. | `insurance/car.md:6: ends has an anchor. Change it by hand.` | crates/lore-cli/tests/set.rs::the_other_end_of_the_labels_and_an_anchor_stay |
| set-16 | An indented status below another label | Only the one at the left edge counts. | `guides/setup.md:5: status: draft -> stable / guides/setup.md: the indented status in line 9 is not a label` | crates/lore-cli/tests/set.rs::only_the_label_at_the_left_edge_counts |
| set-17 | The label has this value already | Nothing to change, exit 0. The file is not written. | `insurance/car.md: Nothing to change: ends is 2028-03-31 already.` | crates/lore-cli/tests/set.rs::a_value_that_is_there_already_is_not_written |
| set-18 | Rename a label | lore set --rename superseded_by=replaced_by FILE. Refused if the new name is there. | `decisions/0007.md:6: superseded_by: 0012.md -> replaced_by: 0012.md` | crates/lore-cli/tests/set.rs::a_label_gets_another_name |
| set-19 | A number, yes, null or a day as the value of a label of the form text | Written in quotes. For the forms date and number: without. | `notes/a.md:3: title: Old -> "2026"` | crates/lore-cli/tests/set.rs::a_text_that_looks_like_something_else_gets_quotes, crates/lore-core/src/labels.rs::tests::set_19_every_text_fits_a_label_of_the_form_text |
