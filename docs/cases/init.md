# Cases of lore init

`lore init` puts settings and rules into a folder.

- **State on 24 December 2026:** not on main. Planned for 30 December 2026.
- **Cases:** 14, and the [rules for every command](every-command.md), which also explain the columns.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| init-1 | The folder has no settings yet | Shows the files it would write: lore.yaml from the chosen set, the folders of the types, one line for AGENTS.md, the skill for Claude and Codex. | `Would write lore.yaml (set personal-affairs), 9 folders, 1 line in AGENTS.md. Run again with --write.` | open: not built |
| init-2 | lore.yaml is already there, and no record of an unfinished run | Changes nothing and says so. Exit 0. Without a record an existing lore.yaml means "nothing to do". | `affairs/ is already a collection. Nothing to do.` | open: not built |
| init-3 | Only lore.json is there (today's settings) | init writes lore.yaml from the chosen set as in the first case and does not touch lore.json. Every other command stops there with exit 2 and names the new file. | `lore.json is not read any more. Would write lore.yaml (set technical-project). Move the settings over by hand, then remove lore.json.` | open: not built |
| init-4 | lore.yaml and lore.json are both there | Stops. Exit 2. | `Two settings files: lore.yaml and lore.json. Lore reads lore.yaml. Remove lore.json.` | open: not built |
| init-5 | The folder lies inside another collection | Stops. One collection has one lore.yaml. | `docs/guides lies inside the collection docs/. Nothing written.` | open: not built |
| init-6 | No set is named or the name is unknown | Stops and lists the sets. | `Set "personal" is unknown. Sets: technical-project, personal-project, personal-affairs, codeflow.` | open: not built |
| init-7 | Folders of the set exist and hold files | Kept as they are. Listed as "exists, kept". | `insurance/ exists, kept (4 files).` | open: not built |
| init-8 | AGENTS.md already holds the line | Not written twice. | `AGENTS.md: the line is there.` | open: not built |
| init-9 | The project is a CodeFlow project | Writes only lore.yaml. Rules, hooks and the skill come from CodeFlow, which owns those files. | `CodeFlow project: rules and hooks come from CodeFlow. Would write lore.yaml only.` | open: not built |
| init-10 | Another tool owns the Git hook | Does not replace it. Prints the one line to add. In it Git passes the names of the staged files to lore check --changed, which stops without names (check-5). If none is staged, the line does not start Lore. The first line shown is the one for a collection at the top of the repository. The second is the one for a collection in a folder below it, here docs: it passes only the staged names inside that folder, relative to it, goes into the folder before it calls Lore, and does not start Lore if none is staged there. | `pre-commit belongs to another tool. Add this line to it: git diff --cached --quiet \|\| git diff --cached --name-only --no-renames -z \| xargs -0 lore check --changed -- \|\| exit 1` / `pre-commit belongs to another tool. Add this line to it: git diff --cached --quiet --relative=docs/ \|\| git diff --cached --name-only --no-renames -z --relative=docs/ \| (CDPATH= cd -- ./docs && xargs -0 lore check --changed --) \|\| exit 1` | open: not built |
| init-11 | No Git in the folder | Writes no hook and says what takes its place. | `No Git here: nothing can block. The daily list comes from lore check and lore due.` | open: not built |
| init-12 | The folder cannot be written | Nothing is written. Exit 2. | `affairs/ is read-only. Nothing written.` | open: not built |
| init-13 | Where the name of the index is written for Git | Into .gitignore in the folder of lore.yaml, shown in the preview. An existing file only gets one more line. | `Would add 1 line to .gitignore: index.md` | open: not built |
| init-14 | A stop after lore.yaml was written | init keeps a record like move (G20) and knows its half setup by it, not by guessing from the files. The next call says what is missing and writes only that. Files added or edited since are kept. | `Initialization incomplete. Missing: 1 line in AGENTS.md, the skill. Run again with --write.` | open: not built |
