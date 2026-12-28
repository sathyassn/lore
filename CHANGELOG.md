# Changelog

What changes for someone who uses `lore`. No version has been released yet, so
every entry is listed under Unreleased, newest work first.

## Unreleased

### Added

- `lore check --style` lists what is wrong with the style of a document: a first heading
  that is not the title, a second heading of level 1, a level left out, a heading with
  nothing below it, a code block without a language, and a missing section that the type
  needs. `checks: {style: list}` in `lore.yaml` asks for it in every run, and with
  `stop` each of these is a fault. Without either, the style is not checked.
- `lore adopt` takes over a folder that holds documents already. It proposes a type for
  each folder, adds the missing labels `type`, `title` and `date`, and writes a note for
  each PDF, photo or office file without one. No line that is there changes. Without
  `--write` it only shows this.
- `lore check --fix` names the files that a broken link may mean. It changes a link
  only with `--write` and if `--accept FILE:LINE=TARGET` names its place and target.
- `lore replace` lets a new document take the place of an old one, which stays and names
  its successor. A new paper is filed on the way as by `lore put`. If the type has a
  status, the old one gets its closing word. A circle of successors is refused.
- `lore put` files a paper from the inbox or from elsewhere: the file moves to the folder
  of its type under the name in the call, and gets a note with its labels. The old file
  goes only after the new one was read again and written through to the disk. If the run
  stops in the middle, the same call finishes it.
- `lore move` moves or renames a document with the files of its note, and corrects the
  links to it and out of it. Without `--write` it only shows them. Links that Lore may
  not change stop it, unless the call says `--leave-broken`. If the run stops in the
  middle, the same call finishes it.
- `extends` in `lore.yaml` builds the settings on a ready set or on a file of the
  collection, in at most three layers. A report names the layer of a rule.
- The ready set `codeflow` for a project that CodeFlow manages. It gives documents
  their type by their folder (`by_folder`), leaves records to CodeFlow (`owner`),
  and takes names and successors by id (`file_name: id`, `successor: {form: id}`).
- `lore init` makes a folder a collection from one of four ready sets, and keeps
  whatever is there. It adds one line to `AGENTS.md`, and in a Git folder the line
  `/index.md` to `.gitignore`; both stand in what it shows first. `lore new` makes a
  document with the labels of its type. `lore set` changes, adds, removes and renames
  single labels in one or many documents. Without `--write` they only show what they
  would write. `--save-preview FILE` saves that in FILE, also without `--write`, and
  with `--preview FILE --write` exactly the reviewed change is written.
- `lore find` answers questions by label, by date and by words. It names what is
  not in the answer, and exits `2` when a document could not be read or compared.
- `lore due` lists the dates in the labels that come due, with what is overdue at
  the top. It names dates that it cannot read, and exits `2` then.
- While a run of `lore init` is not finished, every command says so and names the
  call that finishes it. Commands that write do not start, `lore check` reports a
  fault, and `lore index` leaves the old index. `lore init --moved` finishes it
  after the whole folder was moved.
- Four ready sets in `sets/`, for a technical project, a personal project, personal
  affairs and a project that CodeFlow manages, each with a `lore.yaml` that Lore
  reads and made-up examples that pass its check. The examples follow the Open Knowledge Format 0.2.
- `lore check --changed FILE...` checks only the files that a hook names, and every
  document with a link that a deleted one broke. `lore check` also takes one
  document in the place of a folder.
- `lore set` keeps what another program saves while it writes, and says so. It
  needs a disk that can exchange two files in one step.
- `lore check` lists PDFs, photos and office files that no note describes, and papers
  that have been in the inbox for more than 7 days. `note_for`, `inbox` and
  `checks: without_note` in `lore.yaml` change this. `lore find` and `lore due` count
  files without a note, and `lore due` names the papers in the inbox.
- `lore check` checks the files that the labels `about`, `replaced_by` and
  `resource` name. It stops when a file is missing, when two documents name one
  file in `resource`, and when documents replace each other in a circle.
- `lore check` checks links in HTML (`href` and `src`), the heading in
  `[[Name#Heading]]`, and `[text][name]` whose name nothing defines.
- `lore check` lists, without stopping, links to a replaced document, block marks
  that it does not check, and symbolic links that leave the folder.
- The key `addresses` in `lore.yaml` maps website addresses to folders, so that
  `lore check` finds the file behind a link such as `/docs/css/Color`.
  `heading_space` says how a site writes the space in the address of a heading.
- `lore check` stops on private data, also with `enforce: list`. It uses the same
  search as `lore privacy`.
- `lore privacy` applies `privacy: allow` and `privacy: off` of `lore.yaml`, and
  finds private values in the names of files and folders.

### Changed

- A document whose `replaced_by` leads to no file no longer counts as replaced:
  `lore find` and `lore due` keep it in the answer and say so.
- **Breaking:** `lore index` writes `index.md` at the top of the collection. Before,
  it printed. Use `--format markdown` or `--format json` to print.
- **Breaking:** `lore index` makes the index also when documents have faults, and
  names what it could not read. It exits `0` when everything was read, `2` when
  something was not, and `1` only when `--check` finds an index out of date.
- **Breaking:** the index has a new form with a note and its files in one row,
  "Replaced", "Not labelled yet" and "Could not be read". The manifest is
  `lore-manifest/v2` with tags, files and what is not labelled. Files of the first
  form are recognised and replaced.
- **Breaking:** `lore index` shows file names in its messages. `--hide-paths` hides
  them; `--reveal-paths` is accepted and changes nothing.
- `lore index` does not write a file in which only the day would change. `--check`
  says how many documents and files changed.
- The links of an index in another folder count from that folder. Before, they
  counted from the top of the collection and led to nothing. A place that shares no
  folder with the collection is refused.
- `lore check` stops at a file whose name fits two notes, such as `car.pdf` beside
  `car.md` and `car.markdown`.
- `lore check` does not look for a file when a type names its successor by an id.
- **Breaking:** the settings stand in `lore.yaml`. `lore.json` is not read any
  more, and every command exits `2` while it is there, except `lore init`: where
  only `lore.json` is there, it goes on, writes `lore.yaml` and leaves `lore.json`
  as it is. Write your settings into `lore.yaml`, then remove `lore.json`.
- **Breaking:** the type of a document is its label `type`, not its path. `include`
  is gone: every Markdown file is a document unless `exclude` names it. Every
  document needs `type`, `title` and `date`; other labels only where its type asks
  for them.
- **Breaking:** `lore check` tells faults, which stop, from hints, which are only
  listed. An old review date and a document that nobody links to are hints now. A
  file or folder that cannot be read gives exit `2`.
- **Breaking:** `lore check` and `lore privacy` show file names. `--hide-paths`
  hides them, and these two commands refuse `--reveal-paths`. The JSON report of
  `lore check` is `lore-report/v2`.
- **Breaking:** `lore check` can exit `1` for a folder that passed before, because
  it checks the labels and links named under "Added". Correct what it names.
- **Breaking:** `lore privacy` exits `2` when a file or folder could not be read.
  Before, it exited `1`.
- **Breaking:** the JSON of `lore privacy` is `lore-privacy/v2`. `summary.files` is
  now `summary.documents`. What could not be read stands under `not_read` and not
  among the findings. `paths` says `shown` or `hidden`.
- **Breaking:** a link to a file with a closing slash, such as `guide.md/`, is
  broken in every folder.
- A link to a file elsewhere in the same repository passes if the file exists.
  Before, every link out of the folder was a finding. Without a repository it is
  listed and does not stop.
- A link such as `/en/setup`, which begins with a slash and names no file or folder
  of the collection, does not stop `lore check` any more. Such links are counted in
  one line for each beginning.
- `[[name]]` finds a page whose name differs in capitals, a page that the settings
  exclude, and a name with a point such as `[[Release 1.2]]`. `[[1]](notes.md)`
  counts as an ordinary link.
- Names written in the text work as `#anchor`: `{#name}`, `id` and `<a name>`.
- **Breaking:** `lore index` exits `2` and keeps an existing output that is
  neither empty nor generated by Lore, also outside the checked folder. Before,
  it replaced an ordinary file there. A file counts as generated only if its
  whole content has the form that Lore writes now or wrote before, so an index
  with an added line is kept too. Move or delete such a file to use its place.
  An existing output is exchanged with the new one in one step, in the folder
  that `lore index` opened at the start. A text that another program saved
  there meanwhile goes back in place, and `lore index` exits `2`. Replacing an
  output therefore needs a disk that can exchange two files, as `lore set` does
  (TSK-005).
- **Breaking:** every command exits `2` when it notices that its output cannot
  be written. Before, a cut-off report could end with `0` or `1`. A closed pipe
  keeps the exit status of the command. Known limit: a standard output that is
  closed before the start or open only for reading is not noticed, and the
  command ends as if it had been written (TSK-005).
- **Breaking:** settings that are a named pipe or a device are refused with exit
  `2`, also as `--config <(command)`. Save them as a file first (TSK-005).
- **Breaking:** `lore index` exits `2` for an output that is a folder in the
  place of a file, a named pipe or a device, or that lies below an ordinary
  file, also when the documents have findings and also with `--check`. Before,
  the findings came first with exit `1`, and `--check` called such an output
  missing (TSK-005).
- **Breaking:** `lore index` exits `2` when `--output` and `--manifest` lead to
  one file, or when a new output lies on a disk without hard links (TSK-004).
- **Breaking:** `lore privacy` exits `2` for a folder, or settings in the folder,
  that is a symbolic link. Name the folder the link leads to, or name the settings
  with `--config` (TSK-004).
- **Breaking:** `lore check` and `lore index` report a link that passes through a
  missing folder, such as `missing/../page.md`, as broken (TSK-004).
- A link reference definition that no link uses no longer counts as a link. It
  cannot be broken, and it no longer saves a document from being an orphan
  (TSK-004).

### Fixed

- A document, or a folder above it, that is exchanged for a symbolic link while Lore
  reads is not followed. What Lore could not read because of it is named, with exit
  `2`.
- A link that goes up with `..` behind a symbolic link is followed as the disk
  follows it.
- `lore check` skips an index or manifest written by `lore index`, so a tree that
  is clean without them stays clean with them. One that is larger than
  `max_file_bytes` is still reported as not read. A document that only such an
  index links to is now reported as an orphan (TSK-005).
- `lore index` accepts links to the index and manifest it is about to write,
  also through a linked folder. A `[[wikilink]]` that would match such a file and
  another one is reported as ambiguous before anything is written (TSK-005).
- `lore index --check` with a document as `--output` or `--manifest` reports the
  findings of that document and of the links to it (TSK-005).
- `lore index --check` no longer waits for ever when an output is a named pipe;
  it exits `2` (TSK-005).
- `lore --help` and `lore --version` no longer panic when the reader closes the
  pipe (TSK-005).
- `lore index` no longer overwrites the settings or a source document that is not
  empty (TSK-004).
- `lore index` completes each output in a temporary file and then moves it into
  place, so an interrupted run leaves the old file whole. The new file keeps the
  permission bits of the old one (TSK-004).
- Links in an index that is written into a subfolder of the tree resolve from
  that folder (TSK-004).
- With `--hide-paths`, the errors of `lore privacy` hide paths, invalid values and
  invalid patterns as `path#<sha256-12>`. A file or folder name that holds a
  private value is hidden without it too, in errors and reports (TSK-004).
- `lore privacy` finds home paths with a user name outside ASCII and Windows home
  paths that mix `\` and `/` (TSK-004).
- A very long pattern, or one with many wildcards, no longer exhausts the stack
  or runs without end (TSK-004).
