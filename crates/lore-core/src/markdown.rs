//! Links and heading anchors in a Markdown body.

use std::collections::{BTreeMap, BTreeSet};

use pulldown_cmark::{Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

/// How a link was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkKind {
    /// An inline link or image, or a reference definition.
    Markdown,
    /// `[[target]]` or `[[target|label]]`.
    Wiki,
}

/// One link found in the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: LinkKind,
    pub target: String,
    /// File line of the link.
    pub line: usize,
}

/// What the body offers to the link checks and index generation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Body {
    pub links: Vec<Link>,
    /// GitHub-style heading slugs, repeats numbered `-1`, `-2`.
    pub anchors: BTreeSet<String>,
    /// Text of the first non-empty level-1 heading, if any.
    pub title: Option<String>,
}

/// Parses `body`, whose first line is file line `first_line`.
///
/// Text inside code fences, indented code and inline code is never read as a
/// link. Reference-style links are read from their definitions, so each
/// definition is checked once however often it is used, and one that no link
/// or image uses is not a link.
pub fn parse(body: &str, first_line: usize) -> Body {
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(body.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let line_of = |offset: usize| line_starts.partition_point(|&s| s <= offset) + first_line - 1;

    let options = Options::ENABLE_WIKILINKS
        | Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut out = Body::default();
    let mut slugger = Slugger::default();
    let mut heading: Option<(HeadingLevel, String)> = None;
    let mut used_labels: BTreeSet<String> = BTreeSet::new();

    let mut events = Parser::new_ext(body, options).into_offset_iter();
    for (event, range) in events.by_ref() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => heading = Some((level, String::new())),
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, text)) = heading.take() {
                    let trimmed = text.trim();
                    if level == HeadingLevel::H1 && out.title.is_none() && !trimmed.is_empty() {
                        out.title = Some(trimmed.to_string());
                    }
                    out.anchors.insert(slugger.slug(&text));
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, h)) = heading.as_mut() {
                    h.push_str(&text);
                }
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                id,
                ..
            })
            | Event::Start(Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            }) => {
                let kind = match link_type {
                    LinkType::Inline | LinkType::Autolink => LinkKind::Markdown,
                    LinkType::WikiLink { .. } => LinkKind::Wiki,
                    // Reference forms come from their definitions below.
                    LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                        used_labels.insert(id.to_string());
                        continue;
                    }
                    // Bare e-mail autolinks are never files.
                    _ => continue,
                };
                out.links.push(Link {
                    kind,
                    target: dest_url.to_string(),
                    line: line_of(range.start),
                });
            }
            _ => {}
        }
    }
    // Looking each label up lets the parser ignore letter case; two spellings
    // of one label find the same definition, kept once by its position.
    let known = events.reference_definitions();
    let used: BTreeMap<usize, _> = used_labels
        .iter()
        .filter_map(|label| known.get(label))
        .map(|def| (def.span.start, def))
        .collect();
    let mut definitions: Vec<Link> = used
        .values()
        .map(|def| Link {
            kind: LinkKind::Markdown,
            target: def.dest.to_string(),
            line: line_of(def.span.start),
        })
        .collect();
    definitions.sort_by(|a, b| (a.line, &a.target).cmp(&(b.line, &b.target)));
    out.links.extend(definitions);
    out
}

/// GitHub's heading slug: lower case, keep letters, digits, `_` and `-`,
/// turn spaces into `-`, drop everything else.
pub fn slugify(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

/// Numbers repeated slugs the way GitHub does (`x`, `x-1`, `x-2`).
#[derive(Default)]
struct Slugger {
    occurrences: BTreeMap<String, usize>,
}

impl Slugger {
    fn slug(&mut self, text: &str) -> String {
        let original = slugify(text);
        let mut slug = original.clone();
        while self.occurrences.contains_key(&slug) {
            let count = self.occurrences.entry(original.clone()).or_insert(0);
            *count += 1;
            slug = format!("{original}-{count}");
        }
        self.occurrences.insert(slug.clone(), 0);
        slug
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(body: &Body) -> Vec<(&str, usize, LinkKind)> {
        body.links
            .iter()
            .map(|l| (l.target.as_str(), l.line, l.kind))
            .collect()
    }

    #[test]
    fn finds_inline_reference_image_and_wiki_links_outside_code() {
        let text = "\
# Title

See [a](a.md), ![img](img/x.png) and [[Note]] and [[Other|label]].
Use [ref][r] twice: [again][r].

```
[not](in-fence.md) [[not-wiki]]
```

    [not](indented.md)

Inline `[not](code.md)` here.

[r]: docs/ref.md
";
        let body = parse(text, 5);
        assert_eq!(
            targets(&body),
            vec![
                ("a.md", 7, LinkKind::Markdown),
                ("img/x.png", 7, LinkKind::Markdown),
                ("Note", 7, LinkKind::Wiki),
                ("Other", 7, LinkKind::Wiki),
                ("docs/ref.md", 18, LinkKind::Markdown),
            ]
        );
    }

    #[test]
    fn only_used_reference_definitions_are_links() {
        let text = "\
[Full text][One  Label], [again][ONE label], [two][], [three], ![pic][four].

`[code][unused]` [^note]

[one label]: one.md
[TWO]: two.md
[three]: three.md
[four]: four.png
[unused]: unused.md
[two]: second-definition.md

[^note]: A footnote.
";
        let body = parse(text, 1);
        assert_eq!(
            targets(&body),
            vec![
                ("one.md", 5, LinkKind::Markdown),
                ("two.md", 6, LinkKind::Markdown),
                ("three.md", 7, LinkKind::Markdown),
                ("four.png", 8, LinkKind::Markdown),
            ]
        );
    }

    #[test]
    fn numbers_repeated_headings_like_github() {
        let body = parse(
            "# Setup\n## Setup\n### Setup\n## Setup-1 \n## API `v2` & more!\n",
            1,
        );
        let anchors: Vec<&str> = body.anchors.iter().map(String::as_str).collect();
        assert_eq!(
            anchors,
            vec!["api-v2--more", "setup", "setup-1", "setup-1-1", "setup-2"]
        );
    }

    #[test]
    fn slug_keeps_unicode_letters() {
        assert_eq!(slugify("Über Straße 2"), "über-straße-2");
        assert_eq!(slugify("C++ & Rust: a/b"), "c--rust-ab");
    }

    #[test]
    fn extracts_first_non_empty_h1_as_title() {
        let body = parse("## Sub\n\n# \n\n# First `Title`\n\n# Second Title\n", 1);
        assert_eq!(body.title.as_deref(), Some("First Title"));

        let no_h1 = parse("## Only H2\n\nSome text.\n", 1);
        assert_eq!(no_h1.title, None);
    }
}
