---
type: guide
title: Edge Markdown
date: 2026-12-01
status: stable
last_reviewed: 2026-12-01
---

# Edge Markdown

## Inline code and fenced examples

See the recorded canary in `docs/reports/2026-12-28-canary.md`.

Inline examples are never links: `[not a link](missing.md)`, `[[NotWiki]]`, and `<a href="gone.md">`.

```markdown
[fenced link](missing.md)
[[FencedWiki]]
```

<!-- [commented link](missing.md) -->

Footnote reference[^1], task items, and reference link [roadmap][ROAD].

[^1]: Footnote body text.

- [x] Done
- [ ] Pending

[road]: ../plans/roadmap.md

Angle-bracket and query links: [style](<edge-style.md>) and [privacy](edge-privacy.md?view=raw#rfc-ranges-and-placeholders).

## Heading anchors

- [Ampersand](#foo--bar)
- [Quotes](#users-guide)
- [Code heading](#run-lore-check)

### Foo & Bar

Text.

### User's Guide

Text.

### Run `lore check`

Text.
