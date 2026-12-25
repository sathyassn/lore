# Cases of lore new

`lore new` makes a new document with its labels.

- **State on 24 December 2026:** not on main. Planned for 30 December 2026.
- **Cases:** 12, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| new-1 | A normal call | Shows path and labels. With --write it makes the file with type, title and the needed labels of the type, the open ones empty. | `Would write docs/guides/replace-the-battery.md (type guide; to fill in: date, status).` | open: not built |
| new-2 | The type is unknown | Stops and names the nearest type. | `Type "guid" is not in lore.yaml. Did you mean "guide"?` | open: not built |
| new-3 | The name exists | Stops. Never adds a number or "v2" by itself. | `docs/guides/replace-the-battery.md exists. Give another name with --name.` | open: not built |
| new-4 | The name differs from an existing one only in capitals | Treated as the same name. | `docs/guides/Replace-the-battery.md exists (capitals differ). Give another name with --name.` | open: not built |
| new-5 | The title has signs that do not fit a file name | The name keeps letters, digits and hyphens; letters such as ä, ö, ü stay. The title in the frontmatter keeps every sign and is put in quotes if YAML needs them. | `Title "Replace the battery: station 2/3" -> replace-the-battery-station-2-3.md` | open: not built |
| new-6 | The title is empty or only signs | Stops. | `A title needs at least one letter or digit.` | open: not built |
| new-7 | The title is very long | The name is cut at a word, at most 80 signs. The title stays whole. | `Name cut to 80 signs: replace-the-battery-of-the-station-in-the-cellar.md` | open: not built |
| new-8 | The folder of the type is missing | Made in the same change and shown in the preview. | `Would make the folder docs/guides/.` | open: not built |
| new-9 | The type asks for a day or a month in front of the name | Bills, health and tax papers begin with the day of --date, statements with the month. Without --date it stops: a name with today's day and an empty date would contradict each other. | `Would write bills/2026-12-08-electricity.md. / A bill needs --date.` | open: not built |
| new-10 | The type has needed sections | The headings are written empty. check lists an empty section until it is filled. | `Would write 3 headings: Context, Decision, Consequences.` | open: not built |
| new-11 | The type belongs to CodeFlow | Stops. | `Tasks are made by codeflow task new.` | open: not built |
| new-12 | Reserved names of Windows, con or aux | Refused on every system, so that a folder can move between them. | `"con" is a reserved name on Windows. Give another name.` | open: not built |
