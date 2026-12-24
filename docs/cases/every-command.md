# Rules for every command

These 35 rules hold for all twelve commands of Lore. Each command also has a list of its own in this folder.

- **State on 24 December 2026:** `check`, `index` and `privacy` are on main in an earlier form. The other nine commands are not. So most of these lists say what will be built.
- **Rule for main:** each case becomes a test before its command reaches main. A case counts as open only when its part is offered on that day.

| Commands | On main | Planned for |
|---|---|---|
| [`check`](check.md), [`privacy`](privacy.md) | earlier form | 30 December 2026 |
| [`init`](init.md), [`new`](new.md), [`set`](set.md), [`find`](find.md), [`due`](due.md) | no | 30 December 2026 |
| [`index`](index.md) | earlier form | 31 December 2026 |
| [`adopt`](adopt.md), [`put`](put.md), [`move`](move.md), [`replace`](replace.md) | no | 5 January 2027 |

## How to read the lists

- **"Stops"** is a fault, exit 1. **"Listed"** is a hint, exit 0.
- **"Stops." or "Refused"** in the column "What Lore does" of a writing command means that nothing is written, exit 2.
- **Messages** are examples of the form `file:line: cause. next step.` The tests fix the exact wording. Two messages in one cell are divided by " / ".
- **The column "Test"** names the test of the case, or `open:` and the part that is still missing. `open: not built` means that the command or the rule does not exist yet.
- **Examples** use a made-up car insurance (`affairs/insurance/car.md`) and a made-up battery guide (`docs/guides/replace-the-battery.md`). Bills, health and tax papers begin with the day (`2026-12-08-electricity.md`), statements with the month.

## Rules

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| G1 | Preview first | Every writing command shows what it would change and writes nothing. The same call with --write does it. No question in between. A private value in an old or new line is hidden in the preview (G35). | `preview, nothing written yet. Run again with --write.` | open: not built |
| G2 | Never half a change | A change over several files is written in a fixed order: the record of G20, the new file, the links, then the old file goes. move, put, replace and init keep that record; adopt needs none, because the labels show what is done. Each file is replaced whole or not at all. The same call again finishes. There is no undo command. A test will stop the run at every point and prove that no text is lost, also in a folder without Git. A power cut is not tested. | `insurance/car.md: an earlier move stopped after 40 of 200 links. Run the same command again to finish.` | open: not built |
| G3 | Never overwrite | A name that exists is never written over. Lore stops and asks for another name. | `insurance/car.md exists. Give another name with --name.` | open: not built |
| G4 | An error names four things | File, line, cause and the next step, in this order, on one line. | `insurance/car.md:5: ends "2027-02-30" is not a date. Write a real day as YYYY-MM-DD.` | open: settings |
| G5 | Exit codes | 0: done, nothing stops. 1: at least one fault that stops. 2: Lore could not do the job (wrong call, settings, unreadable file, refused change). | `exit 0, 1 or 2; never another number` | open: settings |
| G6 | Two runs at once, or another program changes a file | No lock file. All files are compared before the first write. A change found later stops the run at that file. The message names what is done and what is not, and the same call finishes. | `guides/index.md changed while Lore was writing. Done: 40 of 200 links. Run the same command again to finish.` | open: not built |
| G7 | Read-only file | Checked before the first write. If one file of the change cannot be written, nothing is written. | `insurance/car.md is read-only. Nothing written. Make it writable or leave it out.` | open: not built |
| G8 | Disk full | Every file is written under a temporary name beside the target and renamed only when complete, so each file stays whole. A full disk in the middle of a run stops it at that file, as in G6: done and not done are named, and the same call finishes. | `Could not write guides/index.md: no space left. Done: 40 of 200 links. Free space, then run the same command again.` | open: not built |
| G9 | File changed since the preview | --write works out the change anew and prints it; it never trusts an earlier call. To be sure that exactly the reviewed change is written, the preview is saved with --save-preview FILE and given back with --preview FILE: it names the inputs read and the places written, and any difference stops before the first write. | `Preview is stale: insurance/car.md changed. Nothing written.` | open: not built |
| G10 | Broken frontmatter | check reports it with the line. No writing command touches that file. Lore never repairs it by guessing. | `insurance/car.md:4: the frontmatter cannot be read (a colon is missing). Repair the line, then run again.` | open: settings |
| G11 | A label twice | Reported with both lines. set refuses the file. | `insurance/car.md:7: ends stands twice (lines 5 and 7). Remove one.` | open: settings |
| G12 | Encodings and line ends | Only UTF-8 is read. A byte order mark and Windows line ends are accepted and kept as found. A file in another encoding is reported and never rewritten. | `notes/old-letter.md: not UTF-8. Save it as UTF-8.` | open: settings |
| G13 | Very large file | Over 16 MiB a file is reported and skipped by name, never in silence. The limit is a setting. | `reports/dump.md: larger than 16 MiB, not read. Raise max_file_bytes or exclude it.` | open: settings |
| G14 | Symbolic link out of the collection | Not followed, not written through. Reported once. | `guides/shared: a link that leaves the collection. Not read.` | open: links |
| G15 | Names that differ only in capitals | Treated as one name on every system, because a Mac takes both for one file. Creating the second is refused; an existing pair is reported. | `insurance/Car.md and insurance/car.md differ only in capitals. Rename one.` | open: settings |
| G16 | A date that does not exist | Dates are read only as YYYY-MM-DD and must be real days. Anything else stops. | `insurance/car.md:5: ends "2027-02-30" is not a date. Write a real day as YYYY-MM-DD.` | open: settings |
| G17 | A path outside the collection | Writing commands refuse it. Reading commands report it. Two named exceptions: the source of put and replace may lie outside, and init writes its one line into the AGENTS.md of the repository above the collection. | `../other/car.md lies outside affairs/. Nothing written.` | open: settings |
| G18 | A path that begins with a dash | -- ends the options for every command. | `lore check -- -notes.md` | open: not built |
| G19 | Records another tool owns | Specs, epics and tasks of CodeFlow are read and never written by any command. | `project-management/tasks/TSK-012.md belongs to CodeFlow. Use codeflow task status.` | open: layers |
| G20 | A stopped move, put, replace or init is called again | A small record .lore-unfinished.json beside lore.yaml holds the command, the old and the new name and every intended write. It is written first, whole and through to the disk, and removed last. A matching record is looked at first: Lore verifies each recorded write and finishes, and the target may exist. Only without a record do the ordinary refusals count ("exists", "already replaced", "already a collection"). If a target is not what the record says, it stops. | `Finishing the move insurance/car.md -> insurance/car-2026.md that stopped earlier. / Destination changed. Nothing further written.` | open: not built |
| G21 | A record is there, and another writing command is called | Stops. Exit 2. | `Finish the move first: lore move insurance/car.md insurance/car-2026.md --write` | open: not built |
| G22 | A record is there, and check or index runs | check reports one fault, with the call. index writes nothing and leaves the old index: this is the one fault at which it does so (index-4). Without this the document would lie there twice and check would call it clean. | `stops   unfinished move from insurance/car.md to insurance/car-2026.md. Run: lore move insurance/car.md insurance/car-2026.md --write` | open: not built |
| G23 | After the stop somebody edits the old or the new file, or both | The same call stops, names both files, the steps done and the steps open, and removes neither file. If both copies were edited by hand, both stay and the record stays until a person has joined them; the links already changed are named and left as they are. This is the one place where a text could be lost. | `insurance/car.md and insurance/car-2026.md differ now. Nothing removed. Join them by hand into one file, then run the same command again.` | open: not built |
| G24 | After the stop somebody edits a file that holds a link | The call finishes, and the edit stays. | `guides/index.md:12: 1 link changes (the file was edited since the stop; the edit is kept)` | open: not built |
| G25 | The call has finished after a stop | For a run without edits by hand: all files are byte for byte the same as after a run without a stop. Where a person edited in between (G23, G24), the edits are kept instead. No temporary file and no record is left, and none was ever put into the system's temporary folder. | `moved insurance/car.md -> insurance/car-2026.md; 3 links in 2 documents changed` | open: not built |
| G26 | Before writing | Lore reads its own result first. set: only the named label differs. move: every link that Lore writes leads where it led before. If not, exit 2 and nothing is written. This catches faults that nobody has listed. Links that would break and that Lore may not write are named one by one and stop the move, unless the call also says --leave-broken (move-16, move-23). | `Lore's own result did not pass its check (guides/index.md:12). Nothing written. Please report this.` | open: not built |
| G27 | A folder without the right to write, for one of the files | Found before the first write, like G7. | `guides/ cannot be written. Nothing written.` | open: not built |
| G28 | A disk without hard links, such as a USB stick | Every command that makes a new file refuses there: move, new, put, adopt, replace and init. | `This disk cannot protect a new file from being overwritten. Nothing written.` | open: not built |
| G29 | An agent asks with --format json | find, due, check, index and privacy give the same content as the text: the full count, the files not read, hints and faults apart. | `{"matched": 3, "shown": 3, "not_read": [], "results": [...]}` | open: settings |
| G30 | A power cut | Named limit. Every file is written through to the disk before it takes its place, but nobody has tested a power cut. | `No message: a limit named in the README.` | open: not built |
| G31 | The source of a put or replace is removed too early | The source is kept until the copied bytes and the folder of the target are written through to the disk. If that cannot be confirmed, the source stays. | `Destination durability could not be confirmed. Source retained: inbox/scan-0412.pdf` | open: not built |
| G32 | An editor saves a file after Lore's last comparison and before Lore replaces it | Lore sets the old file aside first, puts the new one in place, then compares the old one with what it had checked. If it differs, both stay and the message names both. It reports exactly which files were replaced and which remain. | `guides/index.md was saved while Lore wrote. Both are kept: guides/index.md and guides/index.md.lore-aside. Done: 40 of 200 links.` | open: not built |
| G33 | The folder of a target is exchanged for a symbolic link after Lore checked it | Lore writes only inside the folder it checked. If that folder was exchanged for a link, it stops and names what is done. | `insurance/ is now a link that leads elsewhere. Stopped. Done before: 2 files (listed).` | open: not built |
| G34 | Two names differ only in the form in which an umlaut is stored | Treated as one name on every system, like capitals in G15. The collision is reported before writing. | `bills/Gebühr.md exists in another spelling of ü. Give another name.` | open: settings |
| G35 | The old value of a label holds a key or token | The preview hides the value and keeps file and line, so that it can be removed without being printed. | `insurance/car.md:7: note: [hidden: api-key] -> (removed)` | open: not built |

## Limits that the cases do not cover

- **Power cut:** files are written through to the disk, but no test cuts the power (G30).
- **Windows paths:** reserved names are refused (new-12). Paths with a backslash and drive letters get their cases when support for Windows is built.
- **Synced folders,** where a second device changes a file in the middle: G23 and G32 catch the change. A very short time remains in which it is not noticed.
- **File names that are not valid UTF-8** as targets of a link: this will not be built.
