---
name: lore
description: Write, change and check documents in a folder that holds lore.yaml. Use before you create or edit a Markdown document there, and after you have changed one.
---

# Documents kept with Lore

The folder that holds `lore.yaml` is a collection. Each document there is one
Markdown file with labels between two lines of `---` at its top. `lore.yaml` names
the types of documents, the labels of each type and the words that a label may hold.
Read it before you write.

## A new document

1. Look first whether a document on the matter exists. Change that one instead of
   writing a second.
2. Choose the type in `lore.yaml`. `purpose` and `differs` say what it is for.
3. Run `lore new TYPE "TITLE"` inside the collection. It shows what it would write.
   With `--write` it makes the file in the right folder.
4. Fill in the labels that are empty. Never invent a value. Ask if you do not know it.

## A change

- Change labels with `lore set FILE LABEL=VALUE`, first without and then with
  `--write`.
- If a new document takes the place of an old one, name the new one in the label
  `replaced_by` of the old one. Do not delete the old one.
- Never put passwords, keys or tokens into a document.

## Afterwards

Run `lore check` in the collection. Repair every line that begins with `stops`. Read
the lines that begin with `listed`; they are hints.
