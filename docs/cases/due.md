# Cases of lore due

`lore due` lists what comes due.

- **State on 24 December 2026:** not on main. Planned for 30 December 2026.
- **Cases:** 12, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| due-1 | Something is due in the time asked | One line for each date, the nearest first. | `Electricity for November: pay by 29 Dec 2026` | open: not built |
| due-2 | Nothing is due | Says so, with the count of documents that have dates. | `Nothing due in the next 90 days. 6 documents have dates.` | open: not built |
| due-3 | A date has passed and the matter is open | Shown first, marked overdue. That holds for due, and for the ends of a plan that is still running. A cancel_by that has passed is not overdue: the chance is gone, and only ends is shown. | `overdue since 1 Dec 2026: Water for October (bills/2026-11-12-water.md)` | open: not built |
| due-4 | The matter is done or dropped | Not shown: progress done or dropped, status deprecated. | `A bill with progress: done is not listed.` | open: not built |
| due-5 | A replaced document | Not shown. | `insurance/car.md is replaced; car-from-2028.md counts.` | open: not built |
| due-6 | One document has two dates in the time asked | Each date is a line of its own. | `Car insurance: cancel by 28 Feb 2027 / Car insurance: ends 31 Mar 2027` | open: not built |
| due-7 | --within is not understood | Stops, exit 2. | `--within "3 months": write 90d, 12w or 3m.` | open: not built |
| due-8 | A date in a document does not exist | The other documents are shown, the file is named, exit 2. | `Not read: insurance/home.md:5 (ends "2027-02-30").` | open: not built |
| due-9 | Which day is today | The day in UTC, the same on every computer. --as-of asks for another day. | `as of 24 Dec 2026` | open: not built |
| due-10 | Papers lie in the inbox for more than 7 days | Named at the end. | `In the inbox for more than 7 days: scan-0390.pdf (12 days).` | open: not built |
| due-11 | Which labels count | Set for each type in lore.yaml: due, cancel_by, ends, and last_reviewed plus the age of the type. | `insurance: cancel_by, ends. bill: due. guide: last_reviewed + 365 days.` | open: not built |
| due-12 | ends has passed, for example a passport or an old contract | One line at the end. Otherwise an old contract would stand there for ever. | `3 have ended. Show them with --all.` | open: not built |
