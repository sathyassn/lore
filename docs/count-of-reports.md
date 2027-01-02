# Count of the reports of `lore check`, 25 December 2026

On our own four repositories `lore check` made 664 reports. Of 151 judged by hand, 69 were true, 78 wrong and 4 unclear.
One fault of the program is repaired. Two faults need a decision of the owner, and the set `codeflow` needs five changes.
The count on the five public collections of 23 December has not been made yet. It waits until the owner has downloaded them.

A report is **true** when the person who keeps the repository would want to correct the document. It is **wrong** when that person would not.
A **fault** stops `lore check` with exit 1. A **hint** is only listed.

## How the four repositories were checked

- Program: branch `task/TSK-019-count-again` at d72525a, built in release mode.
- Settings: the ready set `codeflow`, with every folder outside `docs/` left out. The documents were read in place, and nothing was written there.
- Calls: `lore check --style --as-of 2026-12-25`, `lore privacy`, `lore index --format json`, and 20 questions to `lore find` written before the first run.
- Time: from the first run to the last judgement, about 20 minutes.

## Reports per repository

| Repository | Documents | Not labelled yet | Reports | Faults | Hints |
|---|---|---|---|---|---|
| CodeFlow | 259 | 151 | 601 | 27 | 574 |
| Workstation Kit | 96 | 83 | 45 | 27 | 18 |
| Agent Fleet | 4 | 0 | 1 | 0 | 1 |
| A private repository | 20 | 20 | 17 | 9 | 8 |
| **Together** | **379** | **254** | **664** | **63** | **601** |

`lore privacy` found the same private data as `lore check` in all four. `lore index` read all four.

## Reports judged by hand

At least ten reports of each kind were judged, or all of a kind when there were fewer than ten. The examples are made up and show the form of the text.

| Kind | Level | Reports | Judged | True | Wrong | Unclear | Made-up example of a wrong report |
|---|---|---|---|---|---|---|---|
| Image without a note | hint | 357 | 10 | 0 | 10 | | a test screenshot `renders/home-dark.png`, named only in a JSON file |
| No document links here | hint | 143 | 17 | 6 | 11 | | a record named by its id in a label, `adrs: [ADR-0012]`, or by its path in backticks |
| First heading is not the title | hint | 47 | 10 | 10 | 0 | | |
| Link leads nowhere | fault | 22 | 22 | 5 | 17 | | `> See [the rules](rules/review.md).` quoted word for word from another file |
| Code block without a language | hint | 17 | 14 | 14 | 0 | | |
| Email address | fault | 19 | 19 | 0 | 17 | 2 | `jo@example.com` in a manual; `user@1000.service`, the name of a systemd unit |
| Label missing | fault | 16 | 16 | 16 | 0 | | |
| Section missing | hint | 12 | 12 | 10 | 0 | 2 | |
| File name does not begin with the id | hint | 8 | 8 | 0 | 8 | | `0007-backups.md` with the id `ADR-0007` |
| Link to a replaced document | hint | 8 | 8 | 0 | 8 | | a list of all decisions that names each successor in the same row |
| Successor named, status still open | hint | 5 | 5 | 5 | 0 | | |
| Host name of the private network | fault | 3 | 3 | 0 | 3 | | a host name in a list of placeholder names |
| `supersedes` not allowed or in the wrong form | fault, hint | 3 | 3 | 0 | 3 | | `supersedes: [ADR-0004]` in a decision |
| Empty section | hint | 2 | 2 | 2 | 0 | | |
| Home folder in a path | fault | 2 | 2 | 1 | 1 | | a path in which the home folder part does not begin the path |
| **Together** | | **664** | **151** | **69** | **78** | **4** | |

## Questions to `lore find`

17 of 20 questions had the expected document in place 1 or 2. In the other three:

- The record with the words of the question in its title was replaced. Replaced documents are shown only with `--all`.
- "release" does not find the word "Releasing". Words are not reduced to a common stem.
- "cutover" does not find "Cut over" written as two words.

## Faults of the program

| Fault | State |
|---|---|
| A systemd unit such as `user@1000.service` was taken for an email address. | Repaired in commit bfc6634, with the test `a_systemd_unit_is_no_email_address`. |
| A path in which the home folder part does not begin the path is taken for a home folder. | Not repaired. Taking `>` as part of a path would also hide a home folder written inside an HTML code element. The owner decides. |
| The test `the_json_report_shows_the_joined_lists` fails at d72525a. | Not repaired here. The set `technical-project` excludes two more folders since df380a3, and the test expects the older list. |

## Proposed changes of the set `codeflow`

These change rules, so the owner decides each one.

1. Allow the label `supersedes` on a decision, as a list, as CodeFlow writes it.
2. Accept a file name such as `0007-backups.md` for the id `ADR-0007`.
3. Leave images out of the files that need a note.
4. Count a record named by its id in a label as linked, or switch off the hint for documents nobody links to in `docs/verification/`.
5. Allow the documentation domains `example.com`, `example.org` and `example.invalid` in email addresses.

No change is proposed for links inside quoted text. They do lead nowhere, and only the keeper knows whether a quote may change.

## Count on the five collections of 23 December

This count has not been made. On 23 December the program reported 8,405 wrong and 132 true reports on five public collections.
The copies of that day are gone, and the commits they were at were not recorded.
New copies are to be taken at the last commit before 23 December 2026, 12:00 ET. The guard lets only the owner download them.
Once the copies exist, this section gets the numbers: how many of the 8,405 are gone, which of the 132 are still reported, and what is new.
The totals of 23 December and the new counts come from different copies.

## Limits

- A record named by its id only in a YAML block in the text of a page, such as `adrs: [ADR-0012]` in a fenced block, still counts as nobody linking to it.

## Not checked

- 513 of the 664 reports were not judged one by one. Of the three kinds with more than 22 reports, only a sample was judged.
- Whether a link inside quoted text can be told apart from a real link was not tried.

For the later repeatable count and repairs on Lore, CodeFlow, and invented texts, see [False reports on Lore, CodeFlow, and invented texts](reports/2026-12-28-false-reports.md).
