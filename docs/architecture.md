# lore: architecture

<!-- HOW layer. Updated only inside the ship flow, in the same PR as the code,
     when an ADR declares architecture impact. Link to decisions by ADR id,
     never duplicate their content here.
     When an area outgrows this file, graduate it to docs/architecture/<area>.md
     and leave a one-line pointer behind. -->

## Overview

<!-- One or two paragraphs: the major components and how they relate.
     What runs where, what owns what state, what talks to what. -->

Lore is one command-line binary, `lore`, built from a Rust workspace of three
crates. `lore-cli` reads the call, prints and sets the exit code. `lore-core`
reads a collection, checks it and answers questions; it never writes. `lore-edit`
is the only crate that creates, changes or removes files, the index included, and
`crates/lore-cli/tests/standalone.rs` names the files in it that may do so. The
same test holds the reviewed list of dependencies (ADR-0003). No crate opens a
network connection or starts a process.

The settings stand in `lore.yaml` at the top of a collection, and the type of a
document comes from its label `type`. Commands load the settings of a collection
through `Config::load_from_collection`, which refuses a link that leaves the
collection. `lore privacy` takes no link in the place of the settings, and a file
that `--config` names is read as it is. An index or manifest that `lore index` wrote
into a collection is not a document.

Lore keeps no state between runs, with one exception: while `lore init`, `lore move`,
`lore put` or `lore replace` is not finished, `.lore-unfinished.json` lies beside
`lore.yaml`. The record names the folder in which the run began and counts only there.
`lore init --moved` takes the record of an init over after the whole folder was moved.

A collection is read through open folders. Lore opens the folder of the collection
once and opens everything below it from there, part by part, without following a
link. So a folder that another program exchanges during the run leads to nothing
outside the collection. What stands at the path of the collection when Lore opens it
counts; folders above it are not watched. A folder that is moved out of the
collection while a command reads it is read to the end, with what is in it by then.
A file that is put or changed there after the move can also appear in the answer.

This and the exchange of two files in one step need calls that the standard library
of Rust does not have. The crate `rustix` offers them, so Lore has no unsafe code of
its own. Only its parts `std` and `fs` are used, and only on Unix. Its licence is
Apache-2.0 or MIT, by choice, which fits the Apache-2.0 of this repository. Where the
system is not Unix, Lore reads through paths. On Windows in Lore 0.1.0, Lore stays
without unsafe code: reading, checking, and creating new documents (`lore new --write`,
via `std::fs::hard_link` followed by removing the temporary name) work, while every
other writing command (`lore set --write`, `lore move --write`, `lore put --write`,
`lore replace --write`, `lore adopt --write`, `lore check --fix --write`,
`lore init --write`, and writing `lore index` files) is refused at command entry
before changing anything on disk because Rust's standard library cannot keep
concurrent saves or Windows file access rights (ADR-0004). A run on a real Windows
machine is still missing while the hosted Windows workflow stays a proposal.

`sets/` holds four ready sets, each with a `lore.yaml` and made-up examples. They
are built into the binary for `lore init`, and a test checks the examples of each
set with its own settings. The reasons for the sets are in
[`sets/README.md`](../sets/README.md#what-was-decided-and-why).

## Areas

<!-- One subsection per entry in project.toml areas[]. For each: its
     responsibility in one sentence, key paths/modules, and the ADRs that
     shaped it. -->

### core

Checks a collection, answers questions about it, makes its index, searches for
private data, and writes documents and labels.

What reads, in `crates/lore-core/src/`:

- `config.rs`: `lore.yaml`, its keys, defaults and errors with their line. It also
  says which file is a record of another program, for every command.
- `layers.rs`: the ready sets, and the joining of up to three layers of settings
  that `extends` names. It keeps the layer of each key for reports. All layers are
  read from one open folder.
- `folder.rs`: an open folder, and the files and folders opened from it.
- `walk.rs`: the sorted walk through the folders, without symbolic links.
- `documents.rs`: finds a collection, reads its documents and joins the checks.
- `unfinished.rs`: reads the record of an unfinished run.
- `frontmatter.rs` and `markdown.rs`: the labels at the top, headings and links.
- `labels.rs`: labels against the type, age, folder and file name; also for one
  value that is not written yet.
- `style.rs`: the title, the headings, code blocks without a language, and the
  sections that a type needs.
- `links.rs` and `addresses.rs`: links, files that labels name, and website
  addresses that stand for files.
- `targets.rs`: where a link leads in a tree that need not be on the disk, and how a
  link to a new place is written.
- `proposal.rs`: the files that a broken link may mean, for `lore check --fix`.
- `adoption.rs`: the type that each folder speaks for, and the labels and notes that are
  missing, for `lore adopt`.
- `privacy.rs`: the search for private data and `lore-privacy/v2`. `lore check` and
  `lore privacy` call the same function.
- `find.rs`, `words.rs` and `due.rs`: the questions of `lore find` and `lore due`.
- `files.rs`: files that are not Markdown, the notes that describe them, and papers
  in the inbox.
- `index.rs`: the Markdown index, `lore-manifest/v2` and the comparison with an
  older one.
- `index_form.rs`: recognises every form of index and manifest that Lore wrote.
- `report.rs`: faults and hints, hidden paths and `lore-report/v2`.

What writes, in `crates/lore-edit/src/`:

- `init.rs` and `new.rs` work a change out; they write through the files below.
- `adopt.rs` adds labels and writes notes. It tries and compares all files before the
  first write, then writes one after the other, so that a run that is killed leaves at
  most a few hidden files. It needs no record, because the labels show what is done.
- `fix.rs` leads the broken links that a call names to their new files. It needs no
  record, because a link that is repaired shows it by itself.
- `rewrite.rs` puts new addresses into a document and reads its own result, for
  `fix.rs` and `relocate.rs`.
- `relocate.rs` compares the tree before and after a move, and changes only links that
  would lead elsewhere. It reads its own result again before the first write. Files
  that go along come first, then the new document, the links, and at last the old
  files go, so every link that Lore writes leads to a file at every moment. An old
  file gets another name in one step and is compared under that name before it is
  removed. The record of the run stays until the last write. It holds a checksum of
  every file, the links that the call may break, and the identity of each file made
  for a moment.
- `put.rs` files papers: the copies, the note, and only then the old files go, after
  every copy was read again and written through to the disk. An old file gets another
  name first, as in a move. Directly before it is removed, its copy is opened once more
  and must still be the same file with the same bytes. If not, the old file gets its
  name back, or stays beside it under the name `NAME.lore-aside` if that is taken, and
  both are named. After a stop `put.rs` compares each file with the record and goes on
  where the run was. What a person has changed since stays. A replace takes the same
  steps, and changes the labels of the old document after the note and before the old
  files go.

  Three limits remain:
  - A moment stays between the last look at the copy and the removal of the old file.
    A program that changes or removes the copy in this moment can lose the paper.
  - A run that is killed while it tries the disk, before it has a record, can leave an
    empty file `.lore-NUMBER-N.tmp`. Nothing shows that Lore made it, so it stays.
  - A replace of one filed document by another changes one file and keeps no record. If
    it is killed, the path holds the old or the new text as a whole. The other one, or
    a part of the new one, can stay beside it as `.lore-NUMBER-N.tmp`. The same is true
    of `lore set`.
- `lines.rs` changes single labels. It finds the bytes of a value in the text,
  never writes the block anew, and reads its own result.
- `write.rs` replaces documents and makes new ones. All new contents are complete
  on the disk before the first document is touched, and all documents are compared
  with what was read. Each new document is then exchanged with the old one in one
  step, so its path holds the one or the other at every moment. Before
  what came out is removed, both are compared once more: it must be the old document,
  and the path must hold the new one. If not, nothing is removed. What came out goes
  back to its place, or both texts stay and are named. Whether
  the disk can do such an exchange is tried with two temporary files. If it cannot,
  the run stops before any document is touched, because a text could be lost there.
  During the exchange the old text lies for a moment under the hidden name
  `.lore-NUMBER-N.tmp`. A program that replaces or removes that file in this moment
  can lose the old text or its own. No system can remove a file by its identity, only
  by its name, so a moment stays between the last look at the old file and its
  removal.
- `guard.rs` refuses records of CodeFlow, and a start while another run is
  unfinished. A record is a file in the folder of its kind whose whole name is an
  id, as CodeFlow itself takes it.
- `record.rs` keeps the record of an unfinished run and binds it to its folder.
- `preview.rs` saves what a call read and would write, as names and checksums, and
  compares a later call with it.
- `outputs.rs` writes the files of `lore index`. It exchanges an old output with the
  same one step as `write.rs`, and keeps what another program saved there.

`crates/lore-cli/src/` has one file for each command.

Shaped by ADR-0003 and ADR-0004.
