# Cases of lore index

`lore index` makes a list of the documents in a collection.

- **State on 24 December 2026:** on main in an earlier form, without notes, files and the part "Not labelled yet". It writes no index while the documents have faults.
- **Planned:** the new form for 31 December 2026.
- **Cases:** 15, and the [rules for every command](every-command.md), which also explain the columns.

All cases wait for the new form, which comes together with the files that have notes. Some may hold on main already. They stay open until a named test proves them with the new form.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| index-1 | A normal run | Writes index.md. Its first line says when and from how many documents. If nothing else has changed, the file is not written, so a committed index does not change every day. | `<!-- Made by lore index on 2026-12-24 from 14 documents and 6 files. Do not edit. -->` | open: files with notes |
| index-2 | An index made by Lore is there | Replaced. | `index.md written (14 documents).` | open: files with notes |
| index-3 | A file of that name is there that Lore did not make | Stops. Exit 2. | `index.md was not made by Lore. Nothing written. Give another place with --output.` | open: files with notes |
| index-4 | Documents have faults | The index is made all the same. If a document or its labels could not be read, the first line is "Index written with omissions", each such document is named under its own heading, and the run ends with exit 2, as with find-10 (G5). This changes two tests on main, with the reason in the task. One exception: at the record of an unfinished run index writes nothing and leaves the old index (G22). | `Index written with omissions. Could not be read: insurance/home.md (frontmatter, line 4)` | open: files with notes |
| index-5 | A PDF or photo with a note | One row with two links, to the note and to the file. Several files give several links. | `insurance, Car insurance, ends 31 Mar 2027, links: car.md and car.pdf` | open: files with notes |
| index-6 | A file without a note | Stands under "Not labelled yet". | `Not labelled yet: insurance/scan-0500.pdf` | open: files with notes |
| index-7 | A picture that a document shows | Not listed. | `(no row)` | open: files with notes |
| index-8 | --check | Says whether the index fits the documents. Exit 1 if not. The first line is left out of the comparison. | `index.md is out of date: 2 documents changed.` | open: files with notes |
| index-9 | A Git repository | Not committed by default; init puts the name into .gitignore. A setting switches it. | `index.md is not committed here (index: local).` | open: files with notes |
| index-10 | The output cannot be written where it should lie, for example below an ordinary file; or the disk fills up later | A place that cannot be written is found before the documents are read. Space that runs out while Lore writes is found only then; the old index and the old manifest stay as they are (G8). Exit 2 in both cases. | `plain.txt/index.md: plain.txt is a file. Nothing written.` | open: files with notes |
| index-11 | Two runs write the same index | Each looks again before it replaces. The second stops. | `index.md changed since this run began. Nothing written. Run again.` | open: files with notes |
| index-12 | A replaced document | Listed under "Replaced", with its successor. | `Replaced: Car insurance -> car-from-2028.md` | open: files with notes |
| index-13 | Somebody has added a line to the index by hand | Counts as not made by Lore: kept, exit 2. Main does so today. | `index.md was changed by hand. Not overwritten. Remove it or give another name with --output.` | open: files with notes |
| index-14 | manifest.json | Stays, in a new version with tags, files and "Not labelled yet". The old form is still recognised as Lore's own. | `wrote index.md and manifest.json (20 documents, 6 files)` | open: files with notes |
| index-15 | Two outputs are one file; a link or a pipe lies at the place | Refused, as on main. | `index.md and manifest.json would be the same file. Nothing written.` | open: files with notes |
