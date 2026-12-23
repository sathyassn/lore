---
type: report
title: Readings missing in July
date: 2026-07-21
kind: incident
about: /decisions/send-readings-every-ten-minutes.md
tags: [network, storage]
---

# Readings missing in July

*Made-up example. The Example Rain Gauge does not exist.*

- **What happened.** On 19 July no readings arrived for four hours.
- **Cause.** The router in the house was switched off.
- **Loss.** 24 readings. The station keeps only the last one.
- **Next.** That the station keeps only one reading is an
  [open fault](../faults/station-keeps-only-one-reading.md). The decision it
  touches is
  [Send the readings every ten minutes](../decisions/send-readings-every-ten-minutes.md).
