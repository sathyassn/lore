# Cases of lore adopt

`lore adopt` takes over an existing folder: it proposes a type for each document and writes labels and notes.

- **State on 24 December 2026:** not on main. Planned for 5 January 2027.
- **Cases:** 15, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| adopt-1 | First run on a folder without labels | Reads only. Lists folder by folder what is there and which type it proposes, sure or unsure. | `guides/ 38 documents -> guide (sure). plan/ 111 -> plan (unsure: mixed). Nothing written.` | open: not built |
| adopt-2 | A folder holds several types | Marked unsure. Never labelled as a whole; its documents are listed one by one for an agent. | `plan/: mixed. 111 documents to read one by one.` | open: not built |
| adopt-3 | A document has labels with other names | Kept. The proposal names them; nothing is renamed without a call of set. | `decisions/0007.md has superseded_by. This collection uses replaced_by: see lore.yaml, or keep the name with a line in lore.yaml.` | open: not built |
| adopt-4 | A document has broken frontmatter | Skipped and listed. Not repaired. | `guides/deploy.md:3: the frontmatter cannot be read. Left as it is.` | open: not built |
| adopt-5 | Nobody knows the date | Lore never guesses a date. It takes one only from a file name that begins with a day. Otherwise the date is left out and the document stays on the list. | `contracts/rent-for-the-flat.md: no date. Counts as not yet labelled.` | open: not built |
| adopt-6 | A stop in the middle, in a folder without Git | Each file is replaced whole or not at all. The labels themselves show what is done, so no record is needed; the same call goes on. A test stops the run at every point and proves that no text is lost. | `46 are not labelled yet.` | open: not built |
| adopt-7 | PDF, photo, Word or sheet without a note | Proposes one note for each, with type from the folder and title from the file name. The date only if the name begins with one. | `insurance/car.pdf: would write the note insurance/car.md (type insurance, title "Car", no date).` | open: not built |
| adopt-8 | A picture that a document shows | Needs no note. It belongs to that document. | `guides/img/battery.png is shown by guides/replace-the-battery.md. No note.` | open: not built |
| adopt-9 | Two files differ only in capitals | Neither is touched. Both are listed. | `notes/Plan.md and notes/plan.md differ only in capitals. Rename one.` | open: not built |
| adopt-10 | The run is repeated | Only what is still without labels is proposed. The count goes down or stays. | `Not yet labelled: 12 (last run 40).` | open: not built |
| adopt-11 | Files to be left alone | Pages on the list without_labels (ready: README.md, AGENTS.md, CLAUDE.md, CHANGELOG.md) and the records of CodeFlow are never labelled. They are listed as left alone; their links are still checked. | `README.md: left alone.` | open: not built |
| adopt-12 | Documents that lie in another folder than their type | adopt writes labels and notes only. It moves nothing. It prints the lore move calls for the last step. | `To move: lore move runbooks/restart.md guides/restart.md (7 calls, one for each document)` | open: not built |
| adopt-13 | The document has a block with some labels | Only missing labels are added at the end; every existing line stays byte for byte. | `guides/deploy.md: + type: guide, + date is missing (2 of 4 labels were there)` | open: not built |
| adopt-14 | car.pdf and car.jpg, or car.pdf beside an existing car.md | One note for both. An existing car.md is the note already. | `insurance/car.md is the note of car.pdf and car.jpg.` | open: not built |
| adopt-15 | The first line is a dividing line --- | Left as it is and listed (check-23). | `notes/list.md:1: a line --- at the very top. Left as it is.` | open: not built |
