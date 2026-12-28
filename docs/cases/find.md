---
type: reference
title: Cases of lore find
date: 2026-12-24
status: stable
---

# Cases of lore find

`lore find` answers questions by label, by date and by words.

- **State:** built.
- **Cases:** 17, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| find-1 | A question by labels | Reads the frontmatter of every document. The first line says how many match. | `3 of 4 insurances end before 2027-06-01. 1 has ended already. Show it with --all.` | crates/lore-cli/tests/find.rs::find_1_the_first_line_says_how_many_match |
| find-2 | A question by words | Best match first. Title and tags count most, headings less, text least; rare words count more. Documents with all words come before those with some. | `2 documents match "water damage" (1 with both words, 1 with one)` | crates/lore-cli/tests/find.rs::find_2_words_best_match_first, crates/lore-cli/tests/find.rs::find_2_a_tag_counts_like_a_title, crates/lore-cli/tests/find.rs::find_2_words_and_labels_together, crates/lore-core/src/words.rs::tests::find_2_title_and_tags_before_headings_before_text, crates/lore-core/src/words.rs::tests::find_2_a_rare_word_counts_more_than_a_common_one, crates/lore-core/src/words.rs::tests::find_2_all_words_come_before_some_and_the_path_decides_last |
| find-3 | More results than shown | 20 are shown unless --limit says otherwise. The first line always gives the full count. | `showing 20 of 37. All with --limit 37.` | crates/lore-cli/tests/find.rs::find_3_more_results_than_shown |
| find-4 | Nothing matches | Says so with the count searched. Exit 0. | `0 of 14 documents match.` | crates/lore-cli/tests/find.rs::find_4_nothing_matches |
| find-5 | Umlauts | ä fits a and ae, ß fits ss, in both ways a Mac stores them. | `"gebuehr" matches "Gebühr" in bills/2026-12-08-electricity.md` | crates/lore-cli/tests/find.rs::find_5_umlauts_in_both_ways_a_mac_stores_them, crates/lore-core/src/words.rs::tests::find_5_umlauts_fit_both_spellings_in_both_directions |
| find-6 | The words stand only inside a PDF | Not found. Of a PDF the note is searched, and the names of its files. | `0 match. Of PDFs only the notes are searched (6 notes).` | crates/lore-cli/tests/find.rs::find_6_the_text_inside_a_pdf_is_not_searched |
| find-7 | A label or word in the question is unknown | Stops, exit 2, and names the nearest. | `--where endz: no such label. Did you mean "ends"?` | crates/lore-cli/tests/find.rs::find_7_an_unknown_label_word_or_type_stops, crates/lore-cli/tests/find.rs::find_7_a_word_that_a_document_has_is_known |
| find-8 | The date in the question does not exist | Stops, exit 2. | `--ends-before "2027-06-31" is not a date.` | crates/lore-cli/tests/find.rs::find_8_and_g16_a_date_in_the_question_that_does_not_exist |
| find-9 | A replaced document matches | Left out, and counted in a line of its own. If its successor is not found, leads back to it, or cannot be read, it stays in the answer, with a remark (and exit 2 when the label cannot be read). | `1 replaced document not shown. Show it with --all.` | crates/lore-cli/tests/find.rs::find_9_a_replaced_document_is_left_out_and_counted, crates/lore-cli/tests/find.rs::find_9_a_successor_that_is_no_file_hides_nothing, crates/lore-cli/tests/find.rs::find_9_two_documents_that_replace_each_other_are_both_shown, crates/lore-cli/tests/find.rs::find_9_an_unreadable_replaced_by_hides_nothing_and_stops, crates/lore-cli/tests/layers.rs::only_a_successor_that_was_found_hides_the_old_document |
| find-10 | A document could not be read | The results are shown, the file is named, exit 2. "Nothing found" never hides a gap. | `3 match. Not read: insurance/home.md:4 (frontmatter). Run lore check.` | crates/lore-cli/tests/find.rs::find_10_g4_and_g5_a_document_that_could_not_be_read, crates/lore-cli/tests/find.rs::find_10_and_g16_a_value_that_cannot_be_compared_is_named |
| find-11 | Files without a note | They have no type, so they are in no answer by type. Their count is named. | `2 files are not labelled yet and are not in this answer.` | crates/lore-cli/tests/find.rs::find_11_documents_without_labels_are_counted |
| find-12 | Records of CodeFlow | Read like every document. Never written. | `Replace the battery guide \| status todo \| project-management/tasks/TSK-012.md` | crates/lore-cli/tests/layers.rs::g19_and_find_12_a_record_is_read_and_never_judged |
| find-13 | --ends-before 2027-06-01, and a paper ended before today | Left out, and counted in a line of its own. | `1 has ended already. Show it with --all.` | crates/lore-cli/tests/find.rs::find_13_what_has_ended_is_named_apart, crates/lore-cli/tests/find.rs::find_13_a_plan_that_still_runs_has_not_ended |
| find-14 | The 15 questions of the three sets | Each is one test with its call and its full answer, on 24 December 2026. "Old ones included" is --all. | `15 questions, 15 tests` | crates/lore-cli/tests/find.rs::find_14_technical_1, crates/lore-cli/tests/find.rs::find_14_technical_2, crates/lore-cli/tests/find.rs::find_14_technical_3, crates/lore-cli/tests/find.rs::find_14_technical_4, crates/lore-cli/tests/find.rs::find_14_technical_5, crates/lore-cli/tests/find.rs::find_14_project_1, crates/lore-cli/tests/find.rs::find_14_project_2, crates/lore-cli/tests/find.rs::find_14_project_3, crates/lore-cli/tests/find.rs::find_14_project_4, crates/lore-cli/tests/find.rs::find_14_project_5, crates/lore-cli/tests/find.rs::find_14_affairs_1, crates/lore-cli/tests/find.rs::find_14_affairs_2, crates/lore-cli/tests/find.rs::find_14_affairs_3, crates/lore-cli/tests/find.rs::find_14_affairs_4, crates/lore-cli/tests/find.rs::find_14_affairs_5 |
| find-15 | Checked before 2026 or never | --where 'last_reviewed<2026-01-01' --or-missing. Without it one question needs two calls. | `4 match (3 checked before 2026, 1 never)` | crates/lore-cli/tests/find.rs::find_15_checked_before_a_day_or_never |
| find-16 | --where ends>2027-01-01 without quotes: the shell takes > for itself | --where ends alone stops, exit 2. | `No comparison. Put the whole in quotes: --where 'ends>2027-01-01'` | crates/lore-cli/tests/find.rs::find_16_a_condition_without_quotes |
| find-17 | Papers in inbox/ | In no answer by type; counted in the line of find-11. | `2 files are not labelled yet and are not in this answer.` | crates/lore-cli/tests/find.rs::find_17_papers_in_the_inbox_are_only_counted |
