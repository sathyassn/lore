# Ready sets of document types

A document type says what kind of document something is, for example a decision,
a bill or a contract. Each document names its type and a few labels at its top.
With these, a person or a program can sort the documents and find the right ones.

There are four sets. Take the one that fits, or take types from several.

| Set | For | Types |
|---|---|---|
| [Technical project](technical-project/README.md) | software, devices, other technical things | decision, guide, plan, reference, report, fault |
| [Personal project](personal-project/README.md) | something you do for yourself | idea, plan, note, quote, purchase, result |
| [Personal affairs](personal-affairs/README.md) | the papers of a household | contract, insurance, bill, statement, health, identity, tax |
| [CodeFlow](codeflow/README.md) | a project that CodeFlow manages | decision, task, epic, spec, feedback, guide, plan, reference, report, research |

The set for CodeFlow is not copied: your `lore.yaml` names it with `extends: codeflow`.
Any other set can be named the same way. Then you write only what is different, and
[its page](codeflow/README.md#three-layers) shows how. The rest of this page is about the
first three sets.

**What works today.** All twelve commands are built: `lore init` sets up a folder,
`lore adopt` takes over existing documents, `lore new` makes a document, `lore set`
changes single labels, `lore move` moves a document with its links, `lore put` files
a paper with its note, `lore replace` names a successor, `lore check` checks labels,
links, dates, style and private data, `lore find` answers questions, `lore due` lists
dates that come due, `lore index` writes an index and manifest, and `lore privacy`
searches for private data.

## Start

1. Run `lore init --set personal-affairs` in the folder with your documents. It shows
   what it would write: the settings file `lore.yaml`, the folders of the types, the
   rules for Claude and Codex, and one line in `AGENTS.md`. In a Git folder this line
   goes into the `AGENTS.md` at the top of the repository, and the line `/index.md`
   goes into `.gitignore`. With `--write` it writes them. An existing `AGENTS.md` or
   `.gitignore` only gets its line; other files that are there already stay as they
   are. `--save-preview FILE` saves what it shows in FILE, also without `--write`, and
   `--preview FILE --write` later writes exactly that.
2. Make a document, for example
   `lore new bill "Electricity for November" --date 2026-12-08 --write`.
3. Fill in the labels that are empty, and write the text.
4. Run `lore check` in the folder. A line that begins with `stops` has to be
   repaired; a line that begins with `listed` is only a hint.

## Labels at the top of a document

The labels stand between two lines of `---` at the very top of a Markdown file:

```markdown
---
type: bill
title: Electricity for November
date: 2026-12-08
progress: open
due: 2026-12-29
amount: 74.30
currency: USD
tags: [home, electricity]
---

# Electricity for November

Not paid yet.
```

Rules for all sets:

- `type`, `title` and `date` stand on every document. A type may need one more
  label.
- Leave a label out if it does not apply or you do not know it. Do not write
  "none" or "unknown".
- The label `type` decides the type of a document. The folders are only a
  suggestion.
- `replaced_by` may stand on a document of any type, and none requires it. It names
  the document that has taken the place of this one, for example the new insurance
  on the old one.
- One document has one type. It comes from what the document is, not from what you
  use it for. A bill that you need for the tax return stays a bill.
- Use `tags` for everything else that the document is about.
- What a date already says gets no label of its own. An insurance has `ends`, so
  it needs no label for "ended".
- `status` says whether a reader can rely on the document. `progress` says how far the
  matter is, for example whether a bill is paid, a fault repaired or a plan carried out.
  No type has both.
- Name files with small letters and hyphens. A paper of one day or month, such as a
  bill or a report, begins with its date: `2026-12-08-electricity.md`. A document
  that lives longer, such as a contract or a guide, has a plain name: `gym.md`. All
  documents of one type use the same form. The settings file names it with
  `file_name`, as `day`, `month` or `plain`.
- The `date` in the labels at the top (the frontmatter) counts; the name only helps
  to find the document.
- Do not call a document `index.md` or `log.md`. The format below keeps these two
  names for lists.

## Folders

- **One folder for each type is the default.** The settings file names it with
  `folder`, for example `guides` for the type `guide`. New documents go there.
- **`also_in` names older places.** If documents of a type already lie in another
  folder, they can stay there, and `also_in` says where. The technical set shows it
  at the type `guide`: `also_in: [runbooks]`. Most types do not need it.
- **A matter may have its own folder** instead, for example `car/` for the
  insurance and the bills of one car. The type still stands in each document. Name
  such folders at the top of the settings file, for example `matters: [car]`.

`lore check` lists a document that lies in none of these folders.

## All labels

A label has the same name, form and meaning in every set. A dash means that the
set does not use it.

| Label | Form | Meaning | Technical | Project | Affairs |
|---|---|---|---|---|---|
| `type` | word | What kind of document this is. One of the types below. | yes | yes | yes |
| `title` | text | The name a person would call the document by. | yes | yes | yes |
| `date` | date | The day the document was decided, written, bought, signed or issued. | yes | yes | yes |
| `status` | word | The life of the document itself, whether one can rely on it now. | yes | - | - |
| `progress` | word | How far the matter is that the document is about. | yes | yes | yes |
| `kind` | word | A finer division within one type. The allowed words stand at the type. | yes | - | yes |
| `tags` | list of words | What the document is about, across all types. The words stand in tag_list. | yes | yes | yes |
| `due` | date | The day by which somebody has to act, for example pay, hand in or decide. | - | yes | yes |
| `ends` | date | The last day of the current term, validity, guarantee or offer, or the day by which a plan should be finished. | yes | yes | yes |
| `cancel_by` | date | The last day on which you can cancel, so that it does not go on after its end. | - | - | yes |
| `last_reviewed` | date | The last day for which a check is recorded that the text is still right. | yes | - | - |
| `about` | path | The one other document that this one belongs to. | yes | yes | - |
| `replaced_by` | path | The document that has taken the place of this one. | yes | yes | yes |
| `provider` | text | The company, shop, practice or person that the thing or service comes from. | - | yes | yes |
| `amount` | number | The sum of money, without a currency sign, with a point before the cents. | - | yes | yes |
| `currency` | word | The currency of the amount as three capital letters, for example USD. | - | yes | yes |
| `rating` | word | How well it worked. | - | yes | - |
| `audience` | word | For whom the text is written. | yes | - | - |
| `version` | text | The version of the thing that the document describes. Write it in quotes. | yes | - | - |
| `person` | word | The member of the household that the paper is about. Change the words to fit yours. | - | - | yes |
| `year` | number | The tax year for which the paper is needed, which is often not the year of its date. | - | - | yes |
| `resource` | path | The PDF, photo or other file that this note describes. It lies beside the note. | yes | yes | yes |

The forms:

- **Date:** year, month, day, for example `2026-12-24`.
- **Word:** letters and hyphens, no space, for example `birth-certificate`.
- **List of words:** in square brackets, for example `[storage, backup]`.
- **Path:** with `/` in front it starts at the top folder of your documents, for
  example `/decisions/store-readings-in-a-database.md`. Without it, it starts in
  the folder of the document, for example `car.pdf`. In the sets the top folder is
  `examples/`.

The words for `status` and `progress` mean the same at every type:

| Label | Word | Meaning |
|---|---|---|
| `status` | `draft` | Still being written or discussed. Do not rely on it yet. |
| `status` | `stable` | Finished and current. It holds or is in use. |
| `status` | `deprecated` | No longer current. It is kept only to look back. |
| `progress` | `open` | Somebody still has to act, for example pay, decide, repair or begin. |
| `progress` | `active` | Somebody is working on it now. |
| `progress` | `done` | Finished, for example paid, handed in, repaired or carried out. |
| `progress` | `dropped` | Given up or decided against. |

**When a term goes on by itself,** for example an insurance that nobody
cancelled, write the new `ends` and `cancel_by` into the document.

## How to choose tags

A tag connects documents of different types. "What do we have about the
internet?" finds the contract and the bill only if both carry `internet`.

1. **Look into `tag_list` first.** It stands in `lore.yaml` and names the tags in
   use, with what belongs to each. Take a word from there if it fits.
2. **Ask by which word you would look for the document in two years.** One to three
   tags are enough.
3. **Tag the thing and the larger thing.** The bill for the internet gets `home`
   and `internet`: one finds all costs of the flat, the other only this matter.
4. **Give the same tag to everything that belongs together:** the contract, its
   bills, a fault, the report about it.
5. **One word for one thing.** Use `internet`, never also `web` or `online`.
6. **Do not repeat another label.** The type, the company and the year have labels
   of their own.
7. **If no word fits,** make a new one. Write it into `tag_list`, and add it to the
   older documents that belong to it.

## PDFs, photos and other files

A PDF or a photo cannot carry these labels in the same way. Put a small note
beside it, with the same name and the ending `.md`. The note carries the labels,
and `resource` names the PDF or photo:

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

Everything happens in the one `lore.yaml` of your folder.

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
    file_name: day
    purpose: Keeps the papers about our animals, such as vaccinations.
    differs: A paper about an animal is pet; a paper about a person is health.
    required: [type, title, date, animal]
    optional: [due, provider]
```

**3. Write the first document,** `pets/2026-10-14-dog-vaccination.md`:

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

- **New word:** add it to the allowed words of the type, for example `pet` to the
  `kind` of an insurance. This needs no new type.
- **New label for one type:** add it under `labels` and name it under `optional`
  or `required` of that type.
- **New type:** make one only if the documents need other labels than every type
  you have. Otherwise a tag is enough.
- **Names:** use small letters, and `_` between two words of a label.
- **Never give a label from the table above another meaning.** Two sets could then
  no longer be searched together.
- **If you make a label required,** add it to the documents that you already have.

## The Open Knowledge Format

The documents in the three `examples/` folders follow the Open Knowledge Format
(OKF), version 0.2. This was checked by reading its text on 23 December 2026 and
comparing the examples with its three conditions in section 11:

- every Markdown file starts with a block of labels that can be read;
- every block has a `type` that is not empty;
- the names `index.md` and `log.md` are used only for the lists that the format
  describes. The examples have neither.

No program for the format was tried. The format leaves the list of types open and
allows labels of one's own. The settings file `lore.yaml` is ours and is not
part of it. A page without labels, such as a `README.md`, breaks the first
condition if it lies among your documents.

Where the format has a label with the same meaning, the sets use its name:

| In the format | In the sets | Same meaning? |
|---|---|---|
| `type`, `title` | `type`, `title` | Yes. |
| `tags` | `tags` | Yes. |
| `resource` | `resource` | Yes. The format allows any address; here it is always the file beside the note. |
| `status`: `draft`, `stable`, `deprecated` | `status` | Yes, with the same three words. Only decisions, guides and references carry it. |
| no label | `progress` | Its `status` is about the document. In the sets `progress` says how far a bill, a plan or a repair is. |
| `verified`: who checked, and the time | `last_reviewed` | No. Ours has only the day and says nothing about who. For the format such a document counts as not verified. |
| `generated`: who wrote it, and the time | `date` | No. Ours is the day of the matter, for example when a contract was signed. |
| `stale_after` | `ends` | No. The format means the day on which the text is out of date. Ours is the last day of a contract or a guarantee. |
| links in the text | `about`, `replaced_by` | The format has no label for them. The examples have the link in the text as well. |
| `description`, `sources` and the labels for computations | not used | You may add them as labels of your own, with the meaning of the format. |

**Without `status` the format reads a document as `stable`, which means ready for
use.** It does not mean that anybody checked the text. Without `verified` the format
still counts the document as not verified. `stable` also does not say whether an
insurance still runs. That is in `ends`.

## Test a program with the examples

Each set has a `questions.yaml` with five questions and their full answers. Open
the folder `examples/` of a set in the program, ask the question and compare the
documents it finds with the list. An answer is right only if nothing is missing
and nothing is added. The answers count for 24 December 2026; a program that
uses the date of today needs that date set.

`lore check` finds no fault in the examples. Here the settings lie one folder above
the documents, so the call names them:

```text
lore check sets/personal-affairs/examples --config sets/personal-affairs/lore.yaml --as-of 2026-12-24
```

## What was decided, and why

- **One settings file, `lore.yaml`.** Lore reads no other. The earlier `lore.json`
  is not read any more.
- **YAML for the settings.** The labels in the documents are written the same way,
  and the file may hold explanations.
- **The names of the Open Knowledge Format** where the meaning is the same, because
  nobody uses the sets yet and a later change would cost every user work.
- **`status` and `progress` are two labels.** In the format `status` is about the
  document. A paid bill is not a document that is out of date.
- **The type says what a document is, not what it is used for.** An unpaid bill filed
  as a tax paper would be missing among the unpaid bills and in their sum. The
  label `year` marks any paper that the tax return needs.
- **A decision against something is a decision that holds.** Name it by what holds,
  for example "No phone app", with the status `stable`.
- **Lore itself asks only for `type`, `title` and `date`.** Everything else stands
  at the types, because a household bill has no review date.
- **`checks: orphans: off` in the two personal sets.** Bills and contracts are found
  by their labels, so it is no fault when no document links to them.
- **Sections only for decisions.** `sections` names the headings Context, Decision
  and Consequences. `lore check --style` lists a missing one.
- **Few labels.** Three or four are required for each type, because every further
  one is work for each document.
