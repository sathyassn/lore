---
type: reference
title: Cases of lore due
date: 2026-12-24
status: stable
---

# Cases of lore due

`lore due` lists what comes due.

- **State:** built.
- **Cases:** 13, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| due-1 | Something is due in the time asked | One line for each date, the nearest first. | `Electricity for November: pay by 29 Dec 2026 (bills/2026-12-08-electricity.md)` | crates/lore-cli/tests/due.rs::due_1_a_line_for_each_date_the_nearest_first |
| due-2 | Nothing is due | Says so, with the count of documents that have dates. Only the dates of due-11 count. By default the label date is not one of them; due_labels: [date] makes it count for a type. | `Nothing due in the next 90 days. 6 documents have dates.` / `Nothing due in the next 90 days. No document has a date that can come due.` | crates/lore-cli/tests/due.rs::due_2_nothing_is_due, crates/lore-cli/tests/due.rs::due_2_and_due_8_nothing_is_due_only_if_every_date_was_read |
| due-3 | A date has passed and the matter is open | Shown first, marked overdue. That holds for due, and for the ends of a plan that is still running. A cancel_by that has passed is not overdue: the chance is gone, and only ends is shown. | `overdue since 1 Dec 2026: Water for October (bills/2026-11-12-water.md)` | crates/lore-cli/tests/due.rs::due_3_what_is_overdue_stands_at_the_top |
| due-4 | The matter is done or dropped | Not shown: progress done or dropped, status deprecated. | `A bill with progress: done is not listed.` | crates/lore-cli/tests/due.rs::due_4_what_is_done_or_dropped_is_not_shown |
| due-5 | A replaced document | Not shown. If its successor is not found, leads back to it, or cannot be read, its dates count when open, the fault is named under "Not read" (also for a dated closed document), and the run ends with exit 2. | `insurance/car.md is replaced; car-from-2028.md counts.` | crates/lore-cli/tests/due.rs::due_5_a_replaced_document_is_not_shown, crates/lore-cli/tests/due.rs::due_5_a_successor_that_is_no_document_hides_no_date, crates/lore-cli/tests/due.rs::due_5_a_closed_document_still_names_its_successor, crates/lore-cli/tests/due.rs::due_5_a_closed_dated_document_with_a_missing_successor_stops, crates/lore-cli/tests/due.rs::due_5_a_successor_name_with_a_hash_is_found, crates/lore-cli/tests/due.rs::due_5_two_documents_that_replace_each_other_are_both_shown |
| due-6 | One document has two dates in the time asked | Each date is a line of its own. | `Car insurance: cancel by 28 Feb 2027 (insurance/car.md) / Car insurance: ends 31 Mar 2027 (insurance/car.md)` | crates/lore-cli/tests/due.rs::due_6_two_dates_of_one_document_are_two_lines |
| due-7 | --within is not understood | Stops, exit 2. | `--within "3 months": write 90d, 12w or 3m.` | crates/lore-cli/tests/due.rs::due_7_a_time_that_is_not_understood_stops, crates/lore-core/src/due.rs::tests::a_time_is_a_number_with_its_unit |
| due-8 | A date in a document does not exist | The other documents are shown, the file is named, exit 2. | `Not read: insurance/home.md:5: ends "2027-02-30" is not a date. Write a real day as YYYY-MM-DD.` | crates/lore-cli/tests/due.rs::due_8_g4_g5_and_g16_a_date_that_does_not_exist_is_named, crates/lore-cli/tests/due.rs::due_8_a_document_is_shown_when_nobody_can_read_whether_it_is_open, crates/lore-cli/tests/due.rs::the_labels_that_count_come_with_what_was_not_read |
| due-9 | Which day is today | The day in UTC, the same on every computer. --as-of asks for another day. | `as of 24 Dec 2026` | crates/lore-cli/tests/due.rs::due_9_which_day_is_today |
| due-10 | Papers lie in the inbox for more than 7 days | Named at the end. | `In the inbox for more than 7 days: inbox/scan-0390.pdf (12 days).` | crates/lore-cli/tests/due.rs::due_10_papers_that_lie_in_the_inbox_for_too_long_are_named |
| due-11 | Which labels count | Set for each type in lore.yaml: due, cancel_by, ends, and last_reviewed plus the age of the type. | `insurance: cancel_by, ends / bill: due / guide: last_reviewed + 365 days` | crates/lore-cli/tests/due.rs::due_11_the_settings_say_which_labels_count |
| due-12 | ends has passed, for example a passport or an old contract | One line at the end. Otherwise an old contract would stand there for ever. A payment that is still open outlasts its contract and is shown as overdue. | `3 have ended. Show them with --all.` | crates/lore-cli/tests/due.rs::due_12_what_has_ended_is_one_line, crates/lore-cli/tests/due.rs::due_12_an_open_payment_outlasts_its_contract |
| due-13 | last_reviewed plus the age of the type has passed, and the document still holds | Shown among the overdue ones, with a wording of its own. Left out, it would disappear on the day it matters. | `review overdue since 3 May 2026: Replace the battery (guides/battery.md)` | crates/lore-cli/tests/due.rs::due_3_what_is_overdue_stands_at_the_top |
