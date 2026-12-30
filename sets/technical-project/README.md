# Document types for a technical project

Six types for the documents beside a piece of software, a device or another
technical thing. The settings are in [`lore.yaml`](lore.yaml), the examples in
[`examples/`](examples/). All examples are made up.

What every label means, how to choose tags, and how to add your own types and
labels, is in the [overview of all sets](../README.md).

## Labels of each type

Every document needs `type`, `title` and `date`. `tags`, `resource` and
`replaced_by` may stand on every document. This table shows the rest.

| Type | Folder | Also needed | May have | Allowed words |
|---|---|---|---|---|
| `decision` | `decisions/` | `status` | | `status`: `draft`, `stable`, `deprecated` |
| `guide` | `guides/` | `status` | `last_reviewed`, `audience` | `status`: `draft`, `stable`, `deprecated` |
| `plan` | `plans/` | `progress` | `ends`, `about` | `progress`: `open`, `active`, `done`, `dropped` |
| `reference` | `references/` | `status` | `version`, `last_reviewed` | `status`: `draft`, `stable`, `deprecated` |
| `report` | `reports/` | `kind` | `about` | `kind`: `incident`, `measurement`, `review`, `test` |
| `fault` | `faults/` | `progress` | `about` | `progress`: `open`, `active`, `done`, `dropped` |

- A decision, a guide or a reference holds while it is `stable`. A decision
  against something, such as "No phone app", is `stable` too.
- A decision has the headings Context, Decision and Consequences. `lore check --style`
  (or `checks: {style: list}` or `{style: stop}` in `lore.yaml`) checks that.
- A guide without `last_reviewed` has no recorded check. Somebody may still have
  checked it.
- New guides go into `guides/`. The settings file also names `runbooks/` as an older
  place of guides, with `also_in`. Delete that line if you have no such folder.
- **Names of files.** A report begins with its day, for example
  `2026-11-12-restore-test.md`. All other types have a plain name, for example
  `replace-the-battery.md`.

## What each type is for

- **Decision.** Records what was decided and why, so that nobody has to decide
  it again. A decision says what holds and why; a plan says what will be done
  and by when.
- **Guide.** Leads a person step by step to a result. You follow a guide from
  top to bottom; you look one thing up in a reference.
- **Plan.** Says what will be done, in which steps and by when. A plan looks
  ahead and can still change; a report says what has happened.
- **Reference.** Holds facts to look up, such as settings, fields or limits. A
  reference is kept up to date; a report stays as it was on its date.
- **Report.** Says what happened or what was measured, on one date. A report
  gives the findings; what follows from them is a decision or a plan.
- **Fault.** Says what does not work, and whether it is repaired. A fault stays
  open until it is repaired; an incident report tells afterwards what happened.

## Questions the labels answer

The full answers from the examples are in
[`questions.yaml`](questions.yaml). They count for 24 December 2026.

1. Which decisions still hold?
2. Which guides in use have no check recorded for 2026?
3. Which plans should be finished by now but are still running?
4. What do we have about storage, old documents included?
5. We once decided to store the readings in one file. What holds instead?
