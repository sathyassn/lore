---
type: decision
title: Send the readings every ten minutes
date: 2025-04-02
status: stable
tags: [network, battery]
---

# Send the readings every ten minutes

*Made-up example. The Example Rain Gauge does not exist.*

## Context

Sending every minute would empty the battery in about five weeks. Heavy rain is
still visible with ten minutes.

## Decision

The station collects readings and sends them every ten minutes.

## Consequences

If the connection fails, up to ten minutes are missing.
