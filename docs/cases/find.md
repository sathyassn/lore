# Cases of lore find

`lore find` answers questions by label, by date and by words.

- **State on 24 December 2026:** not on main. Planned for 30 December 2026.
- **Cases:** 17, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| find-1 | A question by labels | Reads the frontmatter of every document. The first line says how many match. | `3 of 4 insurances end before 2027-06-01. 1 has ended already. Show it with --all.` | open: not built |
| find-2 | A question by words | Best match first. Title and tags count most, headings less, text least; rare words count more. Documents with all words come before those with some. | `2 documents match "water damage" (1 with both words, 1 with one)` | open: not built |
| find-3 | More results than shown | 20 are shown unless --limit says otherwise. The first line always gives the full count. | `showing 20 of 37. All with --limit 37.` | open: not built |
| find-4 | Nothing matches | Says so with the count searched. Exit 0. | `0 of 14 documents match.` | open: not built |
| find-5 | Umlauts | ä fits a and ae, ß fits ss, in both ways a Mac stores them. | `"gebuehr" matches "Gebühr" in bills/2026-12-08-electricity.md` | open: not built |
| find-6 | The words stand only inside a PDF | Not found. Of a PDF the note is searched, and the names of its files. | `0 match. Of PDFs only the notes are searched (6 notes).` | open: not built |
| find-7 | A label or word in the question is unknown | Stops, exit 2, and names the nearest. | `--where endz: no such label. Did you mean "ends"?` | open: not built |
| find-8 | The date in the question does not exist | Stops, exit 2. | `--ends-before "2027-06-31" is not a date.` | open: not built |
| find-9 | A replaced document matches | Left out, and counted in a line of its own. | `1 replaced document not shown. Show it with --all.` | open: not built |
| find-10 | A document could not be read | The results are shown, the file is named, exit 2. "Nothing found" never hides a gap. | `3 match. Not read: insurance/home.md:4 (frontmatter). Run lore check.` | open: not built |
| find-11 | Files without a note | They have no type, so they are in no answer by type. Their count is named. | `2 files are not labelled yet and are not in this answer.` | open: not built |
| find-12 | Records of CodeFlow | Read like every document. Never written. | `TSK-012 "Replace the battery guide" (task, todo)` | open: not built |
| find-13 | --ends-before 2027-06-01, and a paper ended before today | Left out, and counted in a line of its own. | `1 has ended already. Show it with --all.` | open: not built |
| find-14 | The 15 questions of the three sets | Each is one test with its call and its full answer, on 24 December 2026. "Old ones included" is --all. | `15 questions, 15 tests` | open: not built |
| find-15 | Checked before 2026 or never | --where 'last_reviewed<2026-01-01' --or-missing. Without it one question needs two calls. | `4 match (3 checked before 2026, 1 never)` | open: not built |
| find-16 | --where ends>2027-01-01 without quotes: the shell takes > for itself | --where ends alone stops, exit 2. | `No comparison. Put the whole in quotes: --where 'ends>2027-01-01'` | open: not built |
| find-17 | Papers in inbox/ | In no answer by type; counted in the line of find-11. | `2 files are not labelled yet and are not in this answer.` | open: not built |
