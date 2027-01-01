# lore: product

<!-- WHY layer. Human-owned: agents propose changes here, the human accepts.
     Keep it small and stable: this file should change rarely.
     The non-goals below are what planning is checked against. -->

## Purpose

<!-- One or two sentences: what this exists to do, and the problem it solves. -->

Lore keeps a folder of documents in order, so that a person or an agent can find
the right one and rely on it. Each document has a few labels at its top that say
what it is. Lore lists, finds and checks documents by these labels.

In a folder without labels, somebody has to open many documents to learn which
decision still holds, which insurance ends soon or which links lead nowhere.

## Users

<!-- Who uses it and in what situation. Be concrete; "everyone" is a smell. -->

- **People and agents who work on a technical project** and keep decisions,
  guides, plans and reports in its repository.
- **Somebody with a personal project,** such as a garden, who keeps ideas, plans,
  quotes and purchases.
- **Somebody who keeps the papers of a household,** such as contracts, insurance,
  bills and tax papers, often without Git.
- **Other tools, such as CodeFlow,** that call Lore to check documents. Lore works
  without them.

## Scope

<!-- The shape of what is in: major surfaces, platforms, integrations. -->

This is the scope of release 0.1.0, released on 1 January 2027. The table in
[Rules for every command](cases/every-command.md) says which commands are on main.

- **One program, `lore`,** with twelve commands. They set up a folder, write, file and
  move documents, answer questions, and check labels and links.
- **Plain files.** Documents are Markdown files with labels in YAML at the top.
  There is no database. A PDF, photo or office file gets a note beside it that
  carries its labels.
- **One settings file for each folder of documents,** `lore.yaml`. It names the
  types of documents and the labels each type needs. Ready sets exist for a
  technical project, a personal project, personal affairs and a CodeFlow project.
- **Changes only after a preview.** A command that changes documents first shows
  what it would do. One exception: `lore index` writes its generated files
  (`index.md` by default, or the paths given with `--output` and `--manifest`)
  without a preview unless `--format` (without output paths) or `--check` is given.
- **Systems:** macOS (Apple silicon) and Linux (x86-64) only for 0.1.0. Windows
  waits for a Windows machine to try it on (`TSK-013`, after 0.1.0).

## Non-goals

<!-- The most load-bearing section in this file. Things this project will NOT
     do, stated explicitly so planning can be checked against them. -->

- **Lore reads no text inside a PDF or Word file.** It reads the note beside the
  file, so the words that people will search for have to stand in the note.
- **Lore makes no sums.** Its output names the amounts, and the user adds them up.
- **Lore starts no Git and asks no AI.**
- **Lore uses no network.** The one planned exception is `lore check --web`, and
  only where a folder's settings switch it on.
- **Lore never writes the records of CodeFlow,** its specifications, epics and
  tasks. It only reads them.
- **Lore has no undo command.** A command that changes documents shows the change
  first, except `lore index`, which writes its generated files at once unless
  `--format` (without output paths) or `--check` is given. The user saves the
  earlier state, for example in Git.
