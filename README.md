# Lore

Lore (`lore`) keeps a folder of Markdown documents in order. Each document says
in a few labels at its top what it is. From these labels Lore checks the
documents and their links, answers questions, lists what comes due and makes an
index. It also searches for private data.

Lore is a standalone, lowest-layer tool. It depends on no other project: never on
CodeFlow, Agent Fleet, the Workstation Kit, cf-acct or agent-ops. Other tools
call Lore, never the reverse. The same files and the same day always give the
same answer. Lore asks no AI, starts no other program and opens no network
connection.

## Status

Lore 0.1.0 is for macOS (Apple silicon) and Linux (x86-64) only. These commands are built:

| Command | What it does | Writes |
|---|---|---|
| [`lore init`](#lore-init) | makes a folder a collection | with `--write` |
| [`lore adopt`](#lore-adopt) | takes over a folder that holds documents already | with `--write` |
| [`lore new`](#lore-new) | makes a document with the labels of its type | with `--write` |
| [`lore set`](#lore-set) | changes single labels | with `--write` |
| [`lore move`](#lore-move) | moves or renames a document and corrects its links | with `--write` |
| [`lore put`](#lore-put) | files a paper from the inbox with a note about it | with `--write` |
| [`lore replace`](#lore-replace) | lets a new document take the place of an old one | with `--write` |
| [`lore find`](#lore-find) | answers questions by label, by date and by words | never |
| [`lore due`](#lore-due) | lists the dates that come due | never |
| [`lore check`](#lore-check) | checks labels, links, dates, style and private data, and repairs links | with `--fix --write` |
| [`lore index`](#lore-index) | makes an index and a manifest | `index.md`, unless `--format` or `--check` is given |
| [`lore privacy`](#lore-privacy) | searches for private data | never |

Windows support waits for a Windows machine to try it on. On Windows, reading,
checking, and creating new documents into existing folders (`lore new --write`)
are implemented, while creating missing folders and every other writing command
(`lore set --write`, `lore move --write`, `lore put --write`, `lore replace --write`,
`lore adopt --write`, `lore check --fix --write`, `lore init --write`, and writing
`lore index` files) are refused before changing anything on disk because Rust's
standard library cannot keep concurrent saves, roll back created folders by
identity, or preserve Windows file access rights.

## Install

Download the release archive for your system and `sha256.sum` from the
[Lore releases page](https://github.com/sathyassn/lore/releases):

- macOS (Apple silicon): `lore-cli-aarch64-apple-darwin.tar.xz`
- Linux (x86-64): `lore-cli-x86_64-unknown-linux-gnu.tar.xz`

Verify the checksum for the archive you downloaded before unpacking (a missing
line stops before unpacking), then put `lore` on your `PATH`:

```text
(tmp=$(mktemp -d) && trap 'rm -rf "$tmp"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-aarch64-apple-darwin\.tar\.xz$' sha256.sum > "$tmp/lore.sum" &&
  shasum -a 256 --check "$tmp/lore.sum" &&
  tar -xJf lore-cli-aarch64-apple-darwin.tar.xz)
# On Linux:
(tmp=$(mktemp -d) && trap 'rm -rf "$tmp"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-x86_64-unknown-linux-gnu\.tar\.xz$' sha256.sum > "$tmp/lore.sum" &&
  sha256sum --check "$tmp/lore.sum" &&
  tar -xJf lore-cli-x86_64-unknown-linux-gnu.tar.xz)
```

Release binaries are not code-signed. Checking `sha256.sum` downloaded from the same
page verifies download integrity only. To build from a verified commit with Rust 1.88
or later, run in the folder of the checkout:

```text
cargo install --locked --path crates/lore-cli
lore --version
```

`--locked` builds with exactly the dependencies in `Cargo.lock`. Cargo puts the
program into its `bin` folder, `~/.cargo/bin` unless configured otherwise; that
folder must be on your `PATH`.

## First run

These two commands run in the folder of the checkout, on test documents that
come with it. The fixed date keeps the result the same on every day. In the first
folder nothing stops (exit `0`), in the second four things do (exit `1`):

```console
$ lore check fixtures/check/links/pass --as-of 2026-06-30
4 documents checked, 0 stop, 0 listed
$ lore check fixtures/journey/before --as-of 2026-06-30
5 documents checked, 4 stop, 1 listed
stops   guide.md:1: source is missing. A guide needs: type, title, date, owner, status, source, last_reviewed
stops   guide.md:12: setup.md#install leads to no heading or name of this form. Write the heading as it is.
stops   old-plan.md: no other document links to this one. Link to it, or name it under entry_points in lore.yaml.
stops   setup.md:1: no labels at the top
listed  notes/today.md:8: last reviewed 29 days ago, a note at most 14. Review it, then set last_reviewed.
```

The examples further down use a copy of the made-up papers of a household. These
lines, also in the folder of the checkout, make that copy:

```console
$ cp -R sets/personal-affairs/examples ~/affairs
$ cp sets/personal-affairs/lore.yaml ~/affairs
$ cd ~/affairs
$ lore check --as-of 2026-12-24
28 documents checked, 0 stop, 0 listed
```

## Your own documents

A **collection** is a folder that holds [`lore.yaml`](#settings-loreyaml), the
settings. `lore init` makes one from a ready set:

```console
$ mkdir ~/papers
$ cd ~/papers
$ lore init --set personal-affairs --write
lore.yaml (new)
contracts/ (new)
insurance/ (new)
bills/ (new)
statements/ (new)
health/ (new)
identity/ (new)
tax/ (new)
AGENTS.md: + - The documents here are kept with Lore. Read `.agents/skills/lore/SKILL.md` before you write or change one, and run `lore check` afterwards.
.claude/skills/lore/SKILL.md (new)
.agents/skills/lore/SKILL.md (new)
Wrote lore.yaml (set personal-affairs), 7 folders, 1 line in AGENTS.md, the skill.
No Git here: nothing can block. The daily list comes from lore check and lore due.
$ lore new bill 'Electricity for November' --date 2026-12-08 --write
Wrote bills/2026-12-08-electricity-for-november.md (type bill; to fill in: progress).
$ lore set bills/2026-12-08-electricity-for-november.md progress=open due=2026-12-29 --write
bills/2026-12-08-electricity-for-november.md:5: progress: -> progress: open
bills/2026-12-08-electricity-for-november.md: + due: 2026-12-29 (new line 6)
Changed 2 lines in 1 document, 0 other bytes.
$ lore check
2 documents checked, 0 stop, 0 listed
$ lore find --type bill --where 'progress=open'
1 of 1 document of the type bill match, 1 shown.
Electricity for November | progress open | bills/2026-12-08-electricity-for-november.md
```

Every command that writes documents works in this way:

- **Without `--write` it only shows** what it would write. The same call with
  `--write` does it.
- **To write exactly what you have seen,** add `--save-preview FILE` to the first
  call and `--preview FILE --write` to the second. If anything has changed in
  between, Lore writes nothing.
- **No new file replaces an existing one,** whether `init`, `adopt`, `new`, `move`,
  `put` or `replace` makes it. If one of the files cannot be written, nothing is
  written.
- **There is no undo.** Save the earlier state first, for example in Git.

## Update and undo

- **Update:** `git pull` in the checkout, then the install command again. Read
  [`CHANGELOG.md`](CHANGELOG.md) for changes that need action.
- **Back to an earlier version:** `git checkout <commit>` in the checkout, then
  the install command again.
- **Remove:** `cargo uninstall lore-cli`. Lore stores no settings or data
  outside the files you name; `lore.yaml`, your documents and generated files
  stay.
- **Undo a generated index:** delete the index and the manifest, or restore
  their earlier version from your version control. Lore keeps no copy of a
  file it replaces.

## Output errors

Every command, `--help` and `--version` included, exits `2` when its output
cannot be written, for example on a full disk. What did arrive may then be cut
off. When this happens to the last line of a command that writes, the files are
already in place. A closed pipe, as in `lore check | head -1`, is not an error:
the command prints no message and exits as it would have without the pipe.
Known limit: Lore does not notice a standard output that is closed before the
start (`>&-`) or open only for reading; it then behaves as with `/dev/null`.

## `lore init`

Puts settings and rules into a folder: `lore.yaml` from a ready set, the folders
of its types, one line in `AGENTS.md`, and a skill for Claude and Codex.

```text
lore init [FOLDER] --set NAME [--save-preview FILE | --preview FILE] [--write]
lore init [FOLDER] --moved [--set NAME] [--save-preview FILE | --preview FILE] [--write]
```

- The sets are `technical-project`, `personal-project`, `personal-affairs`, and
  `codeflow` for a project that CodeFlow manages. For the last one `lore.yaml` holds
  only `extends: codeflow` and no copy.
  [`sets/README.md`](sets/README.md) describes them.
- Whatever is there already stays. In a folder that is a collection already, init
  changes nothing. It makes no collection inside another one.
- If the path leads through a symbolic link, the first line names the real folder.
  A folder whose path holds a line break or another control sign is refused.
- In a Git repository the line for `AGENTS.md` goes to the top of the repository,
  and `.gitignore` in the collection gets the line `/index.md`, unless a person
  wrote that file.
- In a project of CodeFlow it writes only `lore.yaml`.
- If a run stops in the middle, the same call finishes it. `--moved` finishes it
  after the whole folder was moved. See [Unfinished runs](#unfinished-runs).

**The Git hook.** Lore never writes a hook. In a repository `lore init` prints the
line for one. For a collection `docs` it is:

```text
git diff --cached --quiet --relative=docs/ || { git diff --cached --name-only --no-renames -z --relative=docs/ | (CDPATH= cd -- ./docs && xargs -0 git diff --quiet --) || { echo 'lore: a staged file is not as it lies in the folder, and Lore checks the folder. Stage it again with git add, or set the rest aside with git stash --keep-index, then commit again.' >&2; exit 1; }; git diff --cached --name-only --no-renames -z --relative=docs/ | (CDPATH= cd -- ./docs && xargs -0 lore check --changed --) || exit 1; }
```

Lore reads the files as they lie in the folder, and Git commits them as they are
staged. So the line first asks Git whether each staged file is the same in the
folder. If one is not, it stops the commit and says how to stage it again.
A hook file that calls Lore but may not be run is named as such.

Known limits: if the copy in the folder is saved after that comparison, Lore
checks the saved copy, and staged content that Lore never read can pass into the
commit. `lore init` knows its own hook by a piece of text, so a hook line that
only mentions Lore can be taken for it.

## `lore new`

Makes a document of a type in `lore.yaml`, in the folder of that type, with every
label that the type needs.

```text
lore new TYPE TITLE [--date YYYY-MM-DD] [--name NAME] [--save-preview FILE | --preview FILE] [--write]
```

```console
$ cd ~/affairs
$ lore new contract 'Garden: rent' --date 2026-12-20
Title "Garden: rent" -> garden-rent.md
Would write contracts/garden-rent.md (type contract; to fill in: provider).
preview, nothing written yet. Run again with --write.
```

- The name of the file comes from the title: small letters, digits and hyphens, at
  most 80 signs. `--name` gives another one. Where the type asks for it, the name
  begins with the day or month of `--date`.
- A name that exists is refused, also if it differs only in capitals. So are names
  that Windows reserves, such as `con`.
- A document that would be larger than `max_file_bytes` is not made, because Lore
  could not read it again. `lore set` refuses such a change too.
- If the title holds a private value, Lore does not print the title again. The name
  of the file can still hold a changed form of it. Give another one with `--name`.

## `lore set`

Changes labels at the top of documents. Every other byte stays as it is.

```text
lore set FILE... [LABEL=VALUE]... [--rename OLD=NEW]... [--save-preview FILE | --preview FILE] [--write]
```

```console
$ cd ~/affairs
$ lore set insurance/car.md ends=2028-03-31 cancel_by=2028-02-28
insurance/car.md:5: ends: 2027-03-31 -> 2028-03-31
insurance/car.md:6: cancel_by: 2027-02-28 -> 2028-02-28
Would change 2 lines in 1 document, 0 other bytes.
preview, nothing written yet. Run again with --write.
$ lore set bills/2026-12-08-electricity.md progress=done --write
bills/2026-12-08-electricity.md:5: progress: open -> done
Changed 1 line in 1 document, 0 other bytes.
```

- `LABEL=` removes a label. `tags+=storage` adds one entry to a list, and
  `tags-=storage` removes it. `--rename OLD=NEW` keeps the value and may be used
  without `LABEL=VALUE`. Behind `--`, every argument is a file, including names
  with `=` or a leading `-`.
- A value that `lore check` would stop at is refused, and so is a label that the
  type does not have. This includes a path in `about`, `replaced_by` or `resource`
  that leads to no file. One faulty document stops all of them.
- If another program saves a document while Lore writes it, that text stays in its
  place and Lore stops. If two texts were saved, both are kept, one of them as
  `NAME.lore-aside`, and Lore names both.
- A private value in an old line is hidden, so it can be removed without being
  printed.
- Records of CodeFlow (its tasks, specs, epics and feedback) are never written.
  A record is a file in the folder of its kind whose whole name is an id, such as
  `TSK-012.md`. Another file there, such as `notes.md` or `TSK-012-battery.md`, can
  be changed, and so can a record of a decision in `docs/decisions/`.

Known limits:

- `type=NAME` names the labels that the new type needs and the document lacks,
  but writes the change all the same. With the default `enforce`, `lore check`
  then stops until they are given; with `enforce: list` it only lists them.
- Lore protects against mistakes and against other programs that save at the
  same moment. It does not protect against somebody who deliberately exchanges
  its temporary names in the user's own folder.
- Directly before Lore removes an old file, it moves it to a name of its own and
  reads it once more there. A text that a program which holds the file open has
  saved into it since stays, and the message names where. A save in the very
  same moment as the removal is still lost.
- After the exchange Lore compares the rights, the owner, the group and the
  other attributes of the old file with those the new one got, and puts the old
  file back if they changed. On macOS it cannot read the access list there, so an
  access list given in the moment before the exchange is lost.
- Lore exchanges the old and the new file in one step. On a disk that cannot do
  that, for example some USB sticks and network disks, `lore set` stops and touches
  no document. It tries this with files of its own, which it removes again. New
  files need a disk with hard links.
- On macOS the new file is a clone of the document, so its access list and its
  other attributes come along. On a disk that cannot clone, `lore set` stops
  before it replaces anything. On Linux it stops for a document with an access
  list or attributes of its user, as a new file would not have them, and the new
  file takes no access list from the default list of its folder.
- If the rights or the access list of a document change after Lore made its copy,
  Lore sees it right before the exchange, stops and leaves the document as it was.
- Lore looks at a file one last time right before it exchanges or removes it. A
  change in the moment between that look and the step itself can be lost.
- A document whose access list forbids to remove it is not replaced. The copy that
  Lore made of it has the same list and cannot be removed either: it stays beside
  the document, and the message names it.
- While Lore exchanges a document, the old text lies for a moment under the hidden
  name `.lore-NUMBER-N.tmp`. A program that replaces or removes that file in this
  moment can lose the old text or its own.
- If somebody moves a folder out of the collection while a command reads it, Lore
  reads it to the end, with what is in it by then. A file that is put or changed
  there after the move can also appear in the answer.
- A run that is killed leaves each document whole, old or new. A hidden file
  `.lore-NUMBER-N.tmp` may stay beside it. It can hold a text that another program
  saved in that moment, so look into it before you delete it.
- The new file has the permission bits of the old one, not its owner. The access
  list and other attributes are kept on macOS only.
- Files are written through to the disk, but nobody has tested a power cut.

## `lore move`

Moves or renames one document and corrects every link to it and out of it.

```text
lore move OLD NEW [--leave-broken] [--save-preview FILE | --preview FILE] [--write]
```

```console
$ cd ~/affairs
$ lore move insurance/car.md insurance/car-2026.md
move insurance/car.md, car.pdf -> insurance/car-2026.md, car-2026.pdf; 3 links in 2 documents change
insurance/car-until-2026.md:17: car.md -> car-2026.md
insurance/car.md:10: resource: car.pdf -> resource: car-2026.pdf
insurance/car.md:17: car.pdf -> car-2026.pdf
Not changed: 1 place that is no link (insurance/car.md:17).
preview, nothing written yet. Run again with --write.
```

- `NEW` is the whole new name, with its folder. That folder must be one of the type,
  one under `matters`, or the inbox, or lie one level below such a one.
- The files that the label `resource` names go along if they lie in or below the
  folder of the note. One with the name of the document gets the new name. If another
  note needs one of them, nothing is moved.
- Links are corrected in every Markdown file of the collection, and so are the labels
  `about`, `replaced_by` and `resource`. Code blocks and other files stay as they are.
  The preview names the places in them.
- Lore may not write excluded files, files around the collection, records of CodeFlow
  and addresses of a website. If a link there would break, the move stops and names it.
  With `--leave-broken` it goes on.
- If the run stops in the middle, the same call finishes it. See
  [Unfinished runs](#unfinished-runs).
- Exit `0`: done or shown. `1`: done or shown, and links are broken. `2`: refused or
  not finished.

The limits of [`lore set`](#lore-set) hold here too. A new document needs a disk with
hard links, and a file that goes along must stay on its disk. Known limit: if another
program edits the new copy after it is in place and before `lore move` has finished the
links, `lore move` removes the source, keeps the changed text and ends with an error
that names the changed copy.

## `lore adopt`

Takes over a folder that holds documents already. It shows folder by folder what is
there and which type it proposes, adds the labels `type`, `title` and `date` where they
are missing, and writes a note for each PDF, photo or office file that has none.

```text
lore adopt [PATH]... [--type TYPE] [--all] [--save-preview FILE | --preview FILE] [--write]
```

1. Make the folder a collection with `lore init` and give each type its folder in
   `lore.yaml`. With `enforce: list`, missing labels do not stop `lore check`
   meanwhile. Private data still does.
2. Run `lore adopt` and read the overview. Then run it with `--write`.
3. Give the labels that are still missing with [`lore set`](#lore-set). Documents
   without a type get it with a call that names them:
   `lore adopt plan/roadmap.md plan/battery.md --type plan --write`.

- A folder is sure if `lore.yaml` names it for one type and nothing in it speaks for
  another one. Only there Lore writes without `--type`. A folder that holds several
  types is never labelled as a whole.
- Every line that is there stays byte for byte, also a label without a value. Labels
  with other names, such as `superseded_by`, are named with the call that renames them.
- The title is the first heading, or else the name of the file. A date comes only from
  a file name that begins with a day, with no letter or digit behind it. Lore never
  guesses one.
- No private value gets into a new label or note. A file with one in its name gets no
  note until it is renamed.
- Nothing is moved. For documents outside the folder of their type, the `lore move`
  calls are shown. A folder under `also_in` and a matter are right places too.
- Left alone: pages under `without_labels`, records of CodeFlow, papers in the inbox,
  documents whose labels cannot be read, and two names that differ only in capitals.
- If the run stops in the middle, every file is whole, and the same call goes on.
- Exit `0`: done or shown. `2`: refused, not finished, or a file or folder that could
  not be read. A document whose labels cannot be read or changed is listed and gives
  `0`. `lore check` stops at labels that cannot be read.

The limits of [`lore set`](#lore-set) hold here too. A new note needs a disk with hard
links.

## `lore put`

Files a paper: the file moves to the folder of its type and gets a note with its labels.

```text
lore put FILE... --type TYPE --name NAME [LABEL=VALUE]... [--folder DIR]
         [--save-preview FILE | --preview FILE] [--write]
lore put FILE.md [--type TYPE] [--name NAME] [--folder DIR]
         [--save-preview FILE | --preview FILE] [--write]
```

```console
$ mkdir ~/scans
$ cp sets/personal-affairs/lore.yaml ~/scans
$ cd ~/scans
$ mkdir inbox
$ echo "a scan" > inbox/scan-0412.pdf
$ lore put inbox/scan-0412.pdf --type insurance --name car date=2027-04-01
move inbox/scan-0412.pdf -> insurance/car.pdf; write insurance/car.md
insurance/car.md: + type: insurance
insurance/car.md: + title: Car
insurance/car.md: + date: 2027-04-01
insurance/car.md: + resource: car.pdf
insurance/car.md: ends is missing. An insurance needs: type, title, date, ends.
preview, nothing written yet. Run again with --write.
```

- Lore copies and hashes the paper without reading labels from inside it. The
  call gives the type, the name and the labels (`LABEL=VALUE`, or `LABEL+=ENTRY`
  for one entry of a list). Without `title=` the title comes from the name.
- Several files make one paper with one note. The first gets the name, the others
  `NAME-annex-1`, `NAME-annex-2` and so on, in the order of the call.
- A file may lie outside the collection. It leaves its old place all the same.
- A label that the type needs and that is missing is named, and `lore check` stops on
  it. If a label is wrong, nothing is moved.
- A paper is refused if the collection holds a file with the same content outside the
  inbox, or if a note names it already. Move that note with
  [`lore move`](#lore-move). Links to the old place are named and stay as they are.
- A Markdown document needs only `lore put FILE`. It has its labels, goes to the folder
  of its type, and gets another name with `--name`. In the collection its links are
  corrected as by `lore move`; from outside it is copied as it is.
- The old file goes last: after Lore has read the new one again and written it through
  to the disk, and only if it is still the file that was copied and the new one is still
  its copy. If somebody saved another one at either place, both stay. If the run stops
  in the middle, the same call finishes it. See [Unfinished runs](#unfinished-runs).
- The new file has the rights of the old one and, on macOS, its access list. It does
  not keep the owner and the dates of the old file. After an interrupted put, the
  finished run can leave the new file with rights for the owner only (`0600`).
- A key or token in an argument is refused.
- A file larger than 64 MiB is refused with its name, size and the limit, and nothing
  is written.
- Exit `0`: done or shown. `2`: refused or not finished.

## `lore replace`

Lets a new document take the place of an old one. The old one stays with its text and
names its successor.

```text
lore replace OLD NEW... --name NAME [--type TYPE] [LABEL=VALUE]... [--folder DIR]
             [--save-preview FILE | --preview FILE] [--write]
lore replace OLD NEW.md [--type TYPE] [--folder DIR]
             [--save-preview FILE | --preview FILE] [--write]
```

- A new paper is filed as [`lore put`](#lore-put) does it, with the same promise about
  the old file. Its type comes from the old document, unless the call gives another
  one. No other label does.
- A new Markdown document must be filed already. Then only the old one changes.
- The old one gets the label that `lore.yaml` sets for a successor, `replaced_by` by
  default. If its type has a status, it also gets the word for a document that no
  longer holds.
- An old document that names a successor already is refused, and so is a replacement
  that would lead in a circle.
- Links to the old document stay as they are. The command counts them, and `lore check`
  lists them.
- If the run stops in the middle, the same call finishes it. See
  [Unfinished runs](#unfinished-runs).
- Exit `0`: done or shown. `2`: refused or not finished.

## `lore find`

Answers questions about a collection by label, by words, or by both.

```text
lore find [WORDS...] [--type TYPE]... [--where 'LABEL=WORD' [--or-missing]]... [--missing LABEL]...
          [--LABEL-before DAY] [--LABEL-after DAY] [--all] [--limit N]
          [--as-of YYYY-MM-DD] [--folder DIR] [--format text|json] [--hide-paths]
```

```console
$ cd ~/affairs
$ lore find --type insurance --ends-before 2027-06-01 --as-of 2026-12-24
3 of 4 documents of the type insurance match, 3 shown. 1 has ended already.
Car insurance | ends 2027-03-31 | insurance/car.md
Insurance for damage we cause to others | ends 2026-12-31 | insurance/damage-to-others.md
Travel insurance | ends 2027-05-09 | insurance/travel.md
1 has ended already. Show it with --all.
$ lore find garage repair --as-of 2026-12-24
2 of 28 documents match "garage repair" (1 with both words, 1 with one), 2 shown.
Repair of the car | bills/2026-11-17-car-repair.md:14: # Repair of the car
Car insurance | insurance/car.md:20: - The first 300.00 USD of a repair are ours to pay.
```

- `--where 'LABEL=WORD'` asks for a label. Dates and numbers also take `<`, `<=`,
  `>` and `>=`. Keep the quotes, because the shell takes `<` and `>` for itself.
  `--where 'about.progress=done'` asks the document that `about` names.
- `--or-missing` after a `--where` also takes documents without the label;
  `--missing LABEL` takes only those.
- Every date label has short forms `--LABEL-before DAY` (for `--where 'LABEL<DAY'`)
  and `--LABEL-after DAY` (for `--where 'LABEL>DAY'`), writing `_` as `-`, such as
  `--ends-before 2027-06-01` and `--cancel-by-before 2027-03-01`.
- Words are searched in titles, tags, headings, text and the names of the files
  that a note describes. `gebuehr` and `gebuhr` both find `Gebühr`. A phrase in
  double quotes `"..."` matches the exact sequence of words, and compound terms
  such as `4.3.0` match whole first. The text inside a PDF is not searched.
- The first line says how many documents match. The last lines say what is not in
  the answer: replaced, ended, not labelled yet, not read. `--all` shows replaced
  and ended documents too.
- The answer shows text of the documents, private values too. `--hide-paths` hides
  the paths of the documents, values that are paths, and in any other text
  everything from the start of an absolute path to the end of that text.
- 20 documents are shown unless `--limit` says otherwise. `--format json` gives the
  same as `lore-find/v1`.
- Exit `0`: everything was read. `2`: something could not be read or compared, or
  the question is wrong.

## `lore due`

Lists the dates in the labels that come due, the nearest first. What is overdue
stands at the top.

```text
lore due [--within TIME] [--all] [--labels] [--as-of YYYY-MM-DD] [--folder DIR] [--format text|json] [--hide-paths]
```

```console
$ cd ~/affairs
$ lore due --within 90d --as-of 2026-12-24
as of 24 Dec 2026
overdue since 20 Dec 2026: Dentist, visit in December (bills/2026-12-04-dentist.md)
Insurance for damage we cause to others: ends 31 Dec 2026 (insurance/damage-to-others.md)
Internet at home: cancel by 31 Jan 2027 (contracts/internet-at-home.md)
Internet at home: ends 28 Feb 2027 (contracts/internet-at-home.md)
Eye test: due 28 Feb 2027 (health/2025-02-11-eye-test.md)
Car insurance: cancel by 28 Feb 2027 (insurance/car.md)
2 have ended. Show them with --all.
```

- `--within` takes days, weeks or months: `90d`, `12w`, `3m`. Without it, it is 90
  days. The last day belongs to it.
- `--labels` says which labels count for each type. The settings decide:
  `due_labels` names them, and `max_age_days` adds `last_reviewed` with that many
  days. A review that is late is shown as `review overdue since`. What could not be
  read is named here too, with exit `2`.
- Left out are documents that are done, dropped, replaced or no longer hold. What
  has ended is counted in one line; `--all` shows it.
- Today is the day in UTC. `--as-of` asks for another day.
- `--format json` gives the same as `lore-due/v1`. `--hide-paths` works as in
  `lore find`.
- Exit `0`: everything was read. `2`: something could not be read, or the call is
  wrong.

## `lore check`

Checks the labels, links and dates of a collection, on request also its style, and
searches it for private data. It opens no network connection, and it writes only with
`--fix --write`.

```text
lore check [PATH] [--style] [--as-of YYYY-MM-DD] [--format text|json] [--config FILE] [--hide-paths]
lore check --changed FILE... [--style] [--as-of YYYY-MM-DD] [--format text|json] [--config FILE] [--hide-paths]
lore check [PATH | --changed FILE...] --fix [--accept FILE:LINE=TARGET]... [--as-of YYYY-MM-DD] [--config FILE] [--save-preview FILE | --preview FILE] [--write]
```

- Lore takes the nearest `lore.yaml` from `PATH` (default: the current folder)
  upwards, but not above your home folder. With `--config` it uses that file and
  takes `PATH` itself as the collection.
- `PATH` may also be one document. Its links are looked up in the whole collection.
- `--as-of` defaults to today in UTC. Pass it in CI so that results do not change
  with the calendar.
- A **fault** stops: exit `1`. A **hint** is only listed.
- Exit `0`: nothing stops. `1`: a fault. `2`: wrong call or settings, an output
  error, or something Lore could not read, even if nothing else was found.
- A folder that still has `lore.json` is refused with exit `2`. Write the settings
  into `lore.yaml`, then remove `lore.json`.

`--changed` is for a hook, which passes in the names of the changed files, seen
from the current folder. Lore starts no Git itself. It checks these documents, and
every document with a link that a deleted or moved file broke. Without names it
ends with exit `2`. Known limits:

- It does not show what a change breaks elsewhere in another way, such as a link
  to a renamed heading. `lore check` for the whole folder does.
- Lore reads the files as they lie in the folder, not as they are staged in Git.
  The line that `lore init` prints for a hook stops when the two differ.
- After a symbolic link to a folder, `..` goes up from the target of the link.
  `--changed` goes by the text of the path there and can miss a link that a
  deleted file broke.
- A changed `lore.yaml` among the names gives the full report. When `lore.yaml`
  is a link, neither a change of the link itself nor of the file it leads to
  surely does; run `lore check` for the whole folder then.

`--style` lists what is wrong with the style of a document, for one run:

- The first heading is not the title, or another heading has level 1 too.
- A heading leaves out a level, such as one of level 4 below one of level 2.
- Nothing stands below a heading.
- A code block names no language.
- A section is missing that the type needs (`sections` in `lore.yaml`).

`checks: {style: list}` in `lore.yaml` asks for the same in every run, and with
`{style: stop}` each of these is a fault. `--style` does not weaken `stop`. Pages
that `without_labels` names and records of CodeFlow are left out.

`--fix` shows, for each link that leads nowhere, the files of the collection with
the name in it (and holding its heading, when the link names one). Such a file is a
candidate, not a fact: it may be another document
of the same name. So Lore changes a link only if `--accept` names its place and its
target, and shows the call to copy:

```text
guides/index.md:12: car.md not found. Candidate: insurance/car.md. Repair with: lore check --fix --accept guides/index.md:12=insurance/car.md --write
```

- Without `--write` it only shows the change.
- If several files fit, it names them and changes nothing. Correct such a link by
  hand. The same holds for an address of a website and for a record of CodeFlow.
- Everything else that stops `lore check`, such as private data or a missing label,
  has its `stops` line too. Hints are not shown, so `--fix` refuses `--style`.
- The exit status is that of `lore check`, without the links that `--accept` repairs or
  would repair. `0`: nothing stops. `1`: a broken link is left, or another fault, or
  private data. With `enforce: list` only private data still gives `1`. `2`: refused,
  not finished, or something could not be read.
- If the run stops in the middle, every document is whole, old or new, and the same
  call finishes it.

### Settings: `lore.yaml`

```yaml
labels:
  status: {form: word, words: {draft: Not yet., stable: It holds., deprecated: Not any more.}}
  last_reviewed: {form: date}
  tags: {form: list of words}
always_optional: [tags]
types:
  guide:
    folder: guides
    required: [status, last_reviewed]
    max_age_days: 90
exclude: ["drafts/**"]
```

Every `.md` and `.markdown` file of the collection is a document unless `exclude`
names it. Every document needs `type`, `title` and `date`. Only `types` is
required, with at least one type; an unknown key is an error with its line.

| Key | Meaning | Default |
|---|---|---|
| `types` | The types. Each may have `folder`, `also_in`, `required`, `optional`, `allowed`, `max_age_days`, `due_labels`, `sections`, `file_name` (`day`, `month`, `plain`, `id`), `by_folder`, `owner`, `successor`, `purpose` and `differs` | required |
| `set` | Name of the ready set that the file was made from | none |
| `extends` | The [ready set or file](#build-on-a-ready-set) that these settings build on | none |
| `labels` | The labels with their `form`: `word`, `text`, `date`, `number`, `path`, `list of words`, `list of ids`; also `meaning` and `words` | none |
| `always_optional` | Labels that every type may carry | none |
| `tag_list` | The tags in use, as a list or a map with each tag's meaning | any tag |
| `exclude` | Paths that Lore leaves out. A path left out here is not checked for private data either. | none |
| `without_labels` | Pages without labels; only their links and private data are checked | `README.md`, `AGENTS.md`, `CLAUDE.md`, `CHANGELOG.md` in every folder |
| `entry_points` | Documents that need no link to them. With the set codeflow a decision needs none either, because decisions name each other by the id | `README.md`, `index.md` at the top |
| `matters`, `inbox` | Folders where documents of every type may lie. The inbox is for papers that wait to be filed | none, `inbox` |
| `note_for` | Endings of [files that need a note](#files-with-notes) | pdf, jpg, jpeg, png, heic, tif, doc, docx, xls, xlsx, csv, odt, pptx |
| `index` | Whether the index is meant to be committed in Git: `local` or `committed` | `local` |
| `enforce` | `block`, or `list`: faults are shown as `would stop` and do not stop. Private data and an [unfinished run](#unfinished-runs) stop all the same | `block` |
| `checks` | `orphans`, `unlabelled`, `without_note` and `style`: `off`, `list` or `stop` | `list`; for `style`, `off` |
| `max_file_bytes` | A larger file is not read | 16 MiB |
| `addresses` | [Website addresses](#website-addresses) that stand for files of the collection | none |
| `heading_space` | What a space becomes in the address of a heading: `-` or `_` | `-` |
| `privacy` | What `lore check` and `lore privacy` [allow](#lore-privacy): `allow`, `off`, `allow_emails`, `allow_private_ips`, `allow_paths` | none |

Path patterns match the whole path inside the collection: `*` and `?` stay in one
folder, `**` spans folders, and `[a-z]`, `[!a-z]` and `{a,b}` work.

`successor` says how a document names the one that has taken its place: the
`label`, its `form` and the `closing_word` of `status`. With the form `path` the label
holds a path, with `id` the label `id` of another document of the same type. A
document counts as replaced only if each successor that it names was found.

`lore.yaml` may be a symbolic link to another file of the collection, but not to
one outside. `lore privacy` takes no link in its place. A named pipe or a device is
refused, so `--config <(command)` does not work.

### Build on a ready set

```yaml
extends: codeflow
types:
  guide:
    max_age_days: 90
```

`extends` names a ready set, or a file of the collection such as
`.codeflow/lore.yaml`, which may name a set itself. There are at most three layers,
and the nearer one wins for each key.

- Lists are replaced as a whole. Only `exclude`, `without_labels` and the four allow
  lists of `privacy` add up. An entry of a lower layer in these lists cannot be taken
  away.
- A type or label without a value is taken away.
- A report names the layer of a rule: `(rule from the set codeflow)`.
  `lore check --format json` shows the joined lists under `settings`, each entry with
  the layer it comes from in `rule_from`.

These keys of a type are meant for such a set:

| Key | Meaning | Example |
|---|---|---|
| `by_folder` | `true`: a document in the folder of the type has this type without the label `type` | `minutes: {folder: docs/minutes, by_folder: true}` |
| `owner` | `CodeFlow`: the files that CodeFlow reads as records, such as `TSK-012.md`, belong to it. Lore finds them, checks their links, their type and private data, and never changes them. Only for `task`, `epic`, `spec`, `feedback` and `decision` | `task: {folder: project-management/tasks, by_folder: true, owner: CodeFlow}` |
| `file_name` | `id`: the name begins with an id, such as `ADR-0007-words.md` | `decision: {folder: docs/decisions, file_name: id}` |

[`sets/codeflow/README.md`](sets/codeflow/README.md) explains the set with examples.

### Files with notes

Lore does not read inside a PDF, a photo or a Word file. A note beside the file,
such as `car.md` for `car.pdf`, holds its labels and what you will search for. For
several files, or files with other names, name them in the label `resource`:
`resource: [car.pdf, back.jpg]`. `lore check` lists each file that has no note. A
picture that a document shows needs none.

Papers in the folder `inbox` are listed only after 7 days, by `lore check` and at the
end of `lore due`. Lore counts from the last change of the file's entry on this disk.
The days begin anew if you edit the file or restore it from a backup or from Git. If
you move a whole folder into the inbox, its files may be listed at once. On Windows
Lore counts from the later one of creation and last change.

### Checks

| Check | Faults | Hints |
|---|---|---|
| frontmatter | The labels cannot be read, or one stands twice | |
| labels | A label the type needs is missing; a wrong form or word; an unknown type; a path that leaves the collection | An unknown label or tag; a label the type does not have; `replaced_by` without the closing word in `status` |
| freshness | `last_reviewed` lies in the future | `last_reviewed` is older than `max_age_days` |
| files | An [unfinished run](#unfinished-runs); a file whose name fits two notes | Another folder or form of name than the type has; two names that some disks take for one; a [file without a note](#files-with-notes); a paper that lies in the inbox for more than 7 days |
| links | A link, heading or page name that leads nowhere; two notes for one file; documents that replace each other in a circle | Links to a replaced document; block marks (`^`), which are not checked; website addresses that no setting maps; a symbolic link out of the collection |
| orphans | | No other document links to this one |
| style | With `style: stop`, what is a hint otherwise | With `--style` or `style: list`: the title, headings, code blocks and the sections of the type |
| privacy | Private data, also in names | |

Documents without labels are counted in one line, "Not labelled yet". Lore never
follows symbolic links to documents and skips `.git` folders. If a document, or a
folder above it, is exchanged for a link while Lore reads, nothing is read through
that link. The document or folder is named as not read, with exit `2`.

Which links are checked:

- Inline, image and reference-style links, `[[wikilinks]]`, and `href` and `src` in
  HTML, all outside code. URLs with a scheme (`https:`, `mailto:` and so on) are
  skipped unless `addresses` maps them.
- Relative targets begin in the folder of the document; a leading `/` means the top
  of the collection. A target outside the collection must exist in the repository
  that holds it; Lore does not open it. Without a repository the link is listed.
- Only a folder may have a closing slash. Capitals must match.
- `#anchor` must match a heading as GitHub writes it (repeats take `-1`, `-2`), a
  `{#name}`, an `id` or an `<a name>`.
- `[[Name]]` matches a file name with or without its ending, or the last parts of a
  path such as `[[area/topic]]`. Capitals do not matter unless two files fit; then
  the exact spelling decides. A Markdown page comes before another file of the same
  name. In `[[Name#Heading]]` the heading is checked.
- The labels `about`, `replaced_by` and `resource` are checked too. `resource` may
  be a list. A path stands there as it is, without `%20`. A web address is skipped.

### Website addresses

```yaml
addresses:
  - begins: /docs/css
    folder: web/css
    lower_case: true
    index: index.md
    replace: {":": _colon_}
```

With this entry `/docs/css/Color#syntax` stands for the heading `syntax` in
`web/css/color/index.md`. `begins` may also hold a host, such as
`docs.example.org/css`. Of several entries that fit, the one with the longest
beginning counts. An entry may have its own `heading_space`. Lore only looks in the
folder and never asks the network.

An address with a slash in front names a file if it ends in `.md` or its first
folder exists. Other addresses that no entry maps are counted in one line and do
not stop.

### Report

One line stands for each fault and hint. It begins with `unread`, `stops`,
`would stop` or `listed`, followed by file, line and what to do. `--hide-paths`
prints `path#<first 12 hex digits of SHA-256>` in place of file names and link
targets. A private value in a name or a message is shown as `[hidden]`, unless
`privacy: off` switches its kind off.

`--format json` prints `lore-report/v2`: `schema`, `as_of`, `paths`, `enforce`,
`summary`, `findings`, `not_labelled` and `not_read`. Each finding has `level`
(`fault` or `hint`), `check`, `code`, `path`, `message` and, where there is one,
`line`. The same files and `--as-of` give the same bytes.

## `lore index`

Writes `index.md` at the top of the collection: one row for each document, with
its type, title, state or date, and links to the note and its files. A replaced
document stands under "Replaced" with its successor. What has no labels or no note
yet stands under "Not labelled yet". A file that the settings exclude is not named,
only counted in the row of the note that names it.

```text
lore index [PATH] [--as-of YYYY-MM-DD] [--format markdown|json] [--config FILE] [--output PATH] [--manifest FILE] [--check] [--hide-paths]
```

- Exit `0`: everything was read, also if documents have faults. `1`: `--check`
  found an index that is missing or out of date. `2`: something could not be read,
  the run of another command is not finished, wrong call or settings, or an output
  error.
- Faults do not stop the index. It says how many `lore check` finds, and names them
  on standard error. Two are not counted: private data, and a `last_reviewed` in
  the future, because that depends on the day. The index, the manifest and the
  message say so also when the number is 0. What could not be read is named under
  "Could not be read".
- While the run of another command is [not finished](#unfinished-runs), Lore makes
  no index and leaves the old one.
- Without `--output` and `--manifest` it writes `index.md` at the top of the
  collection. `--format markdown` or `--format json` prints instead and writes
  nothing.
- The first line holds the day and the numbers of documents and files. If nothing
  else changed, the file stays as it is, and `--check` leaves this line out.
- In a Git repository the index is not meant to be committed, because branches would
  conflict in it. `index: committed` in `lore.yaml` changes this.
- `--output DIR` writes (or `--check`s) both `DIR/index.md` and
  `DIR/manifest.json` (pass `--format markdown` or `--format json` to select
  only one). `--output FILE.md` writes Markdown, `--output FILE.json` writes
  the manifest, and `--manifest FILE` sets the manifest file path explicitly.
- The types follow `lore.yaml`. The title is the label `title`, else the first
  heading, else the file name.
- The links count from the place of the index, also with `--output` in another
  folder. A place that shares no folder with the collection is refused, because the
  links would hold its full path. A printed index counts from the top of the
  collection.
- An index or manifest inside `PATH` is not a document, for `lore index` and
  `lore check` alike: it is not counted, needs no labels, and its links do
  not save a document from being an orphan. Documents may link to it. For
  `lore index`, such a link is valid before the first run has written the file;
  `lore check` reports it until then. `lore privacy` scans a generated index
  like any other Markdown file.
- A file counts as generated only if its whole content has the form that
  `lore index` writes now or wrote before, and its numbers fit its entries, in a
  manifest also for each type. The first line of an index or the `schema` field
  of a manifest alone is not enough. An index with an added line, or a manifest
  with an added field or a `sha256` that is not 64 lowercase hexadecimal digits,
  is an ordinary file: it is checked like any document, and `lore index` does not
  replace it. An edit that keeps the form, such as another
  title, is overwritten at the next run.
- An empty file that an interrupted run left counts as an output only for a run
  that names it; `lore check` checks it like a document. An index above
  `max_file_bytes` is reported as not read by later checks.
- An output must be missing, empty or a generated file, inside and outside
  `PATH`. `lore index` exits `2` and keeps any other file. It does the same for
  an output that is a symbolic link, a read-only file or not a regular file. To
  use the place of such a file, move or delete the file first.
- An output below an ordinary file is refused before the documents are read. An
  existing output larger than 64 MiB is refused without reading it whole; `lore
  index` exits `2`, names the file and the limit, and writes nothing. A foreign
  output above the limit can also end with `1` under `--check`.
- At the start, `lore index` checks for symbolic links, for outputs that are not
  regular files and for files that are not empty and that it does not recognize
  as its own. An empty file is replaced, whoever made it. Whether it can write an
  output is checked only after the scan, before any content is written. Right
  before an existing output is replaced, all of this is checked again, through
  the folder that `lore index` opened, and it must still be the file found at
  the start (same disk and file number); otherwise the run exits `2`.
- An existing output that disappears during the run is written as a new one. A
  new output needs a disk with hard links: without them it is not written and
  the run exits `2`. A file that appears at its place during the run is kept,
  and the run exits `2`.
- Below the collection, and below the folder where the command runs, `lore
  index` follows no link on the way to an output: it refuses such a link with
  its name and exits `2`. Those two folders may lie behind a link themselves.
  The folder of an output outside both is opened as it is named.
- `lore index` opens the folder of each output once, before it first looks at
  the output and before the documents are read. That first look, and every file
  it makes, puts in place or removes, goes through that folder, whatever takes
  its path meanwhile. A folder that is still missing is made later, inside the
  one that was opened. An existing output is exchanged with the new one in one
  step. The old output goes only if what came out is the file and the text that
  were checked and the place holds the new output. If another program saved
  there meanwhile, its text goes back in place, and the new output goes only if
  it still holds what Lore wrote. In any other case both files stay, the message
  names them, and the run exits `2`. Replacing an output therefore needs a disk
  that can exchange two files, as `lore set` does. The new file keeps the
  permission bits, owner and group of the old one. When Lore cannot give it
  these, as for an output owned by another user, it writes nothing and leaves
  the old file.
- Known limit: an output with an access list is not replaced, and neither is an
  output in a folder that gives every new file one. Lore writes nothing and
  says so; remove the access list or the output. On macOS an access list is not
  seen.
- Known limits: a program that has held the old output open since before can
  still write into it after the exchange. That text is lost. An output
  outside the collection and outside the folder where the command runs is
  reached through links on its way, as its path says. Lore looks at a
  file one last time right before it exchanges or removes it. A change in the
  moment between that look and the step itself can be lost. A foreign JSON file
  up to 64 MiB that begins like a manifest (`{\n  "documents": [`) is read up to
  that limit before `lore index` recognises it as foreign.
- If Lore is killed between moving a changed output aside and putting it back,
  that file stays beside its place under a hidden name of Lore.
- The index and the manifest are opened one after the other. A project folder
  exchanged between the two can take the second one elsewhere.
- `--check` can read an output through a link above it before it refuses that
  link, and it opens the path again for its last comparison.
- `lore index` exits `2` and writes no content when both outputs are one file.
  The file system decides: after `lore index` has given a new output its name, it
  looks whether the other name now leads to the same file, and then takes the
  name back. If a program saved into that file meanwhile, the file stays and
  the message names it. So two names that differ only in letter case or Unicode form are
  refused where they are one file and accepted where they are two. `--check`
  creates nothing, so it reports both as missing while neither exists.
- Each output is completed in a temporary file in the same folder before the
  first output is put in place, so the name of an output never holds an empty
  or half file, and an interrupted run leaves the old file whole. It may leave a
  `.lore-index-*.tmp` file. A run that fails removes its temporary files but may
  leave folders it created. Either may leave a new index beside
  an old or missing manifest.
- Two `lore index` runs that write the same output at the same time are not
  supported.
- `--check` writes nothing. It says for each file whether it is up to date, missing,
  or how many documents and files changed. A document named as an output stays in
  the check: its findings are reported as without `--check`.
- Apart from its first line, a generated file depends only on the documents, the
  names of the files and `lore.yaml`, not on the day and not on the times of the
  files.
- Messages show file names. `--hide-paths` hides them, but not in errors about the
  collection or its settings. `--reveal-paths` is accepted without effect for
  compatibility with earlier versions.

### Manifest: `lore-manifest/v2`

JSON with sorted keys. All paths count from the top of the collection. Lore still
recognises `lore-manifest/v1` as its own and replaces it.

- `summary` holds `documents`, `by_type`, `files`, `files_shown_alike`, `links`,
  `faults`, `faults_not_counted`, `not_labelled` and `not_read`. `files_shown_alike`
  is `0` unless the name of a file is not UTF-8 and looks like the name of another
  one. `faults_not_counted` names the kinds of faults that `faults` leaves out.
- Each entry of `documents` holds `path`, `type` (`null` without one), `title`,
  `tags`, `files`, `files_left_out` (how many files of the note the settings
  exclude), `replaced_by`, `entry_point`, `sha256`, the labels with one value in
  `frontmatter`, `headings`, `links_out` and `links_in`. A label that names an
  excluded file is missing in `frontmatter`.
- `replaced_by` is `null`, or holds the text of the label in `label` and the document
  it leads to in `path`. `path` is `null` if nothing was found. Both are `null` if the
  settings exclude the successor.
- `not_labelled` lists documents without labels and files without a note.
- `not_read` gives `path`, `cause`, `line` and `files`.

## `lore privacy`

Searches Markdown documents, their names and the names of their folders for
private data. It never prints a value that it found. `lore check` runs the same
search and stops on every finding, also with `enforce: list`.

```text
lore privacy [PATH] [--format text|json] [--config FILE] [--allow-email PATTERN]... [--allow-private-ip RULE]... [--hide-paths]
```

```console
$ cd ~/affairs
$ echo 'The router answers at 192.168.0.1.' > router.md
$ lore privacy
29 documents read, 1 finding. Not read: 3 files that are not Markdown.
Only the files as they are now were read. Older versions in Git were not searched.
Not searched for, switched off in lore.yaml: email-address, linux-home-path, macos-home-path, windows-home-path
stops   router.md:1: network (rfc1918-ip). Remove it, or allow it under privacy in lore.yaml.
```

- `PATH` defaults to the current folder. Lore uses the `lore.yaml` in it, or the
  one that `--config` names. Without one it reads every Markdown file below the
  folder. A `PATH`, or a `lore.yaml` in it, that is a symbolic link is refused.
- A finding names the settings file of the call, where the value can be allowed.
  Without one it says to create `lore.yaml` with at least one type in the searched
  folder and to add the exception there.
- One line in `lore.yaml` allows one kind in one file. Nothing is written into the
  document: `privacy: {allow: [{file: guides/setup.md, kind: email-address}]}`
- `privacy: {off: [...]}` switches a kind off for the whole collection. Keys and
  tokens cannot be switched off. In the two personal sets email addresses and home
  paths are off.
- `allow_emails` (`--allow-email`) takes patterns such as `*@example.com`.
  `allow_private_ips` (`--allow-private-ip`) takes an address, a pattern or a block
  such as `10.0.0.0/24`. `allow_paths` names files that are not searched.
- Common sample values do not stop: non-account home placeholders (`/home/<user>`),
  `example.com`, `example.org`, `example.net` and `example.invalid` (and subdomains
  of `example.*`), full placeholders or `[bot]` addresses at
  `users.noreply.github.com`, documentation IP ranges (`192.0.2.0/24`,
  `198.51.100.0/24`, `203.0.113.0/24`, `2001:db8::/32`), and exact standalone RFC
  private-range block names (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`,
  `100.64.0.0/10`).
- Even without `--hide-paths`, errors hide private values in file and folder
  names as `[hidden]`, and reports hide the kinds that the settings search for.
  `--hide-paths` hides all names.
- `--format json` gives the same as `lore-privacy/v2`.
- Exit `0`: nothing found. `1`: private data found. `2`: something could not be
  read, or the call or the settings are wrong.
- A document, or a folder above it, that is exchanged for a symbolic link during
  the search is not read. It is named, and the exit status is `2`.

| Category | Kinds | What is found |
|---|---|---|
| network | `tailscale-host`, `cgnat-ip`, `rfc1918-ip` | `*.ts.net` hosts, addresses in `100.64.0.0/10`, and private addresses in `10.0.0.0/8`, `172.16.0.0/12` and `192.168.0.0/16` |
| path | `macos-home-path`, `linux-home-path`, `windows-home-path` | Home paths such as `/Users/<name>/`, `/home/<name>/` and `C:\Users\<name>\`; placeholders like `<name>` do not count |
| secret | `github-token`, `gitlab-token`, `api-key-sk`, `aws-access-key`, `private-key` | Words that begin like a token (GitHub: classic personal `ghp_`, fine-grained personal `github_pat_`, OAuth app `gho_`, user of a GitHub App `ghu_`, installation of a GitHub App `ghs_`, refresh `ghr_`; GitLab `glpat-`, `sk-`, `AKIA`, `ASIA`), and the first line of a private key |
| email | `email-address` | Email addresses |

## Unfinished runs

`lore init`, `lore move`, `lore put` and `lore replace` write several files. While they
work, a record `.lore-unfinished.json` lies beside `lore.yaml`. It is removed at the
end. If the run stops before that:

- The same call finishes it, and keeps what a person has changed since. The record
  names the whole call.
- Every other call of a command that writes documents stops with exit `2` and names
  that call.
- `lore check` reports one fault, which stops also with `enforce: list`.
  `lore index` makes no index, leaves the old one and exits `2`.
- `lore find`, `lore due` and `lore privacy` answer, and name the call on standard
  error.
- A record belongs to the folder in which its run began. If it was copied into
  another collection, Lore writes nothing there and leaves the record: remove it. If
  the whole folder was moved, `lore init --moved --write` finishes an init in it. For
  any other run, move the folder back and finish it there first.
- If the old and the new document of a `lore move` were edited since the stop, Lore
  removes neither. Join them into the old one, remove the new one, and run the call
  again.
- If a paper was saved anew since `lore put` or `lore replace` copied it, the call
  files the copy, keeps both files, names them and exits `2`. If the copy was changed
  instead, Lore removes nothing: remove the one that you do not need, and run the call
  again.
- A record that does not fit the call, or that another program changes during the
  run, stops Lore. It leaves the record as it is. Of a record that Lore could not
  have written, or that names a set this version does not have, it repeats nothing.
- A copy that was already written before a stop keeps its rights when the run
  finishes, so it can stay readable for its owner only even when the original was
  readable for others; set its rights by hand if others need to read it.

## Layout

- `crates/`: the Rust workspace crates `lore-core` (reads and checks),
  `lore-edit` (writes) and `lore-cli` (the program).
- `sets/`: four ready sets of settings with document types, for a technical
  project, a personal project, personal affairs and a project that CodeFlow
  manages, each with made-up examples.
  See [`sets/README.md`](sets/README.md).
- `integrations/`: the skill that `lore init` puts into a folder.
- `docs/`: what Lore is for, how it is built and which decisions were made.
  [`docs/plans/roadmap.md`](docs/plans/roadmap.md) says where Lore goes next.
- `schemas/`: reserved for copies of external schemas; it holds none yet.
- `scripts/`: release archive, third-party licence collection and false-report
  counting scripts.
- `fixtures/`: synthetic test fixtures only.

## Development

Rust 1.88 or later (the workspace `rust-version`, set by the locked
dependencies).

```text
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Contributors turn on the Git hooks once in each clone; Git does not do it when
it clones:

```text
git config core.hooksPath .codeflow/git-hooks
```

The hooks check commits and branch names. They need the separate `codeflow`
program and refuse a commit without it; the message says how to install it.
Work on a branch such as `fix/<name>`, since a commit on `main` is refused.
Building, testing and running Lore need neither the hooks nor `codeflow`.

`LORE_BLESS=1 cargo test --test golden` rewrites the golden reports in
`fixtures/check/`; review the diff before committing it. Every `console` example in
this file runs as a test, `crates/lore-cli/tests/readme.rs`.

## License

Apache-2.0. See `LICENSE`.
