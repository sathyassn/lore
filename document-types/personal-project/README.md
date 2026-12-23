# Document types for a personal project

Five types for something you do for yourself: a garden, a journey, a repair, a
hobby. The settings are in [`document-types.yaml`](document-types.yaml), the
examples in [`examples/`](examples/). All examples are made up.

What every label means, and how to add your own types and labels, is in the
[overview of all sets](../README.md).

## Labels of each type

Every document needs `type`, `title` and `date`. `topics` and `file` may stand
on every document. This table shows the rest.

| Type | Folder | Also needed | May have | Allowed words |
|---|---|---|---|---|
| `idea` | `ideas/` | `status` | `due` | `status`: `open`, `active`, `dropped` |
| `plan` | `plans/` | `status` | `ends`, `about` | `status`: `draft`, `active`, `done`, `dropped` |
| `note` | `notes/` | nothing | `about` | |
| `purchase` | `purchases/` | `provider` | `amount`, `currency`, `ends` | |
| `result` | `results/` | `rating` | `about` | |

`rating` is one of the words good, mixed or poor. The `ends` of a purchase is the
last day of its guarantee.

## Which type is right?

- **Idea.** Holds something you might do, before you have decided. An idea may
  be dropped at no cost; a plan has steps that you mean to carry out.
- **Plan.** Says what will be done, in which steps and by when. A plan looks
  ahead and can still change; a result says what came out.
- **Note.** Keeps something you saw, heard or read and may need again. A note
  only records; as soon as it says what you might do, it is an idea.
- **Purchase.** Records what you bought, where, for how much and how long the
  guarantee runs. A purchase records the thing you own; how well it works belongs
  in a result.
- **Result.** Says what came out in the end and what you would do differently. A
  result looks back on the whole attempt; a note is one observation on the way.

## Questions the labels answer

The full answers from the examples are in
[`questions.yaml`](questions.yaml). They count for 24 December 2026.

1. Which ideas do I still have to decide on?
2. Which things that I bought are still under guarantee?
3. What did I buy in 2026, and what did it cost in all?
4. What do I have about herbs?
5. What came out of the plans that are finished?
