# Document types for a personal project

Six types for something you do for yourself: a garden, a journey, a repair, a
hobby. The settings are in [`document-types.yaml`](document-types.yaml), the
examples in [`examples/`](examples/). All examples are made up.

What every label means, how to choose tags, and how to add your own types and
labels, is in the [overview of all sets](../README.md).

## Labels of each type

Every document needs `type`, `title` and `date`. `tags`, `resource` and
`replaced_by` may stand on every document. This table shows the rest.

| Type | Folder | Also needed | May have | Allowed words |
|---|---|---|---|---|
| `idea` | `ideas/` | `progress` | `due` | `progress`: `open`, `active`, `done`, `dropped` |
| `plan` | `plans/` | `progress` | `ends`, `about` | `progress`: `open`, `active`, `done`, `dropped` |
| `note` | `notes/` | nothing | `about` | |
| `quote` | `quotes/` | `provider` | `amount`, `currency`, `ends`, `progress` | `progress`: `open`, `done`, `dropped` |
| `purchase` | `purchases/` | `provider` | `amount`, `currency`, `ends` | |
| `result` | `results/` | `rating` | `about` | |

- An idea is `open` until you decide, `active` while you carry it out, `done` when
  it is carried out, and `dropped` when you decide against it.
- A quote is `done` when you accepted it. The thing you then buy gets a purchase of
  its own, so that a quote never counts as money spent.
- `ends` is the last day of the guarantee on a purchase, and the last day of the
  offer on a quote.
- `rating` is one of the words good, mixed or poor.
- **Names of files.** Quotes, purchases and results begin with their day, for
  example `2026-04-12-watering-timer.md`. Ideas, plans and notes have a plain name,
  for example `keep-bees.md`. The `date` in the labels at the top (the frontmatter)
  counts; the name only helps to find the document.

## Which type is right?

- **Idea.** Holds something you might do, until you decide for or against it. An
  idea may be dropped at no cost; a plan has steps that you mean to carry out.
- **Plan.** Says what will be done, in which steps and by when. A plan looks
  ahead and can still change; a result says what came out.
- **Note.** Keeps something you saw, heard or read and may need again. A note
  only records; as soon as it says what you might do, it is an idea.
- **Quote.** Keeps what somebody offered you, at which price and until when. A
  quote is an offer that you may refuse; a purchase is something you have bought.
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
