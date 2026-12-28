---
id: ADR-0004
uid: 8205fdb6-f6ff-46dc-8430-0437842dd8f5
title: rustix for open folders and for exchanging two files
date: 2026-12-24
status: proposed
superseded_by: null
architecture_impact: the overview names the open folders, the exchange in one step and the package rustix
---

# ADR-0004: rustix for open folders and for exchanging two files

## Context

ADR-0003 asks for a new decision when a package is added. Two guarantees of
Lore need calls of the system that the standard library of Rust does not offer.
A collection must be read without leaving it, also if another program exchanges
a folder for a link during the run. And `lore set` must not lose a text that
another program saves in the moment in which Lore replaces the document.

## Decision

Lore takes `rustix`, locked at 1.1.6, with only its parts `std` and `fs`, and only
on Unix. `lore-core` opens the collection once and opens everything below it from
there, part by part, without following links. The writing goes into a third crate,
`lore-edit`, the only one that creates, changes or removes files; this replaces the
count of two crates in ADR-0003. `lore-edit` exchanges the old and
the new document in one step and compares the old one afterwards. On a disk that
cannot exchange two files in one step, `lore set` stops before it touches a
document, because a text could be lost there without notice. We write no unsafe code of our
own: `rustix` offers these calls as safe functions, so the unsafe part stays in
one package that many projects use. Its licence is Apache-2.0 WITH LLVM-exception,
Apache-2.0 or MIT, by choice, which fits the Apache-2.0 of this repository.

## Consequences

- The lock file has five more packages: `rustix`, `errno`, `linux-raw-sys`,
  `windows-sys` and `windows-link`. The last two are only locked and not built on
  macOS or Linux. `dependency_set_is_the_reviewed_one` lists all five.
- `lore set` does not work on some USB sticks and network disks.
- Lore protects against mistakes and against other programs that save at the same
  moment. It does not protect against somebody who deliberately exchanges its
  temporary names in the user's own folder.
- Where the system is not Unix, Lore reads through paths, without the guarantee.
  `lore set` stops before it writes on every system but macOS and Linux. Windows
  needs a way of its own.
- `rustix` can go again when the standard library offers both: opening a file or
  folder from an open folder without following links, and exchanging two files in
  one step. One of the two alone is not enough.

## Architecture impact

`docs/architecture.md`, "Overview": the paragraphs on reading through open folders
and on `rustix`. "core": the entries for `folder.rs` and `write.rs`.
