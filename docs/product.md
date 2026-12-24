# lore: product

<!-- WHY layer. Human-owned: agents propose changes here, the human accepts.
     Keep it small and stable: this file should change rarely.
     The non-goals below are what planning is checked against. -->

## Purpose

<!-- One or two sentences: what this exists to do, and the problem it solves. -->

Lore keeps a folder of documents in order, so that a person or an agent can find
the right one and rely on it. Each document says in a few labelled lines at its
top what it is; the lists, answers and checks are all made from these lines.

Without this, nobody can say with certainty which decision still holds, which
insurance ends soon or which links lead nowhere.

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

This is the scope of release 0.1.0, planned for 6 January 2027. The table in
[Rules for every command](cases/every-command.md) says which commands are on main.

- **One program, `lore`,** with twelve commands for the life of a document: set up
  a folder, write and file documents, ask questions, and keep everything in order.
- **Plain files.** Documents are Markdown files with labels in YAML at the top.
  There is no database. A PDF, photo or office file gets a note beside it that
  carries its labels.
- **One settings file for each folder of documents,** `lore.yaml`. It names the
  types of documents and the labels each type needs. Ready sets exist for a
  technical project, a personal project and personal affairs; one for CodeFlow is
  planned.
- **Changes only after a preview.** A command that changes documents first shows
  what it would do.
- **Systems:** macOS and Linux. Windows is planned for 0.1.0 and comes later if it
  is not proven by then.

## Non-goals

<!-- The most load-bearing section in this file. Things this project will NOT
     do, stated explicitly so planning can be checked against them. -->

- **Lore reads no text inside a PDF or Word file.** It reads the note beside the
  file, so whatever people will search for has to stand in the note.
- **Lore makes no sums.** Its output names the amounts; whoever asks adds them up.
- **Lore starts no Git and asks no AI.**
- **Lore uses no network.** The one planned exception is `lore check --web`, and
  only where a folder's settings switch it on.
- **Lore never writes the records of CodeFlow,** its specifications, epics and
  tasks. It only reads them.
- **Lore has no undo command.** A command that changes documents shows a
  preview first, and the user saves the earlier state, for example in Git.
