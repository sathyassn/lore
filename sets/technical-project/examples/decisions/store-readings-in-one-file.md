---
type: decision
title: Store the readings in one file
date: 2025-03-10
status: deprecated
replaced_by: /decisions/store-readings-in-a-database.md
tags: [storage]
---

# Store the readings in one file

*Made-up example. The Example Rain Gauge does not exist.*

## Context

There is one station, and a text file needs no other program.

## Decision

Every reading goes as one line into a single text file.

## Consequences

Two stations cannot write into the file at the same time.

Replaced on 16 February 2026 by
[Store the readings in a database](store-readings-in-a-database.md).
