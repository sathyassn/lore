---
type: decision
title: Store the readings in a database
date: 2026-02-16
status: stable
tags: [storage, backup]
---

# Store the readings in a database

*Made-up example. The Example Rain Gauge does not exist.*

**Decision.** All readings go into one database on the small computer in the shed.

**Why.** A second station is planned, and both must be able to write at the same
time. The [single file](store-readings-in-one-file.md) cannot do that.

**What it costs.** Somebody has to make a backup every week and test it.
