---
owner: docs-team
status: active
source: synthetic fixture
last_reviewed: 2026-06-01
---

# Every kind of link

Each line below holds one link that works and one that does not.

- Document: [works](guides/timer.md), [broken](guides/tiemr.md)
- Heading here: [works](#every-kind-of-link), [broken](#every-kind)
- Heading there: [works](guides/timer.md#set-the-time), [broken](guides/timer.md#set_the_time)
- Picture: ![works](pictures/timer.png), ![broken](pictures/clock.png)
- Other file: [works](papers/timer.pdf), [broken](papers/clock.pdf)
- Elsewhere in the repository: [works](../../../Cargo.toml), [broken](../../../Cargo.tolm)
- Closing slash: [works](guides/), [broken](guides/timer.md/)
- Definition used: [works][timer], [broken][clock]
- Definition missing: [works][timer], [broken][never defined]
- Page by name: [[timer]], [[clock]]
- Page and heading: [[timer#Set the time]], [[timer#Set the date]]
- Picture by name: ![[timer.png]], ![[clock.png]]
- Number in brackets: [[1]](guides/timer.md), [[2]](guides/clock.md)
- HTML link: <a href="guides/timer.md">works</a>, <a href="guides/dial.md">broken</a>
- HTML picture: <img src="pictures/timer.png">, <img src="pictures/dial.png">

[timer]: guides/timer.md
[clock]: guides/watch.md
