# Document types for a technical project

Five types for the documents beside a piece of software, a device or another
technical thing. The settings are in
[`document-types.yaml`](document-types.yaml), the examples in
[`examples/`](examples/). All examples are made up.

What every label means, and how to add your own types and labels, is in the
[overview of all sets](../README.md).

## Labels of each type

Every document needs `type`, `title` and `date`. `topics` and `file` may stand
on every document. This table shows the rest.

| Type | Folder | Also needed | May have | Allowed words |
|---|---|---|---|---|
| `decision` | `decisions/` | `status` | `replaced_by` | `status`: `draft`, `active`, `replaced`, `dropped` |
| `guide` | `guides/` | `status` | `last_reviewed`, `audience`, `replaced_by` | `status`: `draft`, `active`, `replaced`, `dropped` |
| `plan` | `plans/` | `status` | `ends`, `about` | `status`: `draft`, `active`, `done`, `dropped` |
| `reference` | `references/` | `status` | `version`, `last_reviewed`, `replaced_by` | `status`: `draft`, `active`, `replaced`, `dropped` |
| `report` | `reports/` | `kind` | `about` | `kind`: `incident`, `measurement`, `review`, `test` |

## Which type is right?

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

## Questions the labels answer

The full answers from the examples are in
[`questions.yaml`](questions.yaml). They count for 24 December 2026.

1. Which decisions still hold?
2. Which guides in use has nobody checked in 2026?
3. Which plans should be finished by now but are still running?
4. What do we have about storage, old documents included?
5. We once decided to store the readings in one file. What holds instead?
