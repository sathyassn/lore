# Document types for a CodeFlow project

Ten types for a project that CodeFlow manages. CodeFlow writes the records and the
decisions; people write the rest. The settings are in [`lore.yaml`](lore.yaml), the
examples in [`examples/`](examples/). All examples are made up.

What every label means, how to choose tags, and how to add your own types and
labels, is in the [overview of all sets](../README.md).

## Start

Do not copy the settings of this set. Write a `lore.yaml` with one line at the top
of the project:

```yaml
extends: codeflow
```

Then run `lore check`.

## The types

| Type | Folder | Who writes it | Words in `status` |
|---|---|---|---|
| `decision` | `docs/decisions/` | CodeFlow makes the file, people write it | `proposed`, `accepted`, `superseded` |
| `task` | `project-management/tasks/` | CodeFlow | `todo`, `blocked`, `in_progress`, `complete`, `cancelled` |
| `epic` | `project-management/epics/` | CodeFlow | `draft`, `planning`, `in_progress`, `blocked`, `complete`, `cancelled`, `archived` |
| `spec` | `project-management/specs/` | CodeFlow | `draft`, `approved`, `superseded`, `implemented` |
| `feedback` | `project-management/feedback/` | CodeFlow | `received`, `placed`, `closed`, `declined`, `superseded` |
| `guide` | `docs/guides/` | people | `draft`, `stable`, `deprecated` |
| `plan` | `docs/plans/` | people | none; it has `progress` |
| `reference` | `docs/references/` | people | `draft`, `stable`, `deprecated` |
| `report` | `docs/reports/` | people | none; it has `kind` |
| `research` | `docs/research/` | people | none |

- **The first five need no label `type`.** The folder says what they are. If a label
  `type` says something else than the folder, that is a fault. The other five name
  their type as in every set.
- **Tasks, epics, specs and feedback are records of CodeFlow.** `lore find` finds
  them. `lore check` looks only at their links, their type and for private data, and
  says how many there were. CodeFlow checks their labels itself, with
  `codeflow validate`. Lore never changes a record.
- **Only the id as the file name makes a record.** The file is called `TSK-012.md`,
  `EPC-001.md`, `SPC-001.md` or `FB-001.md`, with at least three digits, and lies
  directly in the folder of its type. The older places `epics/EPC-001/EPC-001.md` and
  `epics/EPC-001/tasks/TSK-001-002.md` count too. Any other file there, such as
  `notes.md` or `TSK-012.notes.md`, is an ordinary document: it needs labels like every
  other one, and `lore set` may change it.
- **A decision names its successor by the id:** `superseded_by: ADR-0002`. Lore looks
  for the decision with this `id`. If no decision or several have it, `lore find`
  still shows the old one, with a remark. In a list, one such id is enough for that.
- **A decision names the ones it replaces as a list:** `supersedes: [ADR-0001]`.
- **Pictures need no note.** Only PDF, Word, sheets and slides do.
- **Addresses at `example.com`, `example.org`, `example.net` and `example.invalid`
  are no private data.**
- **A decision needs no link to it,** because decisions name each other by the id. A
  document of another type in `docs/decisions/` does need one.
- **Every path counts from the top of the project.** If your collection lies in
  `docs/`, write the paths anew in its `lore.yaml`: the folders of the types, and
  under `without_labels` the pages without labels, such as `decisions/template.md`.
- **A fault does not stop.** The set has `enforce: list`. Private data always stops.
- **What CodeFlow keeps up to date is left out:** its rules, skills and templates.

## Three layers

Settings may stand in up to three layers. The nearer one wins.

1. A ready set, for example this one.
2. A file in the project, for example `.codeflow/lore.yaml`. It may name a set.
3. The `lore.yaml` of the project. It names the file or the set below it.

```yaml
extends: .codeflow/lore.yaml
```

The path starts in the folder of `lore.yaml`, without a slash in front. The file must
lie in the project.

## Change something for one project

Write only what is different. The rest stays as in the layer below.

```yaml
extends: codeflow
enforce: block          # faults stop here
types:
  guide:
    max_age_days: 90    # the other keys of guide stay
  research:             # without a value: this type is taken away
  fault:                # a type of your own
    folder: docs/faults
    required: [progress]
```

| What | How the layers come together |
|---|---|
| `labels`, `types`, `tag_list`, `checks`, `privacy` | By their names, and one type or label again by its keys. |
| `allowed` and `successor` of a type | By their keys as well. |
| Any other list or single value, also the `words` of a label | The nearer one replaces the whole. `required: [status]` is then the full list, besides `type`, `title` and `date`. |
| `exclude`, `without_labels`, and in `privacy` the lists `allow`, `allow_emails`, `allow_private_ips` and `allow_paths` | They add up. |
| A type or label without a value | It is taken away. A label then also goes from the lists of the types below. |

**An entry of `exclude`, `without_labels` or the four allow lists that comes from a
lower layer cannot be taken away.** `lore check --format json` shows the joined lists
under `settings`, and for each entry in `rule_from` the layer it comes from. There you
see what CodeFlow leaves out. A single address is shown there as `[hidden]`. One of
these lists without a value, such as `exclude:`, is an error in every layer.

If a rule comes from a lower layer, the report names it:

```text
listed  docs/guides/a.md:6: last reviewed 120 days ago, a guide at most 90. Review it, then set last_reviewed. (rule from .codeflow/lore.yaml)
```

You may switch off every type, label and word, `enforce`, the review age, the checks
under `checks`, and the seven kinds of private data that `off` takes. You cannot
switch off `type`, `title` and `date` for documents that people write, nor the search
for keys and tokens. If you take a type of CodeFlow away, or give it another folder,
Lore no longer knows its files as records and judges them as ordinary documents.

## Three keys that this set needs

They stand at a type and work in every `lore.yaml`.

| Key | Values | Meaning |
|---|---|---|
| `by_folder` | `true`, `false` | A document in the folder of the type, or in one of `also_in`, has this type without the label `type`. |
| `owner` | `CodeFlow` | The files in the folder that are named by their id are records of CodeFlow. Lore reads them, checks only the label `type` and never changes them. Only for `task`, `epic`, `spec`, `feedback` and `decision`. |
| `file_name` | `day`, `month`, `plain`, and new `id` | With `id` the name begins with capital letters, a hyphen and a number, for example `ADR-0002-send-less-often.md` or `TSK-012.md`. If the label `id` is `ADR-0002`, the number alone is enough: `0002-send-less-often.md`. |

One example of each:

```yaml
types:
  minutes:
    folder: docs/minutes
    by_folder: true
```

```yaml
types:
  task:
    folder: project-management/tasks
    by_folder: true
    owner: CodeFlow
```

```yaml
types:
  decision:
    folder: docs/decisions
    file_name: id
```

## Questions the labels answer

The full answers from the examples are in
[`questions.yaml`](questions.yaml). They count for 24 December 2026.

1. Which decisions hold?
2. Which decision has taken the place of ADR-0001?
3. Which tasks are not finished?
4. What do we have about the battery?
5. Which plans still run?
