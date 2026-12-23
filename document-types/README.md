# Ready sets of document types

A document type says what kind of document something is, for example a decision,
a bill or a contract. Each document names its type and a few labels at its top.
With these, a person or a program can sort the documents and find the right ones.

There are three sets. Take the one that fits, or take types from several.

| Set | For | Types |
|---|---|---|
| [Technical project](technical-project/README.md) | software, devices, other technical things | decision, guide, plan, reference, report |
| [Personal project](personal-project/README.md) | something you do for yourself | idea, plan, note, purchase, result |
| [Personal affairs](personal-affairs/README.md) | the papers of a household | contract, insurance, bill, health, identity, tax |

**What works today.** The sets are files to copy and fill in by hand. No program
reads the settings files yet, Lore included. Which program will check and find
the documents is not decided.

## Start

1. Copy the `document-types.yaml` of a set into the folder with your documents.
2. Make the folders that you need, for example `bills/`.
3. Copy an example document, replace its content and delete the line that says
   it is made up.

## What a document looks like

The labels stand between two lines of `---` at the very top of a Markdown file:

```markdown
---
type: bill
title: Electricity for November
date: 2026-12-08
status: open
due: 2026-12-29
amount: 74.30
currency: USD
---

# Electricity for November

Not paid yet.
```

Rules for all sets:

- `type`, `title` and `date` stand on every document. A type may need one more
  label.
- Leave a label out if it does not apply or you do not know it. Do not write
  "none" or "unknown".
- The type in the document decides, not the folder. The folders are a suggestion
  that keeps things tidy.
- One document has one type. Use `topics` for everything else that it is about.
- What a date already says gets no label of its own. An insurance has `ends`, so
  it needs no label for "ended".

## All labels

A label has the same name, form and meaning in every set. A dash means that the
set does not use it.

| Label | Form | Meaning | Technical | Project | Affairs |
|---|---|---|---|---|---|
| `type` | word | What kind of document this is. One of the types below. | yes | yes | yes |
| `title` | text | The name a person would call the document by. | yes | yes | yes |
| `date` | date | The day the document was decided, written, bought, signed or issued. | yes | yes | yes |
| `status` | word | Where the matter stands now. | yes | yes | yes |
| `kind` | word | A finer division within one type. The allowed words stand at the type. | yes | - | yes |
| `topics` | list of words | What the document is about, across all types. You choose the words. | yes | yes | yes |
| `due` | date | The day by which somebody has to act, for example pay, hand in or decide. | - | yes | yes |
| `ends` | date | The last day on which it holds, or the day by which a plan should be finished. | yes | yes | yes |
| `cancel_by` | date | The last day on which you can cancel, so that it does not go on after its end. | - | - | yes |
| `last_reviewed` | date | The last day somebody checked that the text is still right. | yes | - | - |
| `about` | path | The one other document that this one belongs to. | yes | yes | - |
| `replaced_by` | path | The document that has taken the place of this one. | yes | - | - |
| `provider` | text | The company, shop, practice or person that the thing or service comes from. | - | yes | yes |
| `amount` | number | The sum of money, without a currency sign, with a point before the cents. | - | yes | yes |
| `currency` | word | The currency of the amount as three capital letters, for example USD. | - | yes | yes |
| `rating` | word | How well it worked. | - | yes | - |
| `audience` | word | For whom the text is written. | yes | - | - |
| `version` | text | The version of the thing that the document describes. Write it in quotes. | yes | - | - |
| `person` | word | The member of the household that the paper is about. Change the words to fit yours. | - | - | yes |
| `year` | number | The tax year that the paper counts for, which is often not the year of its date. | - | - | yes |
| `file` | file name | The PDF, photo or other file beside this note that the labels belong to. | yes | yes | yes |

The forms:

- **Date:** year, month, day, for example `2026-12-24`.
- **Word:** letters and hyphens, no space, for example `birth-certificate`.
- **List of words:** in square brackets, for example `[storage, backup]`.
- **Path:** starts at the top folder of your documents, for example
  `decisions/store-readings-in-a-database.md`. In the sets that is `examples/`.
- **File name:** the file lies in the same folder as the note.

The words for `status` mean the same everywhere. Each type allows only some of
them:

| Word | Meaning |
|---|---|
| `draft` | Being written or discussed. It does not hold yet. |
| `open` | Somebody still has to act, for example pay, hand in or decide. |
| `active` | It holds or is in use now. |
| `done` | Finished. Nothing is left to do. |
| `replaced` | Another document has taken its place. |
| `dropped` | Decided against or given up. |

## PDFs, photos and other files

A PDF or a photo cannot carry these labels in the same way. Put a small note
beside it, with the same name and the ending `.md`. The note carries the labels,
and `file` names the PDF or photo:

```text
contracts/
  rent-for-the-flat.md     the note with the labels
  rent-for-the-flat.pdf    the signed contract
```

Write into the note what you will search for later, for example the price or the
notice period. See
[the note](personal-affairs/examples/contracts/rent-for-the-flat.md) and
[its PDF](personal-affairs/examples/contracts/rent-for-the-flat.pdf). The
examples have no real photos; two drawings (`.svg`) stand in for them.

## Add your own type or label

Everything happens in the one `document-types.yaml` of your folder.

Example: you use the set for personal affairs and have a dog and a cat. You want
to find the papers from the vet for each animal.

**1. Add the label** at the end of the part `labels`:

```yaml
  animal:
    form: word
    meaning: The animal that the paper is about.
    words:
      dog: Our dog.
      cat: Our cat.
```

**2. Add the type** at the end of the part `types`. Take labels that exist
already where they fit; here these are `due` and `provider`:

```yaml
  pet:
    folder: pets
    purpose: Keeps the papers about our animals, such as vaccinations.
    differs: A paper about an animal is pet; a paper about a person is health.
    required: [type, title, date, animal]
    optional: [due, provider]
```

**3. Write the first document,** `pets/dog-vaccination.md`:

```markdown
---
type: pet
title: Vaccination of the dog
date: 2026-10-14
animal: dog
due: 2027-10-14
provider: Example Vet
---

# Vaccination of the dog

*Made-up example.* The next one is due in October 2027.
```

Now "Which vaccinations of the dog are due in 2027?" has an answer: type `pet`,
animal `dog`, `due` in 2027.

Rules for your own additions:

- **Only a new word?** Add it to the allowed words of the type, for example `pet`
  to the `kind` of an insurance. You need no new type for that.
- **New label for one type:** add it under `labels` and name it under `optional`
  or `required` of that type.
- **New type or new label?** Make a type only if the documents need other labels
  than every type you have. Otherwise a word in `topics` is enough.
- **Names:** use small letters, and `_` between two words of a label.
- **Never give a label from the table above another meaning.** Two sets could then
  no longer be searched together.
- **If you make a label required,** add it to the documents that you already have.

## Test a program with the examples

Each set has a `questions.yaml` with five questions and their full answers. Open
the folder `examples/` of a set in the program, ask the question and compare the
documents it finds with the list. An answer is right only if nothing is missing
and nothing is added. The answers count for 24 December 2026; a program that
uses the date of today needs that date set.

## What was decided, and why

- **Own settings file, not `lore.json`.** The present Lore refuses a `lore.json`
  with keys it does not know, and there a type can hold only a name, places and an
  age. The choice of a program is open, so the settings belong to none. If Lore
  reads them one day, that needs a change to its code.
- **YAML for the settings.** The labels in the documents are written the same way,
  and the file may hold explanations.
- **`type` in the document.** The open format on which the sets rest asks for a
  type on every document and leaves the list of types open. Nothing more about
  that format was checked, and nothing more is claimed here.
- **The present `lore check` and these sets.** By default it asks for `owner`,
  `status`, `source` and `last_reviewed` on every document, and it takes the type
  from the place of the file. The sets ask for less, because a household bill has
  no review date. `last_reviewed` has the same name, form and meaning in both. For
  a document that no longer holds, the sets say `replaced` or `dropped`, and Lore
  by default knows `archived` and `superseded`.
- **Few labels.** Three or four are required for each type, because every further
  one is work for each document.
- **One list of status words** for all types that have a status, so that a word
  never changes its meaning from type to type.
