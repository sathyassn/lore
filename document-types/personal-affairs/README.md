# Document types for personal affairs

Six types for the papers of a household. The settings are in
[`document-types.yaml`](document-types.yaml), the examples in
[`examples/`](examples/). All examples are made up.

What every label means, and how to add your own types and labels, is in the
[overview of all sets](../README.md).

**Keep the real folder private.** Such papers show health, money and identity.
Do not put them into a public or shared repository. Never write a passport
number, an account number or a password into a label or a note: say where the
paper lies instead.

## Labels of each type

Every document needs `type`, `title` and `date`. `topics` and `file` may stand
on every document. This table shows the rest.

| Type | Folder | Also needed | May have | Allowed words |
|---|---|---|---|---|
| `contract` | `contracts/` | `provider` | `ends`, `cancel_by` | |
| `insurance` | `insurance/` | `ends` | `provider`, `kind`, `cancel_by` | `kind`: `car`, `health`, `home`, `liability`, `life`, `travel` |
| `bill` | `bills/` | `status` | `due`, `amount`, `currency`, `provider` | `status`: `open`, `done` |
| `health` | `health/` | `person` | `kind`, `due`, `provider` | `kind`: `examination`, `letter`, `prescription`, `vaccination` |
| `identity` | `identity/` | `person` | `kind`, `ends` | `kind`: `birth-certificate`, `driving-licence`, `identity-card`, `passport` |
| `tax` | `tax/` | `year` | `kind`, `status`, `due` | `kind`: `assessment`, `receipt`, `return`; `status`: `open`, `done` |

- `person` is one of the words me, partner or child. Change these words in the
  settings file to fit your household.
- A bill that is `done` is paid. A tax return that is `done` is handed in.
- A contract without `ends` runs until somebody cancels it. When that has
  happened, add `ends`.

## Which type is right?

- **Contract.** Keeps what you agreed with somebody for a longer time, such as
  rent or internet. A contract sets what both sides owe each other over time; a
  bill asks for one sum.
- **Insurance.** Keeps what is insured, with whom and until when. If the other
  side pays only when something happens, it is an insurance; if it gives you
  something all the time, it is a contract.
- **Bill.** Asks for one sum of money and shows whether it is paid. A bill from a
  doctor is a bill; what the doctor found is health.
- **Health.** Keeps what a practice found, prescribed or gave, and when the next
  visit is due. A health paper says how somebody is; an identity paper says who
  somebody is.
- **Identity.** Keeps which papers prove who somebody is, and when they run out.
  An identity paper is shown to others as proof; a contract binds you to one
  other side.
- **Tax.** Keeps everything that counts for one tax year. A paper that you need
  for the tax return is tax, even if it began as a bill.

## Questions the labels answer

The full answers from the examples are in
[`questions.yaml`](questions.yaml). They count for 24 December 2026.

1. Which insurance ends before June?
2. Which bills are not paid yet, and how much is that in all?
3. What do I have to cancel by the end of February if I do not want to keep it?
4. Which health and identity papers do we have for our child?
5. What have we collected for the tax year 2026?
