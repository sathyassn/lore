---
type: plan
title: "Roadmap: Lore to its goal"
date: 2026-12-31
progress: active
---

# Roadmap: Lore to its goal

This page says where Lore is going and in which order. What Lore is, and what it
will not do, stands in [Product](../product.md).

## The goal

**Lore is one tool, for any repository or collection, that keeps documents correct
and private data out, builds an index and finds a document.** The goal is reached
when these four functions are on `main` and reviewed, Lore installs on a clean
computer, and it has checked three real places: a repository, the working folder of
an AI agent and a collection of documents.

## Next results

The order is the order of the table.

| | Result | Done when |
|---|---|---|
| 1 | **Lore 0.1.0, the first release,** with twelve commands, for macOS (Apple silicon) and Linux (x86-64) | The full test passes on exactly the released version. On a clean system of each kind, somebody installs it by the README, checks the download by its checksum, sets up a collection, files a document, finds it and moves it with its links. |
| 2 | **Lore 0.1.1: every command also answers in JSON,** so that other programs can use it. | Each of the twelve commands takes `--json` and gives one JSON document, for a result and for an error. |
| 3 | **Few false reports.** The five outside collections of the first count are checked again | A record gives the true, false and unclear reports of each check. The known false causes are gone, and no true report is lost without a named reason. |
| 4 | **Large collections and large papers** within a fixed limit of memory | A command that would go over the limit stops, names the limit and writes nothing. A large paper is filed without loading it whole. |
| 5 | **Three real places checked,** as the goal asks | A record for each of the three says what Lore found and what was corrected. This has no task yet. |

## Next tasks

The tasks are records in `project-management/tasks/`.

1. For 0.1.0, finish and close:
   - TSK-010, the first commands
   - TSK-018, move a document with its links
   - TSK-011, put, replace, adopt, the style check and the repair of links
   - TSK-015, label Lore's own documents
   - TSK-008, the changelog
   - TSK-014, build the release files with checksums
2. TSK-016, release Lore 0.1.0. It waits for the tasks above, except TSK-018, which
   its record does not name.
3. TSK-019, every command answers in JSON.
4. TSK-012, count the false reports again on five collections.
5. TSK-020, limit the memory of each command and file large papers in pieces.

TSK-013, Lore on Windows, has no place in this order. It waits for a Windows machine
to try it on.

## Where the live state is

This page holds the order, not the state: the state of each task stands in its record
in `project-management/tasks/`, and what is released stands in `CHANGELOG.md`.
