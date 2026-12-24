# Cases of lore set

`lore set` changes labels at the top of documents and leaves every other byte as it is.

- **State on 24 December 2026:** not on main. Planned for 30 December 2026.
- **Cases:** 19, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| set-1 | Two labels of one document | Shows the old and the new line. With --write only these lines change; every other byte stays. | `ends: 2027-03-31 -> 2028-03-31; cancel_by: 2027-02-28 -> 2028-02-28` | open: not built |
| set-2 | Byte for byte: one test for each of eight shapes around the line | An indented comment below; several blanks around the value; a value in double or single quotes; a name in quotes; a number with a comment behind it (n: 1 #c, and n gets no quotes); mixed line ends inside the block; a byte order mark; no line end at the end. All stay. Only the bytes of the value are replaced; the block is never written anew from a parsed form. These are the faults of the outside library. | `2 lines change, 0 other bytes.` | open: not built |
| set-3 | The label is not allowed for the type | Stops and names the labels of the type. | `An insurance has no label "progress". Labels: type, title, date, ends, provider, cancel_by, tags, resource, replaced_by, year.` | open: not built |
| set-4 | The word is not allowed | Stops and names the allowed words. | `progress "paid" is not allowed. Words: open, done.` | open: not built |
| set-5 | The date does not exist | Stops. | `ends "2027-02-30" is not a date. Write a real day as YYYY-MM-DD.` | open: not built |
| set-6 | A needed label would be removed | Stops. An optional label is removed with an empty value. | `ends is needed for an insurance and cannot be removed.` | open: not built |
| set-7 | The value needs quotes | Written in quotes. The preview shows the exact line. | `title: "Car insurance: second car"` | open: not built |
| set-8 | The frontmatter is broken or a label stands twice | Refuses this file and names the line. | `insurance/car.md:7: ends stands twice (lines 5 and 7). Remove one.` | open: not built |
| set-9 | The value spans several lines | tags with one item in each line is allowed: the item is added or removed as a line, comments stay. Refused only: a list in brackets over several lines, a text over several lines, a nested value, a whole block in braces. | `insurance/car.md:8: tags is a list in brackets over several lines. Change it by hand.` | open: not built |
| set-10 | The document has no frontmatter | Refuses. Labels are first given by adopt or by hand. | `notes/hours-of-sun.md has no labels yet. Run lore adopt.` | open: not built |
| set-11 | Many documents in one call | Shows every file first. One faulty file stops the whole run before the first write. | `14 documents would change. 1 cannot: bills/2026-11-12-water.md:3. Nothing written.` | open: not built |
| set-12 | The label is type | Allowed. The document stays where it is. check lists it while it lies in another folder than its type. | `type: note -> guide. notes/battery.md lies outside guides/: listed. Move it with lore move.` | open: not built |
| set-13 | Add or remove one tag | `tags+=storage` and `tags-=storage`. `tags: [a,  "b"]` becomes `[a,  "b", storage]`; the double blank stays. | `tags: [a,  "b"] -> [a,  "b", storage]` | open: not built |
| set-14 | The label is not there yet | It becomes the last line before the closing ---, after a comment that stands there. | `+ cancel_by: 2028-02-28 (new line 9)` | open: not built |
| set-15 | The block ends with ...; another label uses a YAML anchor | Changed; both stay. If the label itself has an anchor: refused. | `insurance/car.md:6: ends has an anchor. Change it by hand.` | open: not built |
| set-16 | An indented status below another label | Only the one at the left edge counts. | `status: draft -> stable (line 5; the indented one in line 9 is not a label)` | open: not built |
| set-17 | The label has this value already | Nothing to change, exit 0. The file is not written. | `Nothing to change: ends is 2028-03-31 already.` | open: not built |
| set-18 | Rename a label | lore set --rename superseded_by=replaced_by FILE. Refused if the new name is there. | `superseded_by: 0012.md -> replaced_by: 0012.md` | open: not built |
| set-19 | A number, yes, null or a day as the value of a label of the form text | Written in quotes. For the forms date and number: without. | `title: "2026"` | open: not built |
