//! Changes single labels in the block at the top of a document. Only the
//! bytes of the named labels change: the block is never written anew from a
//! parsed form. Whatever cannot be placed for certain is refused.

use lore_core::frontmatter::{self, Field, FieldValue, Fields, Split};

/// A new value and how it is written where the old one had no quotes. Quotes
/// that are there stay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A text: in quotes if YAML would read it as anything else.
    Text(String),
    /// A date or a number that the caller has checked: without quotes.
    Plain(String),
}

/// What happens to one label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Gives the label this value. A label that is not there becomes the last
    /// line of the block.
    Set(Value),
    /// Removes the label with its value.
    Remove,
    /// Adds one entry to a list.
    AddItem(String),
    /// Removes one entry from a list; with the last one of a list that has a
    /// line for each entry, the label goes too.
    RemoveItem(String),
    /// Writes the second text in the place of the first one, which is the
    /// value of the label or an entry of its list.
    Exchange(String, String),
    /// Gives the label another name.
    Rename(String),
}

/// A line that differs, without its line end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineChange {
    /// The line in the old document, or in the new one if the line is new.
    pub line: usize,
    pub old: Option<String>,
    pub new: Option<String>,
}

/// A document after the change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    pub text: String,
    /// Empty if there was nothing to change.
    pub lines: Vec<LineChange>,
}

/// Why a document is left as it is: the line, if one is to blame, the cause
/// and the next step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub line: Option<usize>,
    pub message: String,
}

fn refuse<T>(line: usize, message: impl Into<String>) -> Result<T, Refused> {
    Err(Refused {
        line: Some(line),
        message: message.into(),
    })
}

/// Makes `changes` in `text`, one after the other.
pub fn change(text: &str, changes: &[(String, Change)]) -> Result<Edited, Refused> {
    let mut block = Block::of(text)?;
    let old = block.lines.clone();
    for (label, change) in changes {
        block.apply(label, change)?;
    }
    Ok(Edited {
        lines: differences(&old, &block.lines),
        text: block.text(),
    })
}

/// One line of the block, with its line end.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    /// Its number in the old document; `None` for a new line.
    origin: Option<usize>,
    text: String,
}

/// A document with its label block in single lines.
struct Block<'a> {
    /// A byte order mark, if there is one, and the opening line.
    head: &'a str,
    lines: Vec<Line>,
    /// The closing line and everything below it.
    tail: &'a str,
}

/// The file line of the first line of a block.
const FIRST_LINE: usize = 2;

/// What YAML takes for blank. A no-break space is a part of the value.
const BLANK: [char; 4] = [' ', '\t', '\r', '\n'];

/// Whether what a label holds after a change is what was wanted.
type Check<'c> = Box<dyn Fn(&Block, Option<&Field>) -> bool + 'c>;

/// Where a label stands in the block.
struct Place {
    /// Its line, and the line behind its last one, both as places in `lines`.
    at: usize,
    end: usize,
    /// The bytes of its name in the line, with quotes, and the place behind
    /// the colon.
    name: (usize, usize),
    colon: usize,
}

/// What stands behind the colon of a label, as bytes of the line.
enum Held {
    Nothing,
    Scalar(usize, usize),
    /// A list in brackets on one line: its first bracket, the place behind its
    /// last one, and the bytes of its entries.
    Inline {
        open: usize,
        end: usize,
        items: Vec<(usize, usize)>,
    },
    /// A list with a line for each entry: the line and the bytes of each.
    Block(Vec<(usize, usize, usize)>),
}

impl<'a> Block<'a> {
    fn of(text: &'a str) -> Result<Self, Refused> {
        let bare = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mark = text.len() - bare.len();
        let yaml = match frontmatter::split(bare) {
            Split::Block { yaml, .. } => yaml,
            Split::Missing => {
                return Err(Refused {
                    line: None,
                    message: "has no labels yet. Add them by hand at the very top: a line ---, the labels, and another line ---.".to_string(),
                })
            }
            Split::Unterminated => {
                return refuse(
                    1,
                    "the labels have no end. Put a line --- below the last one.",
                )
            }
        };
        let start = mark + bare.find('\n').map_or(bare.len(), |i| i + 1);
        let mut line = FIRST_LINE - 1;
        let block = Block {
            head: &text[..start],
            lines: yaml
                .split_inclusive('\n')
                .map(|text| {
                    line += 1;
                    Line {
                        origin: Some(line),
                        text: text.to_string(),
                    }
                })
                .collect(),
            tail: &text[start + yaml.len()..],
        };
        for (at, line) in block.lines.iter().enumerate() {
            // YAML would count one line more here than every editor does.
            if line.text.trim_end_matches(['\r', '\n']).contains('\r') {
                return refuse(
                    at + FIRST_LINE,
                    "a line end in the middle of the line. Remove it, then run again.",
                );
            }
        }
        let fields = block.fields()?;
        if let Some(twice) = fields.duplicates.first() {
            let first = fields.fields.iter().find(|f| f.key == twice.key);
            return refuse(
                twice.line,
                format!(
                    "{} stands twice (lines {} and {}). Remove one.",
                    twice.key,
                    first.map_or(0, |f| f.line),
                    twice.line
                ),
            );
        }
        let braces = |line: &Line| line.text.trim_start_matches(BLANK).starts_with('{');
        if let Some(at) = block.lines.iter().position(|l| !is_idle(&l.text)) {
            if braces(&block.lines[at]) {
                return refuse(
                    at + FIRST_LINE,
                    "all labels stand in braces. Change them by hand.",
                );
            }
        }
        Ok(block)
    }

    fn yaml(&self) -> String {
        self.lines.iter().map(|line| &*line.text).collect()
    }

    fn text(&self) -> String {
        [self.head, &self.yaml(), self.tail].concat()
    }

    fn fields(&self) -> Result<Fields, Refused> {
        frontmatter::parse(&self.yaml()).map_err(|bad| Refused {
            line: bad.line,
            message: format!(
                "the frontmatter cannot be read ({}). Repair the line, then run again.",
                bad.reason
            ),
        })
    }

    /// Makes one change and reads the result again: the label holds what it
    /// should, and every other label what it held before.
    fn apply(&mut self, label: &str, change: &Change) -> Result<(), Refused> {
        let before = self.fields()?;
        let place = self.place(&before, label)?;
        let line = place.as_ref().map_or(0, |p| p.at + FIRST_LINE);
        let had = before.fields.iter().find(|f| f.key == label);
        let mut now = label;
        let mut is_right: Check = Box::new(|_, field| field.is_none());
        match change {
            Change::Set(value) => {
                if !had.is_some_and(|field| holds(field, value)) {
                    self.set(place, label, value)?;
                }
                is_right = Box::new(|_, field| field.is_some_and(|field| holds(field, value)));
            }
            Change::Remove => {
                if let Some(place) = place {
                    self.remove(&place, label)?;
                }
            }
            Change::AddItem(item) | Change::RemoveItem(item) => {
                let mut items = self.items(place.as_ref(), label)?;
                let is_there = items.contains(item);
                if matches!(change, Change::AddItem(_)) {
                    if !is_there {
                        self.add_item(place, label, item)?;
                        items.push(item.clone());
                    }
                } else if let (true, Some(place)) = (is_there, place) {
                    self.remove_item(&place, label, item)?;
                    items.retain(|other| other != item);
                }
                is_right = Box::new(move |block, _| {
                    let now = block.fields().and_then(|f| block.place(&f, label));
                    let now = now.and_then(|place| block.items(place.as_ref(), label));
                    now.is_ok_and(|now| now == items)
                });
            }
            Change::Exchange(old, new) => {
                let mut values = self.values(place.as_ref(), label)?;
                if let Some(place) = place.filter(|_| values.contains(old)) {
                    self.exchange(&place, label, old, new)?;
                }
                for value in values.iter_mut().filter(|value| *value == old) {
                    value.clone_from(new);
                }
                is_right = Box::new(move |block, _| {
                    let now = block.fields().and_then(|f| block.place(&f, label));
                    let now = now.and_then(|place| block.values(place.as_ref(), label));
                    now.is_ok_and(|now| now == values)
                });
            }
            Change::Rename(new) => {
                now = new;
                let there = before.fields.iter().find(|f| f.key == *new);
                match (&place, there) {
                    (Some(_), Some(field)) => {
                        return refuse(field.line, format!("{new} is there already. Remove one."))
                    }
                    (None, None) => {
                        return Err(Refused {
                            line: None,
                            message: format!("has no label {label}."),
                        })
                    }
                    (None, Some(_)) => return Ok(()), // An earlier call did it.
                    (Some(place), None) => self.rename(place, new)?,
                }
                let had = had.map(|field| field.value.clone());
                is_right = Box::new(move |_, field| field.map(|f| &f.value) == had.as_ref());
            }
        }
        // Lore's own result is never written unread.
        let others = |fields: &Fields, name: &str| -> Vec<(String, FieldValue)> {
            let all = fields.fields.iter().filter(|f| f.key != name);
            all.map(|f| (f.key.clone(), f.value.clone())).collect()
        };
        let after = self.fields();
        let passed = after.is_ok_and(|after| {
            after.duplicates.is_empty()
                && others(&before, label) == others(&after, now)
                && is_right(self, after.fields.iter().find(|f| f.key == now))
        });
        if passed {
            Ok(())
        } else {
            refuse(
                line.max(1),
                "Lore's own result did not pass its check. Please report this.",
            )
        }
    }

    /// Finds `label`, which the parser has seen, in the lines.
    fn place(&self, fields: &Fields, label: &str) -> Result<Option<Place>, Refused> {
        let Some(n) = fields.fields.iter().position(|f| f.key == label) else {
            return Ok(None);
        };
        let line = fields.fields[n].line;
        let at = line - FIRST_LINE;
        let end = fields
            .fields
            .get(n + 1)
            .map_or(self.lines.len(), |next| next.line - FIRST_LINE);
        let text = self.lines[at].text.as_str();
        let start = text.len() - text.trim_start_matches(BLANK).len();
        let close = match text[start..].chars().next() {
            Some(quote @ ('"' | '\'')) => closing_quote(text, start, quote),
            Some('?' | '&' | '*' | '!' | '{' | '[') | None => None,
            Some(_) => text[start..]
                .match_indices(':')
                .map(|(i, _)| start + i)
                .find(|i| text[i + 1..].chars().next().is_none_or(char::is_whitespace))
                .map(|i| start + text[start..i].trim_end_matches(BLANK).len()),
        };
        let place = close.and_then(|close| {
            let rest = &text[close..];
            let colon = close + rest.len() - rest.trim_start_matches(BLANK).len();
            text[colon..].starts_with(':').then_some(Place {
                at,
                end,
                name: (start, close),
                colon: colon + 1,
            })
        });
        match place {
            Some(place) => Ok(Some(place)),
            None => refuse(
                line,
                format!(
                    "{label} is written in a form that Lore does not change. Change it by hand."
                ),
            ),
        }
    }

    /// The lines below the label that belong to its value.
    fn below(&self, place: &Place) -> Vec<usize> {
        (place.at + 1..place.end)
            .filter(|i| !is_idle(&self.lines[*i].text))
            .collect()
    }

    fn held(&self, place: &Place, label: &str) -> Result<Held, Refused> {
        let line = place.at + FIRST_LINE;
        let no = |what: &str| refuse(line, format!("{label} {what}. Change it by hand."));
        let text = self.lines[place.at].text.as_str();
        let rest = &text[place.colon..];
        let start = place.colon + rest.len() - rest.trim_start_matches(BLANK).len();
        let below = self.below(place);
        match text[start..].chars().next() {
            Some('&') => no("has an anchor"),
            Some('*') => no("points at an anchor"),
            Some('!') => no("has a YAML tag"),
            Some('|' | '>') => no("is a text over several lines"),
            Some('{') => no("is a nested value"),
            Some('[') => match inline_items(text, start) {
                Ok((items, end)) if below.is_empty() => Ok(Held::Inline {
                    open: start,
                    end,
                    items,
                }),
                Ok(_) | Err(Inline::Open) => no("is a list in brackets over several lines"),
                Err(Inline::Nested) => no("is a nested value"),
            },
            None | Some('#') if below.is_empty() => Ok(Held::Nothing),
            None | Some('#') => {
                let mut items = Vec::new();
                for at in below {
                    let text = self.lines[at].text.as_str();
                    let dash = text.len() - text.trim_start_matches(BLANK).len();
                    let first = items.first().map(|(at, _, _): &(usize, usize, usize)| *at);
                    let same = first.is_none_or(|first| indent(&self.lines[first].text) == dash);
                    let entry = text[dash..].strip_prefix('-').filter(|entry| {
                        same && entry.starts_with([' ', '\t']) && !entry.trim().is_empty()
                    });
                    let Some(entry) = entry else {
                        return no(if text[dash..].starts_with('-') {
                            "is a nested value"
                        } else {
                            "is a value over several lines"
                        });
                    };
                    let start = text.len() - entry.trim_start_matches(BLANK).len();
                    match scalar_end(text, start, false) {
                        Some(end) => items.push((at, start, end)),
                        None => return no("is a nested value"),
                    }
                }
                Ok(Held::Block(items))
            }
            Some(_) => match scalar_end(text, start, false) {
                Some(end) if below.is_empty() => Ok(Held::Scalar(start, end)),
                _ => no("is a text over several lines"),
            },
        }
    }

    /// The entries of the list that a label holds.
    fn items(&self, place: Option<&Place>, label: &str) -> Result<Vec<String>, Refused> {
        let Some(place) = place else {
            return Ok(Vec::new());
        };
        let text = |at: usize, start: usize, end: usize| read(&self.lines[at].text[start..end]);
        match self.held(place, label)? {
            Held::Nothing => Ok(Vec::new()),
            Held::Scalar(start, end) if is_null(&self.lines[place.at].text[start..end]) => {
                Ok(Vec::new())
            }
            Held::Scalar(..) => refuse(
                place.at + FIRST_LINE,
                format!("{label} is one value and not a list. Change it by hand."),
            ),
            Held::Inline { items, .. } => {
                Ok(items.iter().map(|(s, e)| text(place.at, *s, *e)).collect())
            }
            Held::Block(items) => Ok(items.iter().map(|(at, s, e)| text(*at, *s, *e)).collect()),
        }
    }

    /// The entries of the list that a label holds, or its one value.
    fn values(&self, place: Option<&Place>, label: &str) -> Result<Vec<String>, Refused> {
        if let Some(place) = place {
            if let Held::Scalar(start, end) = self.held(place, label)? {
                return Ok(vec![read(&self.lines[place.at].text[start..end])]);
            }
        }
        self.items(place, label)
    }

    fn exchange(
        &mut self,
        place: &Place,
        label: &str,
        old: &str,
        new: &str,
    ) -> Result<(), Refused> {
        let mut in_brackets = false;
        let places = match self.held(place, label)? {
            Held::Nothing => Vec::new(),
            Held::Scalar(start, end) => vec![(place.at, start, end)],
            Held::Inline { items, .. } => {
                in_brackets = true;
                let items = items.into_iter();
                items.map(|(start, end)| (place.at, start, end)).collect()
            }
            Held::Block(items) => items,
        };
        // From the end, so that the places before it stay right.
        for (at, start, end) in places.into_iter().rev() {
            let text = &mut self.lines[at].text;
            if read(&text[start..end]) == old {
                let quote = text[start..].chars().next().filter(|c| "\"'".contains(*c));
                let new = written(&Value::Text(new.to_string()), quote, in_brackets)?;
                text.replace_range(start..end, &new);
            }
        }
        Ok(())
    }

    fn set(&mut self, place: Option<Place>, label: &str, value: &Value) -> Result<(), Refused> {
        let Some(place) = place else {
            let value = written(value, None, false)?;
            return self.append(label, &value);
        };
        match self.held(&place, label)? {
            Held::Nothing => {
                let value = written(value, None, false)?;
                self.fill(&place, &value);
            }
            Held::Scalar(start, end) => {
                let text = &mut self.lines[place.at].text;
                let quote = text[start..].chars().next().filter(|c| "\"'".contains(*c));
                let value = written(value, quote, false)?;
                text.replace_range(start..end, &value);
            }
            Held::Inline { .. } | Held::Block(_) => {
                return refuse(
                    place.at + FIRST_LINE,
                    format!("{label} is a list. Use {label}+= or {label}-= for one entry."),
                )
            }
        }
        Ok(())
    }

    /// Writes `value` behind the colon of a label that holds nothing.
    fn fill(&mut self, place: &Place, value: &str) {
        let text = &mut self.lines[place.at].text;
        let rest = text[place.colon..].trim_end_matches(['\r', '\n']);
        let is_spaced = rest.starts_with([' ', '\t']);
        let behind = &rest[usize::from(is_spaced)..];
        let at = place.colon + usize::from(is_spaced);
        let value = [
            if is_spaced { "" } else { " " },
            value,
            if behind.starts_with('#') { " " } else { "" },
        ]
        .concat();
        text.insert_str(at, &value);
    }

    /// Adds a label as the last line of the block, with the line end and the
    /// indentation that the block has.
    fn append(&mut self, label: &str, value: &str) -> Result<(), Refused> {
        let last = self.lines.last().map_or(self.head, |line| &*line.text);
        let end = if last.ends_with("\r\n") { "\r\n" } else { "\n" };
        let first = self.lines.iter().find(|line| !is_idle(&line.text));
        let space = first.map_or("", |line| &line.text[..indent(&line.text)]);
        let label = written(&Value::Text(label.to_string()), None, false)?;
        let text = format!("{space}{label}: {value}{end}");
        self.lines.push(Line { origin: None, text });
        Ok(())
    }

    fn remove(&mut self, place: &Place, label: &str) -> Result<(), Refused> {
        let mut gone = vec![(place.at, place.colon)];
        match self.held(place, label)? {
            Held::Nothing => {}
            Held::Scalar(_, end) | Held::Inline { end, .. } => gone[0].1 = end,
            Held::Block(items) => gone.extend(items.iter().map(|(at, _, end)| (*at, *end))),
        }
        self.remove_lines(&gone);
        Ok(())
    }

    /// Removes these lines, each given with the place where its value ends. A
    /// comment behind it stays as a line of its own, as far to the right as
    /// the first of the lines was.
    fn remove_lines(&mut self, gone: &[(usize, usize)]) {
        let Some((first, _)) = gone.first() else {
            return;
        };
        let text = &self.lines[*first].text;
        let space = text[..indent(text)].to_string();
        for (at, end) in gone.iter().rev() {
            let text = &mut self.lines[*at].text;
            let behind = text[*end..].trim_start_matches(BLANK);
            if behind.starts_with('#') {
                *text = format!("{space}{behind}");
            } else {
                self.lines.remove(*at);
            }
        }
    }

    fn add_item(&mut self, place: Option<Place>, label: &str, item: &str) -> Result<(), Refused> {
        let value = Value::Text(item.to_string());
        let inline = written(&value, None, true)?;
        let Some(place) = place else {
            return self.append(label, &format!("[{inline}]"));
        };
        match self.held(&place, label)? {
            Held::Nothing => self.fill(&place, &format!("[{inline}]")),
            Held::Scalar(start, end) => {
                let text = &mut self.lines[place.at].text;
                text.replace_range(start..end, &format!("[{inline}]"));
            }
            Held::Inline { open, items, .. } => {
                let text = &mut self.lines[place.at].text;
                match items.last() {
                    None => text.insert_str(open + 1, &inline),
                    Some((_, end)) => {
                        // A comma may stand behind the last entry already.
                        let rest = text[*end..].trim_start_matches(BLANK);
                        let comma = text.len() - rest.len();
                        if rest.starts_with(',') {
                            text.insert_str(comma + 1, &format!(" {inline}"));
                        } else {
                            text.insert_str(*end, &format!(", {inline}"));
                        }
                    }
                }
            }
            Held::Block(items) => {
                let Some((at, start, _)) = items.last() else {
                    return refuse(place.at + FIRST_LINE, format!("{label} holds no entry."));
                };
                let last = &self.lines[*at].text;
                let end = if last.ends_with("\r\n") { "\r\n" } else { "\n" };
                let item = written(&value, None, false)?;
                let text = format!("{}{item}{end}", &last[..*start]);
                self.lines.insert(at + 1, Line { origin: None, text });
            }
        }
        Ok(())
    }

    fn remove_item(&mut self, place: &Place, label: &str, item: &str) -> Result<(), Refused> {
        match self.held(place, label)? {
            Held::Nothing | Held::Scalar(..) => {}
            Held::Inline { items, .. } => {
                let text = &mut self.lines[place.at].text;
                for n in (0..items.len()).rev() {
                    let (start, end) = items[n];
                    if read(&text[start..end]) != item {
                        continue;
                    }
                    // The comma goes with it: the one behind it, or else the
                    // one before it.
                    let rest = text[end..].trim_start_matches(BLANK);
                    let comma = text.len() - rest.len();
                    let next = text[comma..].strip_prefix(',');
                    let next = next.map(|rest| text.len() - rest.trim_start_matches(BLANK).len());
                    match (next, n) {
                        (Some(next), _) if !text[next..].starts_with(']') || n == 0 => {
                            text.replace_range(start..next, "");
                        }
                        (_, 0) => text.replace_range(start..end, ""),
                        _ => {
                            let before = text[..start].trim_end_matches(BLANK).len();
                            text.replace_range(before - 1..end, "");
                        }
                    }
                }
            }
            Held::Block(items) => {
                let gone: Vec<(usize, usize)> = items
                    .iter()
                    .filter(|(at, start, end)| read(&self.lines[*at].text[*start..*end]) == item)
                    .map(|(at, _, end)| (*at, *end))
                    .collect();
                if gone.len() == items.len() {
                    return self.remove(place, label);
                }
                self.remove_lines(&gone);
            }
        }
        Ok(())
    }

    fn rename(&mut self, place: &Place, new: &str) -> Result<(), Refused> {
        let text = &mut self.lines[place.at].text;
        let (start, end) = place.name;
        let quote = text[start..].chars().next().filter(|c| "\"'".contains(*c));
        let new = written(&Value::Text(new.to_string()), quote, false)?;
        text.replace_range(start..end, &new);
        Ok(())
    }
}

/// Whether a line is empty or holds only a comment.
fn is_idle(line: &str) -> bool {
    let line = line.trim_start_matches(BLANK);
    line.is_empty() || line.starts_with('#')
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(BLANK).len()
}

/// The place behind the quote that closes the one at `start`.
fn closing_quote(text: &str, start: usize, quote: char) -> Option<usize> {
    let bytes = text.as_bytes();
    let quote = quote as u8;
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && quote == b'"' {
            i += 2;
        } else if bytes[i] != quote {
            i += 1;
        } else if quote == b'\'' && bytes.get(i + 1) == Some(&quote) {
            i += 2;
        } else {
            return Some(i + 1);
        }
    }
    None
}

/// Where the scalar at `start` ends on its line, before blanks and a comment.
/// `None` if it does not end there, or is no scalar. In a list in brackets a
/// comma or a bracket ends it too.
fn scalar_end(text: &str, start: usize, in_brackets: bool) -> Option<usize> {
    let rest = &text[start..];
    let ends_in_brackets = |c: char| in_brackets && ",[]{}".contains(c);
    match rest.chars().next()? {
        quote @ ('"' | '\'') => {
            let end = closing_quote(text, start, quote)?;
            let behind = &text[end..];
            let next = behind.trim_start_matches(BLANK);
            let is_apart = next.len() < behind.len();
            let fits = next.is_empty()
                || (is_apart && next.starts_with('#') && !in_brackets)
                || next.starts_with([',', ']']) && in_brackets;
            fits.then_some(end)
        }
        '&' | '*' | '!' | '|' | '>' | '[' | '{' | ']' | '}' | ',' => None,
        _ => {
            let is_over = |i: usize| {
                let next = rest[i..].chars().next();
                next.is_none_or(|next| BLANK.contains(&next) || ends_in_brackets(next))
            };
            // An entry of a list, or a pair with its name on another line.
            if rest.starts_with(['-', '?']) && is_over(1) {
                return None;
            }
            let mut before = ' ';
            let mut end = text.len();
            for (i, c) in rest.char_indices() {
                if (c == '#' && BLANK.contains(&before)) || ends_in_brackets(c) {
                    end = start + i;
                    break;
                }
                // A pair, which is a value of its own.
                if c == ':' && is_over(i + 1) {
                    return None;
                }
                before = c;
            }
            Some(start + text[start..end].trim_end_matches(BLANK).len())
        }
    }
}

/// Why a list in brackets cannot be changed.
enum Inline {
    /// It does not end on its line.
    Open,
    /// It holds more than plain entries.
    Nested,
}

/// The entries of the list in brackets that opens at `open`, and the place
/// behind its last bracket.
fn inline_items(text: &str, open: usize) -> Result<(Vec<(usize, usize)>, usize), Inline> {
    let mut items = Vec::new();
    let mut i = open + 1;
    loop {
        i = text.len() - text[i..].trim_start_matches(BLANK).len();
        match text[i..].chars().next() {
            None | Some('#') => return Err(Inline::Open),
            Some(']') => {
                let rest = text[i + 1..].trim();
                let is_over = rest.is_empty() || rest.starts_with('#');
                return if is_over {
                    Ok((items, i + 1))
                } else {
                    Err(Inline::Nested)
                };
            }
            Some(quote @ ('"' | '\'')) if closing_quote(text, i, quote).is_none() => {
                return Err(Inline::Open)
            }
            Some(_) => {}
        }
        let end = scalar_end(text, i, true).ok_or(Inline::Nested)?;
        items.push((i, end));
        i = text.len() - text[end..].trim_start_matches(BLANK).len();
        match text[i..].chars().next() {
            Some(',') => i += 1,
            Some(']') => {}
            None | Some('#') => return Err(Inline::Open),
            Some(_) => return Err(Inline::Nested),
        }
    }
}

/// The text of a scalar as it is written, once quotes are removed.
fn read(written: &str) -> String {
    if written.starts_with(['"', '\'']) {
        let fields = frontmatter::parse(&format!("x: {written}\n"));
        if let Some(FieldValue::Scalar(text)) = fields.ok().as_ref().and_then(|f| f.get("x")) {
            return text.clone();
        }
    }
    written.to_string()
}

/// Whether a label holds this value in a form that every reader takes for it:
/// `2026` without quotes is a number and not the text.
fn holds(field: &Field, value: &Value) -> bool {
    let (Value::Text(text) | Value::Plain(text)) = value;
    let is_other = field.unquoted && matches!(value, Value::Text(_)) && needs_quotes(text, false);
    field.value == FieldValue::Scalar(text.clone()) && !is_other
}

fn is_null(text: &str) -> bool {
    matches!(text, "" | "~" | "null" | "Null" | "NULL")
}

/// How a value is written: in the quotes that are there, or else in quotes
/// only if it needs them.
fn written(value: &Value, quote: Option<char>, in_brackets: bool) -> Result<String, Refused> {
    let (Value::Text(text) | Value::Plain(text)) = value;
    let breaks = |c: char| (c.is_control() && c != '\t') || "\u{2028}\u{2029}\u{feff}".contains(c);
    if text.contains(breaks) {
        return Err(Refused {
            line: None,
            message: "a value must be one line without control characters.".to_string(),
        });
    }
    let is_plain = matches!(value, Value::Plain(_)) || !needs_quotes(text, in_brackets);
    Ok(match quote {
        None if is_plain => text.clone(),
        Some('\'') => format!("'{}'", text.replace('\'', "''")),
        _ => {
            let text = text.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{}\"", text.replace('\t', "\\t"))
        }
    })
}

/// Whether some YAML reader would take `text` without quotes for anything but
/// this text: a number, a day, a truth value, a list or a comment.
fn needs_quotes(text: &str, in_brackets: bool) -> bool {
    const WORDS: [&str; 10] = [
        "y", "n", "yes", "no", "true", "false", "on", "off", "null", "~",
    ];
    let unsigned = text.trim_start_matches(['+', '-']);
    let is_number = unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && unsigned
            .chars()
            .all(|c| c.is_ascii_hexdigit() || "+-._:xoTtZz ".contains(c));
    let word = text.to_ascii_lowercase();
    text.trim() != text
        || text.is_empty()
        || text.starts_with(|c| "-?:,[]{}#&*!|>'\"%@`=<".contains(c))
        || text.contains(": ")
        || text.contains(" #")
        || text.contains('\t')
        || text.ends_with(':')
        || WORDS.contains(&&*word)
        || is_number
        || matches!(unsigned.to_ascii_lowercase().as_str(), ".inf" | ".nan")
        || (in_brackets && text.contains(|c| ",[]{}".contains(c)))
}

fn differences(old: &[Line], new: &[Line]) -> Vec<LineChange> {
    let bare = |line: &Line| line.text.trim_end_matches(['\r', '\n']).to_string();
    let mut found = Vec::new();
    let mut left = old.iter().peekable();
    for (at, line) in new.iter().enumerate() {
        let Some(origin) = line.origin else {
            found.push(LineChange {
                line: at + FIRST_LINE,
                old: None,
                new: Some(bare(line)),
            });
            continue;
        };
        while let Some(gone) = left.next_if(|gone| gone.origin < Some(origin)) {
            found.push(removed(gone, bare(gone)));
        }
        if let Some(was) = left.next() {
            if was.text != line.text {
                found.push(LineChange {
                    line: origin,
                    old: Some(bare(was)),
                    new: Some(bare(line)),
                });
            }
        }
    }
    found.extend(left.map(|gone| removed(gone, bare(gone))));
    found
}

fn removed(line: &Line, text: String) -> LineChange {
    LineChange {
        line: line.origin.unwrap_or_default(),
        old: Some(text),
        new: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Change {
        Change::Set(Value::Text(value.to_string()))
    }

    fn plain(value: &str) -> Change {
        Change::Set(Value::Plain(value.to_string()))
    }

    fn add(item: &str) -> Change {
        Change::AddItem(item.to_string())
    }

    fn take(item: &str) -> Change {
        Change::RemoveItem(item.to_string())
    }

    fn rename(name: &str) -> Change {
        Change::Rename(name.to_string())
    }

    fn edit(old: &str, label: &str, to: Change) -> Edited {
        let result = change(old, &[(label.to_string(), to)]);
        result.unwrap_or_else(|e| panic!("{old:?}: {e:?}"))
    }

    fn refusal(old: &str, label: &str, to: Change) -> (Option<usize>, String) {
        let refused = change(old, &[(label.to_string(), to)]).expect_err(old);
        (refused.line, refused.message)
    }

    /// Changes `label` in a block between two other labels and a body.
    fn between(block: &str, label: &str, to: Change) -> String {
        let old = format!("---\ntype: guide\n{block}last: 'x'  # end\n---\n\n{label}: body\n");
        let new = edit(&old, label, to).text;
        let new = new
            .strip_prefix("---\ntype: guide\n")
            .expect("the first label stays");
        let tail = format!("last: 'x'  # end\n---\n\n{label}: body\n");
        new.strip_suffix(&*tail)
            .expect("the rest stays")
            .to_string()
    }

    #[test]
    fn only_the_bytes_of_the_value_change() {
        for (old, new) in [
            ("ends: 2027-03-31\n", "ends: 2028-03-31\n"),
            ("ends:   2027-03-31  \n", "ends:   2028-03-31  \n"),
            ("ends: 2027-03-31\t# c\n", "ends: 2028-03-31\t# c\n"),
            ("ends: Ende März:Ü#1 # ä\n", "ends: 2028-03-31 # ä\n"),
            ("ends: \u{a0}soon\u{a0}\n", "ends: 2028-03-31\n"),
            ("ends: 2027-03-31 #c\n", "ends: 2028-03-31 #c\n"),
            (
                "ends: 2027-03-31\n  # below\n",
                "ends: 2028-03-31\n  # below\n",
            ),
            ("ends: \"2027-03-31\"  # c\n", "ends: \"2028-03-31\"  # c\n"),
            ("ends: '2027-03-31'\n", "ends: '2028-03-31'\n"),
            ("\"ends\" : 2027-03-31\n", "\"ends\" : 2028-03-31\n"),
            ("'ends': 2027-03-31\n", "'ends': 2028-03-31\n"),
            ("ends: 2027-03-31\r\n", "ends: 2028-03-31\r\n"),
            ("ends: ~ # open\n", "ends: 2028-03-31 # open\n"),
            ("ends:\n", "ends: 2028-03-31\n"),
            ("ends: \n", "ends: 2028-03-31\n"),
            ("ends:\r\n", "ends: 2028-03-31\r\n"),
            ("ends: # open\n", "ends: 2028-03-31 # open\n"),
            ("ends:   # open\n", "ends: 2028-03-31  # open\n"),
        ] {
            assert_eq!(between(old, "ends", plain("2028-03-31")), new, "{old:?}");
        }
    }

    #[test]
    fn a_byte_order_mark_mixed_line_ends_and_a_missing_last_one_stay() {
        let old = "\u{feff}---\r\ntype: a\nends: 1 #c\r\n...\nbody\r\nno end";
        let new = "\u{feff}---\r\ntype: a\nends: 2 #c\r\n...\nbody\r\nno end";
        assert_eq!(edit(old, "ends", plain("2")).text, new);
        let old = "---\nends: 1\n---";
        assert_eq!(edit(old, "ends", plain("2")).text, "---\nends: 2\n---");
    }

    #[test]
    fn a_text_gets_quotes_only_if_it_needs_them() {
        for (value, line) in [
            ("Car insurance", "title: Car insurance\n"),
            (
                "Car insurance: second car",
                "title: \"Car insurance: second car\"\n",
            ),
            ("2026", "title: \"2026\"\n"),
            ("-1.5e3", "title: \"-1.5e3\"\n"),
            ("0x1F", "title: \"0x1F\"\n"),
            ("12:30", "title: \"12:30\"\n"),
            ("2026-12-24", "title: \"2026-12-24\"\n"),
            ("yes", "title: \"yes\"\n"),
            ("Off", "title: \"Off\"\n"),
            ("null", "title: \"null\"\n"),
            ("~", "title: \"~\"\n"),
            ("a #b", "title: \"a #b\"\n"),
            ("a#b", "title: a#b\n"),
            ("- a", "title: \"- a\"\n"),
            ("[a]", "title: \"[a]\"\n"),
            ("*a", "title: \"*a\"\n"),
            ("ends:", "title: \"ends:\"\n"),
            ("say \"yes\" \\ now", "title: say \"yes\" \\ now\n"),
            ("\"yes\" \\ now", "title: \"\\\"yes\\\" \\\\ now\"\n"),
            ("3 cars", "title: 3 cars\n"),
            ("Gebühr", "title: Gebühr\n"),
            ("a, b", "title: a, b\n"),
        ] {
            assert_eq!(between("title: old\n", "title", text(value)), line);
        }
        let kept = between("title: 'old'\n", "title", text("it's: new"));
        assert_eq!(kept, "title: 'it''s: new'\n");
        let kept = between("title: \"old\"\n", "title", text("say \"yes\""));
        assert_eq!(kept, "title: \"say \\\"yes\\\"\"\n");
        let (_, message) = refusal("---\ntitle: a\n---\n", "title", text("a\nb: c"));
        assert!(message.contains("one line"), "{message}");
    }

    #[test]
    fn a_new_label_becomes_the_last_line() {
        let old = "---\r\ntype: a\r\n# a comment\r\n---\r\nbody\r\n";
        let edited = edit(old, "cancel_by", plain("2028-02-28"));
        assert_eq!(
            edited.text,
            "---\r\ntype: a\r\n# a comment\r\ncancel_by: 2028-02-28\r\n---\r\nbody\r\n"
        );
        let new = LineChange {
            line: 4,
            old: None,
            new: Some("cancel_by: 2028-02-28".to_string()),
        };
        assert_eq!(edited.lines, [new]);
        let edited = edit("---\n---\n", "title", text("a"));
        assert_eq!(edited.text, "---\ntitle: a\n---\n");
        let edited = edit("---\n  type: a\n---\n", "title", text("b"));
        assert_eq!(edited.text, "---\n  type: a\n  title: b\n---\n");
        let old = "---\nnote: |\n  several\n  lines\n---\n";
        let edited = edit(old, "title", text("b"));
        assert_eq!(
            edited.text,
            "---\nnote: |\n  several\n  lines\ntitle: b\n---\n"
        );
    }

    #[test]
    fn a_label_is_removed_and_comments_stay() {
        assert_eq!(
            between("ends: 1 # c\n# d\n", "ends", Change::Remove),
            "# c\n# d\n"
        );
        assert_eq!(between("tags: [a, b]\n", "tags", Change::Remove), "");
        assert_eq!(
            between("tags: ['#a', ] #c\n", "tags", Change::Remove),
            "#c\n"
        );
        let list = "tags:\n  # which\n  - a\n\n  - b # c\n";
        assert_eq!(between(list, "tags", Change::Remove), "  # which\n\n# c\n");
        assert_eq!(between("x: 1\n", "ends", Change::Remove), "x: 1\n");
    }

    #[test]
    fn a_value_or_an_entry_is_exchanged_in_its_place() {
        let to = |new: &str| Change::Exchange("car.pdf".to_string(), new.to_string());
        for (old, new) in [
            ("x: car.pdf # c\n", "x: new.pdf # c\n"),
            ("x: 'car.pdf'\n", "x: 'new.pdf'\n"),
            ("x: [car.pdf, \"b\"] # c\n", "x: [new.pdf, \"b\"] # c\n"),
            ("x: [b,  \"car.pdf\" ]\n", "x: [b,  \"new.pdf\" ]\n"),
            (
                "x:\n  - b # c\n  - car.pdf # d\n",
                "x:\n  - b # c\n  - new.pdf # d\n",
            ),
            ("x: b\n", "x: b\n"),
            ("x:\n", "x:\n"),
            ("y: car.pdf\n", "y: car.pdf\n"),
        ] {
            assert_eq!(between(old, "x", to("new.pdf")), new, "{old:?}");
        }
        let kept = between("x: [car.pdf]\n", "x", to("a, b.pdf"));
        assert_eq!(kept, "x: [\"a, b.pdf\"]\n");
        let (line, _) = refusal("---\nx: |\n  car.pdf\n---\n", "x", to("new.pdf"));
        assert_eq!(line, Some(2));
    }

    #[test]
    fn an_entry_of_a_list_in_brackets_changes_alone() {
        for (old, to, new) in [
            ("[a,  \"b\"]", add("storage"), "[a,  \"b\", storage]"),
            ("[ a ] # c", add("b"), "[ a, b ] # c"),
            ("[a, ]", add("b"), "[a, b ]"),
            ("[]", add("b"), "[b]"),
            ("[a]", add("a"), "[a]"),
            ("['a']", add("a"), "['a']"),
            ("[a]", add("x, y"), "[a, \"x, y\"]"),
            ("[a]", add("2026"), "[a, \"2026\"]"),
            ("[a,  \"b\", storage]", take("storage"), "[a,  \"b\"]"),
            ("[a,  \"b\", c]", take("b"), "[a,  c]"),
            ("[a,  \"b\"]", take("a"), "[\"b\"]"),
            ("[a]", take("a"), "[]"),
            ("[a, ]", take("a"), "[]"),
            ("[a, b, ]", take("b"), "[a, ]"),
            ("[a, b, a]", take("a"), "[b]"),
            ("[a]", take("b"), "[a]"),
        ] {
            let block = format!("tags: {old}\n");
            assert_eq!(
                between(&block, "tags", to),
                format!("tags: {new}\n"),
                "{old}"
            );
        }
        assert_eq!(between("tags:\n", "tags", add("a")), "tags: [a]\n");
        assert_eq!(between("tags: ~\n", "tags", add("a")), "tags: [a]\n");
        let edited = edit("---\ntype: a\n---\n", "tags", add("b"));
        assert_eq!(edited.text, "---\ntype: a\ntags: [b]\n---\n");
    }

    #[test]
    fn an_entry_with_a_line_of_its_own_changes_alone() {
        let list = "tags:\n  -  a # first\n  # then\n  -  'b'\n  # end\n";
        assert_eq!(
            between(list, "tags", add("c")),
            "tags:\n  -  a # first\n  # then\n  -  'b'\n  -  c\n  # end\n"
        );
        assert_eq!(
            between(list, "tags", take("a")),
            "tags:\n  # first\n  # then\n  -  'b'\n  # end\n"
        );
        assert_eq!(
            between("tags:\n- a\n- b\n", "tags", take("b")),
            "tags:\n- a\n"
        );
        assert_eq!(
            between("tags:\r\n- a\r\n", "tags", add("b")),
            "tags:\r\n- a\r\n- b\r\n"
        );
        // Without an entry the label would hold nothing.
        assert_eq!(between("tags:\n- a\n# c\n", "tags", take("a")), "# c\n");
        // Its comments go to the left edge: below a text over several lines
        // they would become a part of that text.
        assert_eq!(
            between(
                "note: |\n  b\ntags: # c\r\n  - a\t#d # e\r\n",
                "tags",
                take("a")
            ),
            "note: |\n  b\n# c\r\n#d # e\r\n"
        );
    }

    #[test]
    fn a_no_break_space_belongs_to_the_next_entry() {
        // Lore's check of its own result would refuse the call otherwise.
        assert_eq!(
            between("tags: [a, \u{a0}b]\n", "tags", take("a")),
            "tags: [\u{a0}b]\n"
        );
    }

    #[test]
    fn a_label_gets_another_name() {
        let to = || rename("replaced_by");
        for (old, new) in [
            ("superseded_by: 0012.md\n", "replaced_by: 0012.md\n"),
            ("'superseded_by' : a # c\n", "'replaced_by' : a # c\n"),
            ("superseded_by:\n  - a\n", "replaced_by:\n  - a\n"),
        ] {
            assert_eq!(between(old, "superseded_by", to()), new);
        }
        let both = "---\na: 1\nb: 2\n---\n";
        let (line, message) = refusal(both, "b", rename("a"));
        assert_eq!(
            (line, &*message),
            (Some(2), "a is there already. Remove one.")
        );
        // The same call again finds its work done.
        assert_eq!(edit(both, "c", rename("a")).lines, []);
        assert_eq!(refusal(both, "c", rename("d")).1, "has no label c.");
    }

    #[test]
    fn what_cannot_be_placed_for_certain_is_refused() {
        for (block, what) in [
            ("tags: [a,\n  b]\n", "a list in brackets over several lines"),
            (
                "tags: [a, 'b\n  c']\n",
                "a list in brackets over several lines",
            ),
            ("tags: [a, [b]]\n", "a nested value"),
            ("tags: [a: b]\n", "a nested value"),
            ("tags: {a: b}\n", "a nested value"),
            ("tags:\n  a: b\n", "a value over several lines"),
            ("tags:\n  - a: b\n", "a nested value"),
            ("tags:\n  - - b\n", "a nested value"),
            ("tags:\n  - a\n    b\n", "a value over several lines"),
            ("tags: |\n  a\n", "a text over several lines"),
            ("tags: >-\n  a\n", "a text over several lines"),
            ("tags: a\n  b\n", "a text over several lines"),
            ("tags: \"a\n  b\"\n", "a text over several lines"),
            ("tags:\n  a\n", "a value over several lines"),
            ("tags: &x a\n", "has an anchor"),
            ("y: &x a\ntags: *x\n", "points at an anchor"),
            ("tags: !!str a\n", "has a YAML tag"),
            ("? tags\n: a\n", "a form that Lore does not change"),
        ] {
            let old = format!("---\n{block}---\n");
            for to in [text("new"), add("new"), Change::Remove] {
                let (line, message) = refusal(&old, "tags", to);
                assert!(line.is_some(), "{block:?}");
                assert!(message.starts_with("tags "), "{block:?}: {message}");
                assert!(message.contains(what), "{block:?}: {message}");
            }
        }
        let list = "---\ntags: [a]\n---\n";
        assert!(refusal(list, "tags", text("b")).1.contains("tags+="));
        let one = "---\ntags: a\n---\n";
        assert!(refusal(one, "tags", add("b")).1.contains("not a list"));
    }

    #[test]
    fn a_block_that_is_broken_is_refused_as_a_whole() {
        for (old, line, what) in [
            ("# Title\n", None, "has no labels yet"),
            ("---\ntype: a\n", Some(1), "have no end"),
            ("---\ntype: [a\n---\n", Some(3), "cannot be read"),
            (
                "---\ntype: a\nends: 1\nx: 2\nends: 3\n---\n",
                Some(5),
                "lines 3 and 5",
            ),
            ("---\n{type: a, ends: 1}\n---\n", Some(2), "in braces"),
            (
                "---\ntype: a\rends: 1\n---\n",
                Some(2),
                "a line end in the middle",
            ),
        ] {
            let (at, message) = refusal(old, "ends", plain("2"));
            assert_eq!(at, line, "{old:?}: {message}");
            assert!(message.contains(what), "{old:?}: {message}");
        }
    }

    #[test]
    fn other_labels_with_anchors_and_nested_names_stay() {
        let old = "---\nmeta:\n  status: x\nbase: &b 1\nstatus: draft\nuse: *b\n...\n";
        let new = "---\nmeta:\n  status: x\nbase: &b 1\nstatus: stable\nuse: *b\n...\n";
        let edited = edit(old, "status", text("stable"));
        assert_eq!(edited.text, new);
        assert_eq!(edited.lines[0].line, 5);
        // Without the anchor the other label could not be read.
        assert!(refusal(old, "base", Change::Remove).1.contains("anchor"));
    }

    #[test]
    fn several_changes_name_each_line_as_the_reader_finds_it() {
        let old = "---\na: 1\nb: 2\nc: 3\nd: 4\n---\n";
        let changes = [
            ("b".to_string(), Change::Remove),
            ("e".to_string(), plain("5")),
            ("d".to_string(), plain("6")),
            ("a".to_string(), plain("1")),
        ];
        let edited = change(old, &changes).unwrap();
        assert_eq!(edited.text, "---\na: 1\nc: 3\nd: 6\ne: 5\n---\n");
        let line = |line, old: Option<&str>, new: Option<&str>| LineChange {
            line,
            old: old.map(str::to_string),
            new: new.map(str::to_string),
        };
        assert_eq!(
            edited.lines,
            [
                line(3, Some("b: 2"), None),
                line(5, Some("d: 4"), Some("d: 6")),
                line(5, None, Some("e: 5")),
            ]
        );
    }

    #[test]
    fn a_value_that_is_there_already_changes_nothing() {
        for (block, to) in [
            ("title: '2026'\n", text("2026")),
            ("title: Car\n", text("Car")),
            ("title: 2026\n", plain("2026")),
            ("title: '2026'\n", plain("2026")),
        ] {
            let old = format!("---\n{block}---\n");
            let edited = edit(&old, "title", to);
            assert_eq!((edited.text, edited.lines), (old, vec![]));
        }
        // The file holds a number, and the call asks for a text.
        assert_eq!(
            between("title: 2026 # c\n", "title", text("2026")),
            "title: \"2026\" # c\n"
        );
        // An empty label is not the text "null".
        assert_eq!(
            between("title: null\n", "title", text("null")),
            "title: \"null\"\n"
        );
    }
}
