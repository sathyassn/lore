# Document types for personal affairs

Seven types for the papers of a household. The settings are in
[`document-types.yaml`](document-types.yaml), the examples in
[`examples/`](examples/). All examples are made up.

What every label means, how to choose tags, and how to add your own types and
labels, is in the [overview of all sets](../README.md).

**Keep the real folder private.** Such papers show health, money and identity.
Do not put them into a public or shared repository. Never write a passport
number, an account number or a password into a label or a note: say where the
paper lies instead. The PDF or photo beside a note may show such a number, for
example on a bank statement.

## Labels of each type

Every document needs `type`, `title` and `date`. `tags`, `resource`, `replaced_by`
and `year` may stand on every document. This table shows the rest.

| Type | Folder | Also needed | May have | Allowed words |
|---|---|---|---|---|
| `contract` | `contracts/` | `provider` | `ends`, `cancel_by` | |
| `insurance` | `insurance/` | `ends` | `provider`, `kind`, `cancel_by` | `kind`: `car`, `health`, `home`, `liability`, `life`, `travel` |
| `bill` | `bills/` | `progress` | `due`, `amount`, `currency`, `provider` | `progress`: `open`, `done` |
| `statement` | `statements/` | `provider` | `kind` | `kind`: `bank-account`, `credit-card`, `savings` |
| `health` | `health/` | `person` | `kind`, `due`, `provider` | `kind`: `examination`, `letter`, `prescription`, `vaccination` |
| `identity` | `identity/` | `person` | `kind`, `ends` | `kind`: `birth-certificate`, `driving-licence`, `identity-card`, `passport` |
| `tax` | `tax/` | `year` | `kind`, `progress`, `due` | `kind`: `assessment`, `receipt`, `return`; `progress`: `open`, `done` |

- `person` is one of the words me, partner or child. Change these words in the
  settings file to fit your household.
- A bill that is `done` is paid. A tax return that is `done` is handed in.
- **A paper gets its type from what it is, not from what you use it for.** If you
  need a bill for the tax return, it stays a bill and gets the tax year as `year`.
  It is then found among the unpaid bills if it is still unpaid, and among the
  papers for that year.
- **A paper that asks for a payment is a bill, whoever sends it.** That holds for a
  credit card statement or a letter from the tax office too, if it asks for money.
- **`ends` is the last day of the current term.** A contract or an insurance may go
  on by itself after it. If it can, `cancel_by` says until when you can stop that,
  and the note says for how long it goes on. When it has gone on, write the new
  dates.
- A contract without `ends` runs until somebody cancels it. When that has
  happened, add `ends`.
- **Names of files.** Bills, health papers and tax papers begin with their day, for
  example `2026-12-08-electricity.md`. Statements begin with their month, for
  example `2026-11-bank.md`. Contracts, insurances and identity papers have a plain
  name, for example `gym.md`. The `date` in the labels at the top (the frontmatter)
  counts; the name only helps to find the document.

## Which type is right?

- **Contract.** Keeps what you agreed with somebody for a longer time, such as
  rent or internet. A contract sets what both sides owe each other over time; a
  bill asks for one sum.
- **Insurance.** Keeps what is insured, with whom and until when. If the other
  side pays only when something happens, it is an insurance; if it gives you
  something all the time, it is a contract.
- **Bill.** Asks for one sum of money and shows whether it is paid. A bill from a
  doctor is a bill; what the doctor found is health.
- **Statement.** Shows what went into an account and out of it, for example in one
  month. A paper that asks for a payment is a bill, whoever sends it; a statement
  only lists what has happened.
- **Health.** Keeps what a practice found, prescribed or gave, and when the next
  visit is due. A health paper says how somebody is; an identity paper says who
  somebody is.
- **Identity.** Keeps which papers prove who somebody is, and when they run out.
  An identity paper is shown to others as proof; a contract binds you to one
  other side.
- **Tax.** Keeps tax returns, letters from the tax office and receipts for the tax
  return. A bill stays a bill, paid or not; if you need it for the tax return,
  give it the label year.

## Questions the labels answer

The full answers from the examples are in
[`questions.yaml`](questions.yaml). They count for 24 December 2026.

1. Which insurance ends before June?
2. Which bills are not paid yet, and how much is that in all?
3. What do I have to cancel by the end of February if I do not want to keep it?
4. Which health and identity papers do we have for our child?
5. What have we collected for the tax year 2026?

The first answer counts the current terms. The car insurance in it can go on for
another year.
