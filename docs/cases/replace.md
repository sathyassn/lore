# Cases of lore replace

`lore replace` lets a new document take the place of an old one. The old one stays and names its successor.

- **State on 24 December 2026:** not on main. Planned for 5 January 2027.
- **Cases:** 14, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| replace-1 | A new paper replaces an old one | Files the new paper under its own name and writes replaced_by into the old one. The text of the old one stays. | `write insurance/car-from-2028.md; insurance/car.md: + replaced_by: car-from-2028.md` | open: not built |
| replace-2 | No name for the new one | Stops. Lore never invents "v2". | `Give the new one a name with --name.` | open: not built |
| replace-3 | The old one is already replaced | Stops and names the successor. A matching record of an unfinished replace is looked at first (G20); then the call finishes instead. | `insurance/car.md was replaced by car-from-2028.md. Replace that one.` | open: not built |
| replace-4 | The new name exists | Stops. | `insurance/car-from-2028.md exists. Give another name with --name.` | open: not built |
| replace-5 | Old and new are the same file | Stops. | `A document cannot replace itself.` | open: not built |
| replace-6 | The types differ | Stops unless --type is given. | `insurance/car.md is an insurance. The new one would be a contract. Give --type to allow it.` | open: not built |
| replace-7 | The new one is already filed | Only the label of the old one is written. | `insurance/car.md: + replaced_by: car-from-2028.md` | open: not built |
| replace-8 | The type has a status | The old one also gets its closing status, the word set in lore.yaml. | `store-readings-in-one-file.md: status: stable -> deprecated; + replaced_by: store-readings-in-a-database.md` | open: not built |
| replace-9 | A decision in a CodeFlow project | Uses CodeFlow's label and words, set in the set "codeflow". | `ADR-0007: status: accepted -> superseded; + superseded_by: ADR-0012` | open: not built |
| replace-10 | The old one is read-only | Found first. The new paper is not filed either. | `insurance/car.md is read-only. Nothing written.` | open: not built |
| replace-11 | Links to the old one | Not changed; the old one stays. check lists them. | `listed: 2 links lead to a replaced document (insurance/car.md).` | open: not built |
| replace-12 | The run stops in the middle | The matching record is looked at before the ordinary refusals, so the label replaced_by that is already written does not stop the call (replace-3). The same call again finishes it. | `An earlier replace stopped after filing the new paper. Run the same command again to finish.` | open: not built |
| replace-13 | The new one is replaced by the old one already, or the chain would close a circle | Refused: they would point at each other, and both could vanish from find and due. | `This replacement would create a cycle (car-from-2028.md -> car.md). Nothing written.` | open: not built |
| replace-14 | The new paper needs labels | Given as in put. The type comes from the old one, dates never do. | `write insurance/car-from-2028.md (type insurance from car.md; date is missing)` | open: not built |
