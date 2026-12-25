# Cases of lore put

`lore put` files a paper from the inbox: the file moves to its folder and gets a note with its labels.

- **State on 24 December 2026:** not on main. Planned for 5 January 2027.
- **Cases:** 16, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| put-1 | A scan from the inbox, with --name and its labels | Shows where the file goes and the note it would write. The title is given as a label, title="...", like the others. With --write the note is written and the file moves. | `move inbox/scan-0412.pdf -> insurance/car.pdf; write insurance/car.md` | open: not built |
| put-2 | No type is given | Stops. Lore does not read the paper; the caller says the type. | `Give --type. Types: bill, contract, health, identity, insurance, statement, tax.` | open: not built |
| put-3 | A needed label is not given | The note is written without it. check stops on it, so it cannot be forgotten. | `insurance/car.md: ends is missing. An insurance needs: type, title, date, ends.` | open: not built |
| put-4 | The target name exists | Stops and asks for another name. | `insurance/car.md exists. Give another name with --name.` | open: not built |
| put-5 | Several files belong to one paper | One note; resource takes the list; all files move together. | `write contracts/rent-for-the-flat.md with resource: [rent-for-the-flat.pdf, rent-for-the-flat-annex-1.pdf]` | open: not built |
| put-6 | The file is already in the collection | Stops if a file with the same content is there, and says where. With a matching record of an unfinished put it goes on instead (G20). | `inbox/scan-0412.pdf is the same file as insurance/car.pdf. Nothing written.` | open: not built |
| put-7 | The file is a Markdown document | It moves to the folder of its type. Its labels are kept; missing ones are named. | `move inbox/2026-10-06-eye-test.md -> health/2026-10-06-eye-test.md (date is missing).` | open: not built |
| put-8 | The file lies outside the collection | Allowed as a source. The preview says that it leaves its old place. | `move ~/Downloads/scan-0633.pdf -> insurance/car-from-2028.pdf (leaves Downloads).` | open: not built |
| put-9 | The file vanished or changed after the preview | With a saved preview (G9) any change stops the run before the first write. Without one, --write takes the file as it is now, as G9 says. A file that is gone stops the run in both cases. | `Preview is stale: inbox/scan-0412.pdf changed. Nothing written.` | open: not built |
| put-10 | The move crosses to another disk | Copy, compare the content, write through to the disk, then remove the source (G31). If the source cannot be removed, both stay and Lore says so. | `Copied and compared. inbox/scan-0412.pdf could not be removed: remove it by hand.` | open: not built |
| put-11 | A label has a date that does not exist | Stops. | `ends "2027-02-30" is not a date. Write a real day as YYYY-MM-DD.` | open: not built |
| put-12 | The ending is not on the list of files that need a note | Stops and names the list. | `inbox/setup.exe: this kind of file gets no note. Kinds: pdf, jpg, jpeg, png, heic, tif, doc, docx, xls, xlsx, csv, odt, pptx.` | open: not built |
| put-13 | No name is given | Stops. Lore does not read the paper. Without title= the title comes from the name. | `Give the paper a name with --name.` | open: not built |
| put-14 | Stopped in the middle | Order: record, file in its new place, note, then the source goes. The file in the new place is compared with the source before the source goes. put moves the only copy of a paper. | `An earlier put stopped after copying insurance/car.pdf. Run the same command again to finish.` | open: not built |
| put-15 | One label is wrong, for example a date | Nothing is moved, not even the file. | `ends "2027-02-30" is not a date. Nothing moved.` | open: not built |
| put-16 | After Lore compared a copied file, a new scan is saved at the source path | As G32: the source is set aside first, then compared with what was copied. If it differs, both stay and the message names both. The source is removed only if it is still the file that was copied. | `Source changed after copying. Both copies retained: inbox/scan-0412.pdf, insurance/car.pdf` | open: not built |
