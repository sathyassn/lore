//! The YAML frontmatter block at the start of a document.

use std::collections::BTreeSet;

use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser};
use yaml_rust2::scanner::{Marker, TScalarStyle};

/// Where the frontmatter block sits in a document.
#[derive(Debug, PartialEq, Eq)]
pub enum Split<'a> {
    /// The document does not open with a `---` line.
    Missing,
    /// It opens with `---` but no closing `---` or `...` line follows.
    Unterminated,
    /// A complete block. `yaml` starts on file line 2.
    Block {
        yaml: &'a str,
        /// Byte offset where the body begins.
        body_offset: usize,
        /// File line number of the first body line.
        body_line: usize,
    },
}

/// Finds the frontmatter block. `text` has no byte order mark; line endings
/// may be `\n` or `\r\n`.
pub fn split(text: &str) -> Split<'_> {
    let mut lines = LineIter { text, pos: 0 };
    match lines.next() {
        Some((_, line)) if is_delimiter(line, false) => {}
        _ => return Split::Missing,
    }
    let yaml_start = lines.pos;
    let mut line_number = 1;
    while let Some((start, line)) = lines.next() {
        line_number += 1;
        if is_delimiter(line, true) {
            return Split::Block {
                yaml: &text[yaml_start..start],
                body_offset: lines.pos,
                body_line: line_number + 1,
            };
        }
    }
    Split::Unterminated
}

fn is_delimiter(line: &str, closing: bool) -> bool {
    let line = line.trim_end_matches([' ', '\t', '\r']);
    line == "---" || (closing && line == "...")
}

struct LineIter<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Iterator for LineIter<'a> {
    /// The start offset and the line without its `\n`.
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.text.len() {
            return None;
        }
        let start = self.pos;
        let rest = &self.text[start..];
        match rest.find('\n') {
            Some(i) => {
                self.pos = start + i + 1;
                Some((start, &rest[..i]))
            }
            None => {
                self.pos = self.text.len();
                Some((start, rest))
            }
        }
    }
}

/// A top-level frontmatter value, as far as the checks need it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldValue {
    /// Empty, `~` or `null`.
    Null,
    /// A scalar's text, as written once quotes are removed.
    Scalar(String),
    /// An empty list or mapping: `[]` or `{}`.
    Empty,
    /// A list or mapping with at least one entry, or an alias.
    Complex,
}

/// One entry of a plain list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The entry's text, as written once quotes are removed.
    pub text: String,
    /// Whether it stood without quotes.
    pub unquoted: bool,
    /// File line of the entry.
    pub line: usize,
}

/// One top-level field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub key: String,
    pub value: FieldValue,
    /// File line of the key.
    pub line: usize,
    /// Whether the value is a scalar that stood without quotes.
    pub unquoted: bool,
    /// The entries of a list that holds only scalars, also of an empty one.
    /// `None` for every other value.
    pub items: Option<Vec<Item>>,
}

/// The fields of a well-formed block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    /// The first occurrence of each key, in source order.
    pub fields: Vec<Field>,
    /// Every repeat of an already seen key.
    pub duplicates: Vec<Field>,
}

impl Fields {
    pub fn get(&self, key: &str) -> Option<&FieldValue> {
        self.fields.iter().find(|f| f.key == key).map(|f| &f.value)
    }
}

/// Why a block is not usable frontmatter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed {
    pub reason: String,
    /// File line, when the parser reports one.
    pub line: Option<usize>,
}

/// Parses a block whose first line is file line 2.
pub fn parse(yaml: &str) -> Result<Fields, Malformed> {
    const FIRST_LINE: usize = 2;
    let mut receiver = Receiver::default();
    let mut parser = Parser::new_from_str(yaml);
    if let Err(e) = parser.load(&mut receiver, false) {
        return Err(Malformed {
            reason: e.info().to_string(),
            line: Some(e.marker().line() + FIRST_LINE - 1),
        });
    }
    if let Some((reason, line)) = receiver.problem {
        return Err(Malformed {
            reason: reason.to_string(),
            line: Some(line + FIRST_LINE - 1),
        });
    }
    let mut out = receiver.fields;
    for field in out.fields.iter_mut().chain(out.duplicates.iter_mut()) {
        field.line += FIRST_LINE - 1;
        for item in field.items.iter_mut().flatten() {
            item.line += FIRST_LINE - 1;
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Receiver {
    depth: usize,
    expect_key: bool,
    key: Option<(String, usize)>,
    seen: BTreeSet<String>,
    /// While inside a field's list or mapping: whether it has had no entry.
    nested_empty: bool,
    /// The entries of the open list, as long as it holds only scalars.
    items: Option<Vec<Item>>,
    fields: Fields,
    problem: Option<(&'static str, usize)>,
}

impl Receiver {
    fn record(&mut self, value: FieldValue, unquoted: bool) {
        let items = self.items.take();
        if let Some((key, line)) = self.key.take() {
            let field = Field {
                key,
                value,
                line,
                unquoted,
                items,
            };
            if self.seen.insert(field.key.clone()) {
                self.fields.fields.push(field);
            } else {
                self.fields.duplicates.push(field);
            }
        }
        self.expect_key = true;
    }

    fn fail(&mut self, reason: &'static str, mark: Marker) {
        if self.problem.is_none() {
            self.problem = Some((reason, mark.line()));
        }
    }
}

impl MarkedEventReceiver for Receiver {
    fn on_event(&mut self, event: Event, mark: Marker) {
        if self.problem.is_some() {
            return;
        }
        match (self.depth, event) {
            (_, Event::StreamStart | Event::StreamEnd | Event::Nothing)
            | (_, Event::DocumentStart | Event::DocumentEnd) => {}
            (0, Event::MappingStart(..)) => {
                self.depth = 1;
                self.expect_key = true;
            }
            (0, Event::Scalar(text, TScalarStyle::Plain, ..)) if is_null(&text) => {}
            (0, _) => self.fail("frontmatter is not a mapping of fields", mark),
            (1, Event::MappingEnd) => self.depth = 0,
            (1, Event::Scalar(text, ..)) if self.expect_key => {
                self.key = Some((text, mark.line()));
                self.expect_key = false;
            }
            (1, _) if self.expect_key => self.fail("a field name is not plain text", mark),
            (1, Event::Scalar(text, style, ..)) => {
                let unquoted = style == TScalarStyle::Plain;
                let value = if unquoted && is_null(&text) {
                    FieldValue::Null
                } else {
                    FieldValue::Scalar(text)
                };
                self.record(value, unquoted);
            }
            (1, Event::Alias(_)) => self.record(FieldValue::Complex, false),
            // A field's list or mapping is recorded when it closes, once it
            // is known whether it had any entry.
            (1, event @ (Event::MappingStart(..) | Event::SequenceStart(..))) => {
                self.depth = 2;
                self.nested_empty = true;
                self.items = matches!(event, Event::SequenceStart(..)).then(Vec::new);
            }
            (2, Event::MappingEnd | Event::SequenceEnd) => {
                self.depth = 1;
                let value = if self.nested_empty {
                    FieldValue::Empty
                } else {
                    FieldValue::Complex
                };
                self.record(value, false);
            }
            (_, Event::MappingStart(..) | Event::SequenceStart(..)) => {
                self.nested_empty = false;
                self.items = None;
                self.depth += 1;
            }
            (_, Event::MappingEnd | Event::SequenceEnd) => self.depth -= 1,
            (_, Event::Scalar(text, style, ..)) => {
                self.nested_empty = false;
                if let Some(items) = &mut self.items {
                    items.push(Item {
                        text,
                        unquoted: style == TScalarStyle::Plain,
                        line: mark.line(),
                    });
                }
            }
            (_, Event::Alias(_)) => {
                self.nested_empty = false;
                self.items = None;
            }
        }
    }
}

fn is_null(text: &str) -> bool {
    matches!(text, "" | "~" | "null" | "Null" | "NULL")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_blocks_with_lf_and_crlf() {
        let text = "---\r\nowner: a\r\n---\r\n# Title\r\n";
        match split(text) {
            Split::Block {
                yaml,
                body_offset,
                body_line,
            } => {
                assert_eq!(yaml, "owner: a\r\n");
                assert_eq!(&text[body_offset..], "# Title\r\n");
                assert_eq!(body_line, 3 + 1);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(split("# No frontmatter\n"), Split::Missing);
        assert_eq!(split("---\nowner: a\n"), Split::Unterminated);
        assert!(matches!(split("---\n---\n"), Split::Block { yaml: "", .. }));
        assert!(matches!(split("---\nx: 1\n...\nbody"), Split::Block { .. }));
    }

    #[test]
    fn parses_fields_and_finds_duplicates() {
        let fields =
            parse("owner: team\nstatus: draft\nowner: other\ntags: [a, b]\nsource:\n").unwrap();
        assert_eq!(
            fields.get("owner"),
            Some(&FieldValue::Scalar("team".into()))
        );
        assert_eq!(fields.get("tags"), Some(&FieldValue::Complex));
        assert_eq!(fields.get("source"), Some(&FieldValue::Null));
        assert_eq!(fields.duplicates.len(), 1);
        assert_eq!(fields.duplicates[0].key, "owner");
        assert_eq!(fields.duplicates[0].line, 4);
        assert_eq!(fields.fields[0].line, 2);
    }

    #[test]
    fn empty_and_non_empty_collections_differ() {
        let fields = parse(
            "a: []\nb: {}\nc: [x]\nd: {k: v}\ne:\n  - x\nf: [[]]\ng: [~]\nh: !!seq []\nlast: 1\n",
        )
        .unwrap();
        assert_eq!(fields.get("a"), Some(&FieldValue::Empty));
        assert_eq!(fields.get("b"), Some(&FieldValue::Empty));
        assert_eq!(fields.get("c"), Some(&FieldValue::Complex));
        assert_eq!(fields.get("d"), Some(&FieldValue::Complex));
        assert_eq!(fields.get("e"), Some(&FieldValue::Complex));
        assert_eq!(fields.get("f"), Some(&FieldValue::Complex));
        assert_eq!(fields.get("g"), Some(&FieldValue::Complex));
        assert_eq!(fields.get("h"), Some(&FieldValue::Empty));
        assert_eq!(fields.get("last"), Some(&FieldValue::Scalar("1".into())));
        let keys: Vec<&str> = fields.fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, ["a", "b", "c", "d", "e", "f", "g", "h", "last"]);
        assert_eq!(fields.fields[4].line, 6);
    }

    #[test]
    fn a_plain_list_keeps_its_entries_and_a_value_its_quotes() {
        let fields = parse(
            "tags: [storage, \"2026\"]\npaths:\n  - a.pdf\n  - b.pdf\nnone: []\n\
             mixed: [a, [b]]\nmap: {a: b}\nyear: 2026\nversion: '1.10'\nopen:\n",
        )
        .unwrap();
        let field = |key: &str| fields.fields.iter().find(|f| f.key == key).unwrap();
        let items = |key: &str| {
            field(key).items.as_ref().map(|items| {
                items
                    .iter()
                    .map(|i| (i.text.as_str(), i.unquoted, i.line))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            items("tags"),
            Some(vec![("storage", true, 2), ("2026", false, 2)])
        );
        assert_eq!(
            items("paths"),
            Some(vec![("a.pdf", true, 4), ("b.pdf", true, 5)])
        );
        assert_eq!(items("none"), Some(vec![]));
        assert_eq!(items("mixed"), None);
        assert_eq!(items("map"), None);
        assert_eq!(items("year"), None);
        assert!(field("year").unquoted);
        assert!(!field("version").unquoted);
        assert!(!field("tags").unquoted);
        assert!(field("open").unquoted);
    }

    #[test]
    fn nested_values_do_not_leak_into_top_level() {
        let fields = parse("meta:\n  owner: x\n  owner: y\nowner: z\n").unwrap();
        assert_eq!(fields.get("owner"), Some(&FieldValue::Scalar("z".into())));
        assert!(fields.duplicates.is_empty());
    }

    #[test]
    fn rejects_malformed_blocks() {
        assert!(parse("owner: [unclosed\n").is_err());
        assert!(parse("- a\n- b\n").is_err());
        assert!(parse("just text\n").is_err());
        assert!(parse("? [a, b]\n: c\n").is_err());
        assert_eq!(parse("").unwrap(), Fields::default());
    }
}
