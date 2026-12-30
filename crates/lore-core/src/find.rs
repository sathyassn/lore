//! The questions of `lore find`, by label and by words.
//!
//! An answer never hides a gap: what is left out is counted, and what could
//! not be read or compared is named.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::config::{did_you_mean, Config, Form, Label, SuccessorForm, TypeRule};
use crate::date::Date;
use crate::documents::{id_of, native, Cause, Collection, Document, Unread};
use crate::frontmatter::{Field, FieldValue};
use crate::links::has_scheme;
use crate::report::{redact, redact_bytes, Paths, TreePath};
use crate::words::{name_letters, rank, same, Hits, Place, Question};

pub const SCHEMA: &str = "lore-find/v1";

/// How many documents are shown when nobody says otherwise.
pub const DEFAULT_LIMIT: usize = 20;

/// The longest piece of a line that is shown, in characters.
const LINE_LENGTH: usize = 200;

/// The label with the last day of a term.
pub(crate) const ENDS: &str = "ends";

pub(crate) const WRITE_A_DAY: &str = "Write a real day as YYYY-MM-DD.";

const WRITE_A_NUMBER: &str = "Write it like 74.30.";

const WRITE_ONE_EXACTLY: &str = "Write one of them exactly.";

/// What somebody asks for. Everything named has to hold; of the types, one.
#[derive(Clone, Debug)]
pub struct Query {
    /// Words to search for; empty for a question by labels alone.
    pub words: String,
    pub types: Vec<String>,
    pub conditions: Vec<Condition>,
    /// Labels that a document must not have.
    pub missing: Vec<String>,
    /// Also replaced and ended documents.
    pub all: bool,
    /// How many documents to show.
    pub limit: usize,
}

/// How a value is compared with the one asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    Equal,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Comparison {
    fn holds(self, order: Ordering) -> bool {
        match self {
            Comparison::Equal => order.is_eq(),
            Comparison::Less => order.is_lt(),
            Comparison::LessOrEqual => order.is_le(),
            Comparison::Greater => order.is_gt(),
            Comparison::GreaterOrEqual => order.is_ge(),
        }
    }
}

/// One condition on a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    /// The part of the call that a message about the label names.
    asked: String,
    /// The part of the call that a message about the value names.
    asked_value: String,
    /// Whether this is a short form, which only a label with a date has.
    short: bool,
    label: String,
    comparison: Comparison,
    value: String,
    /// Whether a document without the label fits too.
    pub or_missing: bool,
}

impl Condition {
    /// Reads the text behind `--where`, such as `ends>=2027-01-01`. With hidden
    /// `paths` a message about it shows no absolute path.
    pub fn parse(text: &str, paths: Paths) -> Result<Condition, String> {
        let shown = show_text(paths, text);
        let Some(at) = text.find(['=', '<', '>']) else {
            let label = shown.trim();
            return Err(format!(
                "No comparison. Put the whole in quotes: --where '{}>2027-01-01'",
                if label.is_empty() { ENDS } else { label }
            ));
        };
        let (label, rest) = text.split_at(at);
        let (comparison, value) = [
            ("<=", Comparison::LessOrEqual),
            (">=", Comparison::GreaterOrEqual),
            ("<", Comparison::Less),
            (">", Comparison::Greater),
            ("=", Comparison::Equal),
        ]
        .into_iter()
        .find_map(|(sign, comparison)| Some((comparison, rest.strip_prefix(sign)?)))
        .expect("the rest begins with one of the signs");
        let (label, value) = (label.trim(), value.trim());
        if label.is_empty() {
            return Err(format!(
                "--where {shown}: no label before the comparison. Write it like 'ends>2027-01-01'."
            ));
        }
        if value.starts_with(['=', '<', '>']) {
            return Err(format!(
                "--where {shown}: no such comparison. Use =, <, <=, > or >=."
            ));
        }
        if value.is_empty() {
            return Err(format!(
                "--where {shown}: no value after the comparison. For documents without the label \
                 use --missing {}.",
                show_text(paths, label)
            ));
        }
        Ok(Condition {
            asked: format!("--where {label}"),
            asked_value: format!("--where {text}"),
            short: false,
            label: label.to_string(),
            comparison,
            value: value.to_string(),
            or_missing: false,
        })
    }

    /// The label and the comparison in the name of a short form, such as
    /// `--ends-before`.
    pub fn short_form(option: &str) -> Option<(&str, Comparison)> {
        let name = option.strip_prefix("--")?;
        [
            ("-before", Comparison::Less),
            ("-after", Comparison::Greater),
        ]
        .into_iter()
        .find_map(|(end, comparison)| Some((name.strip_suffix(end)?, comparison)))
        .filter(|(label, _)| !label.is_empty())
    }

    /// The condition of a short form with its `value`, if `option` is one.
    pub fn short(option: &str, value: &str) -> Option<Condition> {
        let (label, comparison) = Condition::short_form(option)?;
        Some(Condition {
            asked: option.to_string(),
            asked_value: option.to_string(),
            short: true,
            label: label.to_string(),
            comparison,
            value: value.trim().to_string(),
            or_missing: false,
        })
    }
}

/// A number as written, compared without rounding.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Number {
    negative: bool,
    /// Without zeros in front.
    whole: String,
    /// Without zeros at the end.
    rest: String,
}

impl Number {
    fn parse(text: &str) -> Option<Number> {
        let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
        let (negative, size) = match text.strip_prefix('-') {
            Some(size) => (true, size),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (whole, rest) = size.split_once('.').unwrap_or((size, "0"));
        if whole.is_empty() || rest.is_empty() || !digits(whole) || !digits(rest) {
            return None;
        }
        let whole = whole.trim_start_matches('0').to_string();
        let rest = rest.trim_end_matches('0').to_string();
        Some(Number {
            negative: negative && !(whole.is_empty() && rest.is_empty()),
            whole,
            rest,
        })
    }

    fn compare(&self, other: &Number) -> Ordering {
        let size = |a: &Number, b: &Number| {
            (a.whole.len(), &a.whole, &a.rest).cmp(&(b.whole.len(), &b.whole, &b.rest))
        };
        match (self.negative, other.negative) {
            (false, false) => size(self, other),
            (true, true) => size(other, self),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
        }
    }
}

/// A label that a question names: one of the document, or with `through` one
/// of the document that the label `through` leads to.
#[derive(Clone, Copy)]
struct Asked<'a> {
    through: Option<&'a Label>,
    label: &'a Label,
}

impl<'a> Asked<'a> {
    fn new(settings: &'a Config, asked: &str, name: &str) -> Result<Asked<'a>, String> {
        // The short forms write `cancel_by` as `cancel-by`.
        let known = |name: &str| {
            settings
                .label(name)
                .or_else(|| settings.label(&name.replace('-', "_")))
        };
        let unknown = |name: &str| {
            let near = did_you_mean(name, settings.labels.iter().map(|l| l.name.as_str()));
            if near.is_empty() {
                format!("{asked}: no such label. The labels stand in lore.yaml.")
            } else {
                format!("{asked}: no such label.{near}")
            }
        };
        if let Some(label) = known(name) {
            return Ok(Asked {
                through: None,
                label,
            });
        }
        let Some((first, second)) = name.split_once('.') else {
            return Err(unknown(name));
        };
        let through = known(first).ok_or_else(|| unknown(first))?;
        if through.form != Form::Path {
            return Err(format!(
                "{asked}: {} leads to no document. Only a label of the form path does.",
                through.name
            ));
        }
        let label = known(second).ok_or_else(|| unknown(second))?;
        Ok(Asked {
            through: Some(through),
            label,
        })
    }

    fn name(&self) -> String {
        match self.through {
            Some(through) => format!("{}.{}", through.name, self.label.name),
            None => self.label.name.clone(),
        }
    }
}

/// The value of a condition, read as the form of its label asks.
enum Wanted {
    Date(Date),
    Number(Number),
    Text(String),
    /// A path below the folder of the collection: the exact one of a file, or
    /// one that leads to nothing that Lore knows of.
    Path(TreePath),
}

/// A condition that fits the settings.
struct Test<'a> {
    asked: Asked<'a>,
    comparison: Comparison,
    wanted: Wanted,
    or_missing: bool,
}

impl<'a> Test<'a> {
    fn new(
        condition: &Condition,
        settings: &'a Config,
        rules: &[&TypeRule],
        documents: &[Document],
        lookup: &Lookup,
    ) -> Result<Test<'a>, String> {
        let Condition {
            asked: call,
            comparison,
            value,
            ..
        } = condition;
        let paths = lookup.paths;
        let call_value = if condition.short {
            condition.asked_value.clone()
        } else {
            format!("{}:", show_text(paths, &condition.asked_value))
        };
        let shown = show_text(paths, value);
        let call = &show_text(paths, call);
        let asked = Asked::new(settings, call, &condition.label)?;
        let (label, form) = (asked.label, asked.label.form);
        if condition.short && form != Form::Date {
            return Err(format!("{call}: {} holds no date.", label.name));
        }
        let wanted =
            match form {
                Form::Date => Wanted::Date(Date::parse_iso(value).ok_or_else(|| {
                    format!("{call_value} \"{shown}\" is not a date. {WRITE_A_DAY}")
                })?),
                Form::Number => Wanted::Number(Number::parse(value).ok_or_else(|| {
                    format!("{call_value} \"{shown}\" is not a number. {WRITE_A_NUMBER}")
                })?),
                _ if *comparison != Comparison::Equal => {
                    return Err(format!(
                        "{call_value} {} holds neither dates nor numbers. Compare it with =.",
                        label.name
                    ));
                }
                Form::Path => match lookup.target(&TreePath::default(), value) {
                    Target::One(doc) => Wanted::Path(doc.path.clone()),
                    Target::Unread { path, .. } | Target::None(path) => Wanted::Path(path),
                    Target::Several(files) => {
                        return Err(format!(
                            "{call_value} the path fits several files: {}. {WRITE_ONE_EXACTLY}",
                            lookup.list(&files)
                        ));
                    }
                    Target::Outside => {
                        return Err(format!(
                            "{call_value} the path leaves the collection. Write one inside it."
                        ));
                    }
                },
                Form::Text => Wanted::Text(value.clone()),
                Form::Word | Form::ListOfWords | Form::ListOfIds => {
                    // Of the document behind a label any type may be meant.
                    let all: Vec<&TypeRule> = settings.types.iter().collect();
                    let rules = if asked.through.is_some() || rules.is_empty() {
                        &all
                    } else {
                        rules
                    };
                    if let Some(words) = known_words(settings, rules, label) {
                        let in_use = documents
                            .iter()
                            .flat_map(|doc| match read_values(doc.label(&label.name)) {
                                Values::These(values) => values,
                                _ => Vec::new(),
                            })
                            .any(|word| same(word, value));
                        if !in_use && !words.iter().any(|word| same(word, value)) {
                            let near = did_you_mean(value, words.iter().copied());
                            return Err(if near.is_empty() {
                                format!(
                                    "{call_value} no such word in {}. Its words: {}.",
                                    label.name,
                                    words.join(", ")
                                )
                            } else {
                                format!("{call_value} no such word in {}.{near}", label.name)
                            });
                        }
                    }
                    Wanted::Text(value.clone())
                }
            };
        Ok(Test {
            asked,
            comparison: *comparison,
            wanted,
            or_missing: condition.or_missing,
        })
    }

    /// Whether this asks for ends before a day after `today`, so that what
    /// has ended by `today` is not meant.
    fn asks_for_a_coming_end(&self, today: Date) -> bool {
        self.asked.through.is_none()
            && self.asked.label.name == ENDS
            && match (&self.wanted, self.comparison) {
                (Wanted::Date(day), Comparison::Less) => *day > today,
                (Wanted::Date(day), Comparison::LessOrEqual) => *day >= today,
                _ => false,
            }
    }
}

/// The words that `label` may hold on the types `rules`, or `None` when any
/// word will do.
fn known_words<'a>(
    settings: &'a Config,
    rules: &[&'a TypeRule],
    label: &'a Label,
) -> Option<Vec<&'a str>> {
    let mut words: Vec<&str> = Vec::new();
    if label.name == "type" {
        words.extend(settings.types.iter().map(|rule| rule.name.as_str()));
    } else if label.name == "tags" {
        words.extend(settings.tag_list.iter().map(|word| word.text.as_str()));
    } else {
        for rule in rules
            .iter()
            .filter(|rule| settings.may_carry(rule, &label.name))
        {
            for word in settings.allowed_words(rule, &label.name)? {
                if !words.contains(&word) {
                    words.push(word);
                }
            }
        }
        if words.is_empty() {
            words.extend(label.words.iter().map(|word| word.text.as_str()));
        }
    }
    (!words.is_empty()).then_some(words)
}

/// The paths that a successor label value may name: first the whole name (so
/// `#` in a file name works as in `Resolver::label`), then the part before `#`
/// if `#` begins a heading. Nothing if the path leaves the collection.
pub(crate) fn successor_places(from: &TreePath, value: &str) -> Option<Vec<TreePath>> {
    let whole = resolve_whole(from, value)?;
    let mut places = vec![whole];
    let short = value
        .split_once('#')
        .map(|(before, _)| before)
        .filter(|before| !before.is_empty() && !before.ends_with('/'))
        .and_then(|before| resolve_whole(from, before))
        .filter(|short| !short.as_bytes().is_empty() && Some(short) != places.first());
    places.extend(short);
    Some(places)
}

/// The path that `value`, written in the document at `from`, leads to. One
/// that begins with `/` starts in the folder of the collection.
fn resolve(from: &TreePath, value: &str) -> Option<TreePath> {
    resolve_whole(from, value.split('#').next().unwrap_or_default())
}

/// [`resolve`], with `#` as a part of the name.
fn resolve_whole(from: &TreePath, value: &str) -> Option<TreePath> {
    let mut parts: Vec<&[u8]> = Vec::new();
    if !value.starts_with('/') {
        parts.extend(from.as_bytes().split(|&b| b == b'/'));
        parts.pop();
    }
    for part in value.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part.as_bytes()),
        }
    }
    Some(TreePath::from_bytes(parts.join(&b'/')))
}

/// What a label holds.
pub(crate) enum Values<'a> {
    Missing,
    These(Vec<&'a str>),
    /// Something that is neither a value nor a list of values.
    Other,
}

/// The values of the label `name` that somebody asks for. A type may come from
/// the folder.
fn asked_values<'a>(doc: &'a Document, name: &str) -> Values<'a> {
    match &doc.doc_type {
        Some(doc_type) if name == "type" => Values::These(vec![doc_type]),
        _ => read_values(doc.label(name)),
    }
}

pub(crate) fn read_values(field: Option<&Field>) -> Values<'_> {
    let Some(field) = field else {
        return Values::Missing;
    };
    let values: Vec<&str> = match (&field.value, &field.items) {
        (FieldValue::Null | FieldValue::Empty, _) => Vec::new(),
        (FieldValue::Scalar(text), _) => vec![text.trim()],
        (FieldValue::Complex, Some(items)) => items.iter().map(|item| item.text.trim()).collect(),
        (FieldValue::Complex, None) => return Values::Other,
    };
    let values: Vec<&str> = values.into_iter().filter(|text| !text.is_empty()).collect();
    if values.is_empty() {
        Values::Missing
    } else {
        Values::These(values)
    }
}

/// A value that cannot be compared. Its document may belong to the answer or
/// not, or belongs to it because of another value.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NotCompared {
    pub path: TreePath,
    pub line: Option<usize>,
    pub cause: &'static str,
    /// What is wrong and what to do next.
    pub reason: String,
}

impl NotCompared {
    pub(crate) fn new(
        doc: &Document,
        field: Option<&Field>,
        cause: &'static str,
        reason: String,
    ) -> Self {
        NotCompared {
            path: doc.path.clone(),
            line: field.map(|field| field.line),
            cause,
            reason,
        }
    }

    pub(crate) fn not_plain(doc: &Document, label: &str) -> Self {
        NotCompared::new(
            doc,
            doc.label(label),
            "not-a-value",
            format!("{label} holds neither a value nor a list of values. Write one of them."),
        )
    }
}

/// Where a path in a label leads.
enum Target<'a> {
    One(&'a Document),
    /// Nobody has this path, but it fits several files if capitals and split
    /// letters do not count.
    Several(Vec<&'a TreePath>),
    /// A file that could not be read, or one in a folder that could not.
    Unread {
        path: TreePath,
        unread: &'a Unread,
    },
    /// A place in the collection where nothing that Lore knows of lies.
    None(TreePath),
    Outside,
}

/// Something in the collection that a path may lead to.
#[derive(Clone, Copy)]
enum Known<'a> {
    Document(&'a Document),
    Unread(&'a Unread),
    /// A link that leaves the collection.
    Link(&'a TreePath),
}

impl<'a> Known<'a> {
    fn path(self) -> &'a TreePath {
        match self {
            Known::Document(doc) => &doc.path,
            Known::Unread(unread) => &unread.path,
            Known::Link(path) => path,
        }
    }

    /// Whether files may lie below it that Lore does not know.
    fn is_closed(self) -> bool {
        match self {
            Known::Document(_) => false,
            Known::Unread(unread) => unread.cause == Cause::Folder,
            Known::Link(_) => true,
        }
    }

    /// Where `path` leads when this is what it means.
    fn target(self, path: TreePath) -> Target<'a> {
        match self {
            Known::Document(doc) => Target::One(doc),
            Known::Unread(unread) if self.is_closed() => Target::Unread { path, unread },
            Known::Unread(unread) => Target::Unread {
                path: unread.path.clone(),
                unread,
            },
            Known::Link(_) => Target::Outside,
        }
    }
}

/// Whether `path` lies below `folder`.
fn lies_below<T: PartialEq>(path: &[T], folder: &[T], slash: T) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.first() == Some(&slash))
}

/// Whether a document fits, as far as its values can be compared.
struct Verdict {
    /// `None`: a value that cannot be compared decides it.
    fits: Option<bool>,
    faults: Vec<NotCompared>,
}

impl Verdict {
    /// Any one value that holds is enough. `otherwise` is the answer when
    /// none holds and all could be compared.
    fn of(holds: bool, otherwise: bool, faults: Vec<NotCompared>) -> Verdict {
        let fits = match (holds, faults.is_empty()) {
            (true, _) => Some(true),
            (false, true) => Some(otherwise),
            (false, false) => None,
        };
        Verdict { fits, faults }
    }
}

/// Finds the document that a path in a label leads to.
struct Lookup<'a> {
    exact: HashMap<&'a [u8], Known<'a>>,
    /// By letters, since a Mac takes two spellings for one name.
    by_letters: HashMap<Vec<char>, Vec<Known<'a>>>,
    /// Folders and links with files below them that Lore does not know.
    closed: Vec<(Vec<char>, Known<'a>)>,
    /// How messages show a path.
    paths: Paths,
}

impl<'a> Lookup<'a> {
    fn new(collection: &'a Collection, paths: Paths) -> Lookup<'a> {
        let documents = collection.documents.iter().map(Known::Document);
        let unread = collection.unread.iter().map(Known::Unread);
        let links = collection.outside.iter().map(Known::Link);
        let mut out = Lookup {
            exact: HashMap::new(),
            by_letters: HashMap::new(),
            closed: Vec::new(),
            paths,
        };
        for known in documents.chain(unread).chain(links) {
            let name = name_letters(&known.path().display());
            if known.is_closed() {
                out.closed.push((name.clone(), known));
            }
            out.by_letters.entry(name).or_default().push(known);
            out.exact.insert(known.path().as_bytes(), known);
        }
        out
    }

    /// Where `value`, written in the document at `from`, leads.
    fn target(&self, from: &TreePath, value: &str) -> Target<'a> {
        let Some(path) = resolve(from, value) else {
            return Target::Outside;
        };
        // The exact name comes first, also when Lore cannot read what has it.
        let below = |known: &Known| lies_below(path.as_bytes(), known.path().as_bytes(), b'/');
        let mut closed = self.closed.iter().map(|&(_, known)| known);
        let exact = self.exact.get(path.as_bytes()).copied();
        if let Some(known) = exact.or_else(|| closed.find(below)) {
            return known.target(path);
        }
        let name = name_letters(&path.display());
        let mut fitting = self.by_letters.get(&name).cloned().unwrap_or_default();
        let closed = self.closed.iter();
        fitting.extend(
            closed
                .filter(|(folder, _)| lies_below(&name, folder, '/'))
                .map(|&(_, known)| known),
        );
        match fitting.as_slice() {
            [] => Target::None(path),
            [known] => known.target(path),
            several => {
                let mut files: Vec<&TreePath> = several.iter().map(|known| known.path()).collect();
                files.sort();
                Target::Several(files)
            }
        }
    }

    /// The paths of `files`, as a message names them.
    fn list(&self, files: &[&TreePath]) -> String {
        let shown: Vec<String> = files
            .iter()
            .map(|path| show_path(self.paths, path))
            .collect();
        shown.join(", ")
    }

    fn unread(&self, doc: &Document, label: &str, unread: &Unread) -> NotCompared {
        let reason = format!(
            "{label} leads to {}, which could not be read. Run lore check.",
            show_path(self.paths, &unread.path)
        );
        NotCompared::new(doc, doc.label(label), "not-read", reason)
    }

    fn several(&self, doc: &Document, label: &str, files: &[&TreePath]) -> NotCompared {
        let reason = format!(
            "{label} fits several files: {}. {WRITE_ONE_EXACTLY}",
            self.list(files)
        );
        NotCompared::new(doc, doc.label(label), "several-files", reason)
    }

    fn outside(doc: &Document, label: &str) -> NotCompared {
        let reason = format!("{label} leads out of the collection. Write a path inside it.");
        NotCompared::new(doc, doc.label(label), "path-outside", reason)
    }

    /// The documents that hold the label asked for: `doc` itself, or those
    /// that it leads to; and every path that leads to no one document.
    fn holders(&self, doc: &'a Document, asked: Asked) -> (Vec<&'a Document>, Vec<NotCompared>) {
        let Some(through) = asked.through else {
            return (vec![doc], Vec::new());
        };
        let label = through.name.as_str();
        let values = match read_values(doc.label(label)) {
            Values::Missing => Vec::new(),
            Values::Other => return (Vec::new(), vec![NotCompared::not_plain(doc, label)]),
            Values::These(values) => values,
        };
        let (mut holders, mut faults) = (Vec::new(), Vec::new());
        for value in values {
            match self.target(&doc.path, value) {
                Target::One(target) => holders.push(target),
                Target::Several(files) => faults.push(self.several(doc, label, &files)),
                Target::Unread { unread, .. } => faults.push(self.unread(doc, label, unread)),
                Target::Outside => faults.push(Lookup::outside(doc, label)),
                Target::None(_) => {
                    let reason =
                        format!("{label} leads to no document that could be read. Run lore check.");
                    faults.push(NotCompared::new(
                        doc,
                        doc.label(label),
                        "no-document",
                        reason,
                    ));
                }
            }
        }
        (holders, faults)
    }

    /// The values of the label asked for, none when it is missing; and
    /// everything that kept Lore from reading one.
    fn values(&self, doc: &'a Document, asked: Asked) -> (Vec<Held<'a>>, Vec<NotCompared>) {
        let (holders, mut faults) = self.holders(doc, asked);
        let mut out = Vec::new();
        for holder in holders {
            match asked_values(holder, &asked.label.name) {
                Values::Missing => {}
                Values::Other => faults.push(NotCompared::not_plain(holder, &asked.label.name)),
                Values::These(values) => {
                    out.extend(values.into_iter().map(|value| Held { holder, value }));
                }
            }
        }
        (out, faults)
    }

    /// Whether one value holds, or why it cannot be compared.
    fn compare(&self, test: &Test, held: Held) -> Result<bool, NotCompared> {
        let Held { holder, value } = held;
        let label = test.asked.label.name.as_str();
        let wrong = |cause, form, next| {
            let value = show_text(self.paths, value);
            let reason = format!("{label} \"{value}\" is not {form}. {next}");
            NotCompared::new(holder, holder.label(label), cause, reason)
        };
        match &test.wanted {
            Wanted::Date(wanted) => match Date::parse_iso(value) {
                Some(date) => Ok(test.comparison.holds(date.cmp(wanted))),
                None => Err(wrong("not-a-date", "a date", WRITE_A_DAY)),
            },
            Wanted::Number(wanted) => match Number::parse(value) {
                Some(number) => Ok(test.comparison.holds(number.compare(wanted))),
                None => Err(wrong("not-a-number", "a number", WRITE_A_NUMBER)),
            },
            Wanted::Text(wanted) => Ok(same(wanted, value)),
            Wanted::Path(wanted) => match self.target(&holder.path, value) {
                Target::One(doc) => Ok(doc.path == *wanted),
                Target::None(path) => {
                    Ok(name_letters(&path.display()) == name_letters(&wanted.display()))
                }
                Target::Unread { path, unread } => {
                    let is_same = |a: &TreePath, b: &TreePath| {
                        name_letters(&a.display()) == name_letters(&b.display())
                    };
                    // In a folder that could not be read nobody knows whether
                    // two spellings are one file.
                    if path != *wanted && unread.cause == Cause::Folder && is_same(&path, wanted) {
                        return Err(self.unread(holder, label, unread));
                    }
                    Ok(path == *wanted)
                }
                // If the one asked for is not among them, none of them is it.
                Target::Several(files)
                    if files.iter().any(|&file| {
                        file == wanted || lies_below(wanted.as_bytes(), file.as_bytes(), b'/')
                    }) =>
                {
                    Err(self.several(holder, label, &files))
                }
                Target::Several(_) => Ok(false),
                Target::Outside => Err(Lookup::outside(holder, label)),
            },
        }
    }

    /// Compares every value, so that one that holds does not hide another
    /// that cannot be compared.
    fn passes(&self, doc: &'a Document, test: &Test) -> Verdict {
        let (values, mut faults) = self.values(doc, test.asked);
        let is_missing = values.is_empty();
        let mut holds = false;
        for held in values {
            match self.compare(test, held) {
                Ok(this_holds) => holds |= this_holds,
                Err(fault) => faults.push(fault),
            }
        }
        Verdict::of(holds, is_missing && test.or_missing, faults)
    }

    /// Whether `doc` does not have the label asked for. A value of any form
    /// means that it is there.
    fn lacks(&self, doc: &'a Document, asked: Asked) -> Verdict {
        let (holders, faults) = self.holders(doc, asked);
        let has = |holder: &&Document| {
            let values = asked_values(holder, &asked.label.name);
            !matches!(values, Values::Missing)
        };
        if holders.iter().any(has) {
            return Verdict {
                fits: Some(false),
                faults: Vec::new(),
            };
        }
        Verdict::of(false, true, faults)
    }
}

/// A value, and the document whose label holds it.
#[derive(Clone, Copy)]
struct Held<'a> {
    holder: &'a Document,
    value: &'a str,
}

/// One label that the question names, as the document has it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    label: String,
    values: Vec<String>,
    is_path: bool,
}

/// A document that belongs to the answer.
#[derive(Clone, Debug)]
pub struct Found<'a> {
    pub document: &'a Document,
    asked: Vec<Shown>,
    /// The document that has taken its place, as its label names it.
    replaced_by: Option<String>,
    /// Which of its successors were not found and why, ready to print. With one
    /// of them a document is not taken as replaced, whatever else was found.
    not_found: Option<String>,
    /// How many of the words asked for it has.
    words: usize,
    /// The first line that has one of the words, with its number.
    line: Option<(usize, String)>,
}

/// How many of the documents found have the label of an `--or-missing`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Without {
    label: String,
    with: usize,
    without: usize,
}

/// What `lore find` found, and what is not in it.
#[derive(Clone, Debug)]
pub struct Answer<'a> {
    pub as_of: Date,
    paths: Paths,
    settings: &'a Config,
    /// How many different words were asked for.
    words: usize,
    /// The words as they are printed. A hidden path stands as one of them.
    shown_words: Vec<String>,
    types: Vec<String>,
    /// Every document that matches, in order, also those beyond the limit.
    pub found: Vec<Found<'a>>,
    limit: usize,
    /// The documents that were asked, without those left out.
    pub searched: usize,
    without: Vec<Without>,
    pub replaced: usize,
    pub ended: usize,
    pub not_labelled: usize,
    /// Notes that describe a PDF.
    pdf_notes: usize,
    pub unread: &'a [Unread],
    pub not_compared: Vec<NotCompared>,
    outside: &'a [TreePath],
}

/// Answers `query` from `collection`, or says what is wrong with the question.
/// With hidden `paths` neither shows a path, also not an absolute one that
/// stands in a value or a text.
pub fn find<'a>(
    collection: &'a Collection,
    settings: &'a Config,
    query: &Query,
    as_of: Date,
    paths: Paths,
) -> Result<Answer<'a>, String> {
    let documents = &collection.documents;
    let question = Question::new(&query.words)?;
    let by_words = question.words().len() > 0;
    if !by_words && !query.words.trim().is_empty() {
        return Err(format!(
            "\"{}\" holds no word. Ask for letters or digits.",
            show_text(paths, &query.words)
        ));
    }
    let by_label =
        !(query.types.is_empty() && query.conditions.is_empty() && query.missing.is_empty());
    if !by_words && !by_label {
        return Err("Nothing asked. Give words, --type, --where or --missing.".to_string());
    }

    for name in &query.types {
        let in_use = documents
            .iter()
            .any(|doc| doc.doc_type.as_ref() == Some(name));
        if settings.type_rule(name).is_none() && !in_use {
            let known: Vec<&str> = settings.types.iter().map(|t| t.name.as_str()).collect();
            let near = did_you_mean(name, known.iter().copied());
            let name = show_text(paths, name);
            return Err(if near.is_empty() {
                format!(
                    "--type {name}: no such type. The types: {}.",
                    known.join(", ")
                )
            } else {
                format!("--type {name}: no such type.{near}")
            });
        }
    }
    let rules: Vec<&TypeRule> = query
        .types
        .iter()
        .filter_map(|name| settings.type_rule(name))
        .collect();
    let lookup = Lookup::new(collection, paths);
    let tests: Vec<Test> = query
        .conditions
        .iter()
        .map(|condition| Test::new(condition, settings, &rules, documents, &lookup))
        .collect::<Result<_, _>>()?;
    let missing: Vec<Asked> = query
        .missing
        .iter()
        .map(|name| {
            let asked = format!("--missing {}", show_text(paths, name));
            Asked::new(settings, &asked, name)
        })
        .collect::<Result<_, _>>()?;

    // How rare a word is counts every document, whatever else is asked.
    let searched: Vec<(&TreePath, Hits)> = documents
        .iter()
        .map(|doc| (&doc.path, look(&question, doc)))
        .collect();
    let order: Vec<usize> = if by_words {
        rank(&searched)
    } else {
        (0..documents.len()).collect()
    };

    let leaves_out_ended = !query.all && tests.iter().any(|t| t.asks_for_a_coming_end(as_of));
    let mut answer = Answer {
        as_of,
        paths,
        settings,
        words: question.words().len(),
        shown_words: show_words(paths, &query.words)?,
        types: query.types.iter().map(|t| show_text(paths, t)).collect(),
        found: Vec::new(),
        limit: query.limit,
        searched: 0,
        without: Vec::new(),
        replaced: 0,
        ended: 0,
        not_labelled: if by_label {
            collection.not_labelled()
        } else {
            0
        },
        pdf_notes: documents.iter().filter(|doc| describes_pdf(doc)).count(),
        unread: &collection.unread,
        not_compared: Vec::new(),
        outside: &collection.outside,
    };
    let of_the_types = |doc: &Document| match &doc.doc_type {
        _ if !by_label => true,
        Some(name) => query.types.is_empty() || query.types.contains(name),
        None => matches!(read_values(doc.label("type")), Values::Other),
    };
    let graph = SuccessorGraph::new(collection, settings);
    answer.searched = documents.iter().filter(|doc| of_the_types(doc)).count();
    for position in order {
        let doc = &documents[position];
        if !of_the_types(doc) {
            continue;
        }
        let mut verdict = passes_all(&lookup, doc, by_label, &tests, &missing);
        answer.not_compared.append(&mut verdict.faults);
        if verdict.fits != Some(true) {
            continue;
        }
        let successors = graph.judge(collection, settings, position, paths, false);
        if successors.is_unreadable() {
            let rule = doc
                .doc_type
                .as_ref()
                .and_then(|name| settings.type_rule(name));
            answer
                .not_compared
                .push(NotCompared::not_plain(doc, successor_label(rule)));
        }
        if successors.is_replaced() && !query.all {
            answer.replaced += 1;
            continue;
        }
        if leaves_out_ended && has_ended(doc, as_of) {
            answer.ended += 1;
            continue;
        }
        let hits = &searched[position].1;
        let not_found = successors.remark();
        answer.found.push(Found {
            document: doc,
            asked: shown_labels(&lookup, doc, &tests, &missing),
            replaced_by: successors.found,
            not_found,
            words: hits.full_found(),
            line: first_line(&question, settings, doc, hits, paths),
        });
    }
    answer.searched -= answer.replaced + answer.ended;
    // Two documents, or two conditions, may lead to the same fault.
    answer.not_compared.sort();
    answer.not_compared.dedup();
    for test in tests.iter().filter(|test| test.or_missing) {
        let label = test.asked.name();
        let without = answer
            .found
            .iter()
            .filter(|found| {
                found
                    .asked
                    .iter()
                    .any(|shown| shown.label == label && shown.values.is_empty())
            })
            .count();
        answer.without.push(Without {
            label,
            with: answer.found.len() - without,
            without,
        });
    }
    Ok(answer)
}

/// Whether all conditions hold. A document that one condition rules out is
/// not in the answer, whatever cannot be compared in it.
fn passes_all<'a>(
    lookup: &Lookup<'a>,
    doc: &'a Document,
    by_label: bool,
    tests: &[Test],
    missing: &[Asked],
) -> Verdict {
    let mut out = Verdict {
        fits: Some(true),
        faults: Vec::new(),
    };
    if by_label && doc.doc_type.is_none() {
        out.fits = None;
        out.faults.push(NotCompared::not_plain(doc, "type"));
    }
    let tested = tests.iter().map(|test| lookup.passes(doc, test));
    let absent = missing.iter().map(|&asked| lookup.lacks(doc, asked));
    for mut verdict in tested.chain(absent) {
        match verdict.fits {
            Some(true) => {}
            Some(false) => return verdict,
            None => out.fits = None,
        }
        out.faults.append(&mut verdict.faults);
    }
    out
}

fn successor_label(rule: Option<&TypeRule>) -> &str {
    rule.map_or("replaced_by", |rule| rule.successor.label.as_str())
}

/// Whether following successors from `next` leads back to `start`.
pub(crate) fn leads_back_to(start: usize, next: usize, edges: &[Vec<usize>]) -> bool {
    if next == start {
        return true;
    }
    let mut seen = vec![false; edges.len()];
    let mut stack = vec![next];
    seen[next] = true;
    while let Some(at) = stack.pop() {
        for &to in &edges[at] {
            if to == start {
                return true;
            }
            if !seen[to] {
                seen[to] = true;
                stack.push(to);
            }
        }
    }
    false
}

/// Those of the documents `all` that `doc` names as its successors. Names are
/// compared as `lore find` compares them, so that capitals do not count: it
/// leaves out a replaced document, however its label spells the successor.
pub fn successors_of<'a>(
    all: &'a [Document],
    settings: &Config,
    doc: &Document,
) -> Vec<&'a Document> {
    let rule = doc.doc_type.as_ref().and_then(|t| settings.type_rule(t));
    let Values::These(values) = read_values(doc.label(successor_label(rule))) else {
        return Vec::new();
    };
    if let Some(rule) = rule.filter(|rule| rule.successor.form == SuccessorForm::Id) {
        let is_named = |other: &&Document| {
            let is_of_type = other.doc_type.as_ref() == Some(&rule.name);
            is_of_type && id_of(&other.labels).is_some_and(|id| values.contains(&id))
        };
        return all.iter().filter(is_named).collect();
    }
    let at = |place: TreePath| {
        let is_alike = |other: &&Document| {
            name_letters(&other.path.display()) == name_letters(&place.display())
        };
        let same = all.iter().find(|other| other.path == place);
        same.or_else(|| all.iter().find(is_alike))
    };
    let inside = values
        .iter()
        .filter(|value| !value.starts_with("//") && !has_scheme(value));
    let named =
        inside.filter_map(|value| successor_places(&doc.path, value)?.into_iter().find_map(at));
    named.collect()
}

/// Why a path that names a successor leads to none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lost {
    NoFile,
    /// The settings exclude it. Whether it is there, Lore does not look.
    LeftOut,
}

/// The paths among the successors of `doc` that lead to nothing in the
/// collection at `root`. What Lore cannot know is not among them: a website, a
/// path out of the collection, or a folder that may not be read. `is_known`
/// says whether the collection has a file of this name, as [`Lookup`] compares
/// names.
pub(crate) fn lost_successors(
    root: &Path,
    settings: &Config,
    doc: &Document,
    is_known: impl Fn(&TreePath) -> bool,
) -> Vec<(String, Lost)> {
    let rule = doc.doc_type.as_ref().and_then(|t| settings.type_rule(t));
    let by_id = rule.is_some_and(|rule| rule.successor.form == SuccessorForm::Id);
    let values = match read_values(doc.label(successor_label(rule))) {
        Values::These(values) if !by_id => values,
        _ => return Vec::new(),
    };
    let is_no_file = |path: &TreePath| match native(path).map(|p| fs::metadata(root.join(p))) {
        Some(Ok(there)) => !there.is_file(),
        Some(Err(e)) => matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
        None => false,
    };
    let why = |value: &str| {
        if value.starts_with("//") || has_scheme(value) {
            return None;
        }
        // The whole name comes first, as in the check of links. Only if there
        // is no such file, `#` is the beginning of a heading.
        for place in successor_places(&doc.path, value)? {
            if settings.is_excluded(&place.display()) {
                return Some(Lost::LeftOut);
            }
            if !is_no_file(&place) || is_known(&place) {
                return None;
            }
        }
        Some(Lost::NoFile)
    };
    let lost = values
        .into_iter()
        .filter_map(|value| Some((value.to_string(), why(value)?)));
    lost.collect()
}

/// Why one entry of a successor label does not replace its document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SuccessorFault {
    /// The label holds neither a value nor a list of values (for example a mapping).
    Unreadable { label: String, by_id: bool },
    /// An id belongs to none, this document, or several documents.
    BadId { remark: String },
    /// A path leads to no file in the collection.
    NoFile { remark: String },
    /// A path is excluded by the settings.
    LeftOut { remark: String },
    /// Following this successor leads back to this document.
    Cycle { remark: String },
}

impl SuccessorFault {
    pub(crate) fn remark(&self) -> String {
        match self {
            SuccessorFault::Unreadable { label, by_id } => {
                let what = if *by_id { "id" } else { "path" };
                format!("{label} holds no {what}")
            }
            SuccessorFault::BadId { remark }
            | SuccessorFault::NoFile { remark }
            | SuccessorFault::LeftOut { remark }
            | SuccessorFault::Cycle { remark } => remark.clone(),
        }
    }
}

/// The successors that a document names. It is replaced only if there are some
/// and none of them has a fault.
#[derive(Default)]
pub(crate) struct Successors {
    pub found: Option<String>,
    pub faults: Vec<SuccessorFault>,
}

impl Successors {
    pub(crate) fn remark(&self) -> Option<String> {
        if self.faults.is_empty() {
            None
        } else {
            let parts: Vec<String> = self.faults.iter().map(SuccessorFault::remark).collect();
            Some(parts.join(", "))
        }
    }

    pub(crate) fn is_replaced(&self) -> bool {
        self.found.is_some() && self.faults.is_empty()
    }

    pub(crate) fn is_unreadable(&self) -> bool {
        self.faults
            .iter()
            .any(|fault| matches!(fault, SuccessorFault::Unreadable { .. }))
    }
}

/// Precomputed successor graph over all documents of a collection, so
/// `lore find` and `lore due` judge `replaced_by` with one function.
pub(crate) struct SuccessorGraph<'a> {
    exact: HashMap<&'a [u8], usize>,
    by_letters: HashMap<Vec<char>, Vec<usize>>,
    edges: Vec<Vec<usize>>,
}

impl<'a> SuccessorGraph<'a> {
    pub(crate) fn new(collection: &'a Collection, settings: &Config) -> SuccessorGraph<'a> {
        let mut exact = HashMap::with_capacity(collection.documents.len());
        let mut by_letters: HashMap<Vec<char>, Vec<usize>> = HashMap::new();
        for (index, doc) in collection.documents.iter().enumerate() {
            exact.insert(doc.path.as_bytes(), index);
            by_letters
                .entry(name_letters(&doc.path.display()))
                .or_default()
                .push(index);
        }
        let mut graph = SuccessorGraph {
            exact,
            by_letters,
            edges: vec![Vec::new(); collection.documents.len()],
        };
        for (index, doc) in collection.documents.iter().enumerate() {
            let rule = doc.doc_type.as_ref().and_then(|t| settings.type_rule(t));
            let label = successor_label(rule);
            let Values::These(values) = read_values(doc.label(label)) else {
                continue;
            };
            let mut next = Vec::new();
            if let Some(rule) = rule.filter(|rule| rule.successor.form == SuccessorForm::Id) {
                for value in values {
                    if let [one] = collection.with_id(&rule.name, value).as_slice() {
                        next.extend(graph.exact.get(one.path.as_bytes()).copied());
                    }
                }
            } else {
                let lost = collection
                    .lost
                    .get(&doc.path)
                    .map_or(&[][..], Vec::as_slice);
                for value in values {
                    if lost.iter().any(|(name, _)| name == value) {
                        continue;
                    }
                    next.extend(graph.resolve_targets(&doc.path, value));
                }
            }
            graph.edges[index] = next;
        }
        graph
    }

    fn resolve_targets(&self, from: &TreePath, value: &str) -> Vec<usize> {
        if value.starts_with("//") || has_scheme(value) {
            return Vec::new();
        }
        let Some(places) = successor_places(from, value) else {
            return Vec::new();
        };
        for place in places {
            if let Some(&target) = self.exact.get(place.as_bytes()) {
                return vec![target];
            }
            if let Some(targets) = self.by_letters.get(&name_letters(&place.display())) {
                return targets.clone();
            }
        }
        Vec::new()
    }

    /// Judges the successor label of `collection.documents[doc_index]`.
    /// When `must_be_document` is true (as for `lore due`), a path successor
    /// counts only if it resolves to a document of this collection; a PDF, an
    /// outside path or an internet address is a fault and hides nothing.
    pub(crate) fn judge(
        &self,
        collection: &Collection,
        settings: &Config,
        doc_index: usize,
        paths: Paths,
        must_be_document: bool,
    ) -> Successors {
        let doc = &collection.documents[doc_index];
        let rule = doc
            .doc_type
            .as_ref()
            .and_then(|name| settings.type_rule(name));
        let label = successor_label(rule);
        let by_id = rule.is_some_and(|rule| rule.successor.form == SuccessorForm::Id);
        let values = match read_values(doc.label(label)) {
            Values::Missing => return Successors::default(),
            Values::Other => {
                return Successors {
                    found: None,
                    faults: vec![SuccessorFault::Unreadable {
                        label: label.to_string(),
                        by_id,
                    }],
                };
            }
            Values::These(values) => values,
        };
        let (mut found, mut faults) = (Vec::new(), Vec::new());
        if let Some(rule) = rule.filter(|rule| rule.successor.form == SuccessorForm::Id) {
            for value in values {
                match collection.with_id(&rule.name, value).as_slice() {
                    [one] if one.path == doc.path => {
                        let id = show_value(paths, value, false);
                        faults.push(SuccessorFault::BadId {
                            remark: format!("{label} {id} is the id of this document"),
                        });
                    }
                    [one] => {
                        let target = self.exact.get(one.path.as_bytes()).copied();
                        if target.is_some_and(|t| leads_back_to(doc_index, t, &self.edges)) {
                            let id = show_value(paths, value, false);
                            faults.push(SuccessorFault::Cycle {
                                remark: format!("{label} {id} leads back to this document"),
                            });
                        } else {
                            found.push(one.path.display().into_owned());
                        }
                    }
                    [] => {
                        let id = show_value(paths, value, false);
                        faults.push(SuccessorFault::BadId {
                            remark: format!("{label} {id} is the id of no {}", rule.name),
                        });
                    }
                    _ => {
                        let id = show_value(paths, value, false);
                        faults.push(SuccessorFault::BadId {
                            remark: format!("{label} {id} is the id of several documents"),
                        });
                    }
                }
            }
        } else {
            let lost = collection
                .lost
                .get(&doc.path)
                .map_or(&[][..], Vec::as_slice);
            for value in values {
                match lost.iter().find(|(lost, _)| lost == value) {
                    Some((_, Lost::LeftOut)) => {
                        faults.push(SuccessorFault::LeftOut {
                            remark: format!("the file in {label} is left out by the settings"),
                        });
                    }
                    Some((_, Lost::NoFile)) => {
                        let path = show_value(paths, value, true);
                        faults.push(SuccessorFault::NoFile {
                            remark: format!("{label} {path} leads to no file"),
                        });
                    }
                    None => {
                        let targets = self.resolve_targets(&doc.path, value);
                        if must_be_document && targets.is_empty() {
                            let path = show_value(paths, value, true);
                            faults.push(SuccessorFault::NoFile {
                                remark: format!(
                                    "{label} {path} names no document of this collection"
                                ),
                            });
                        } else if targets
                            .iter()
                            .any(|&target| leads_back_to(doc_index, target, &self.edges))
                        {
                            let path = show_value(paths, value, true);
                            faults.push(SuccessorFault::Cycle {
                                remark: format!("{label} {path} leads back to this document"),
                            });
                        } else {
                            found.push(value.to_string());
                        }
                    }
                }
            }
        }
        Successors {
            found: (!found.is_empty()).then(|| found.join(", ")),
            faults,
        }
    }
}

/// Whether the last day of `doc` lies before `today`. A plan that still runs
/// is late, not ended.
fn has_ended(doc: &Document, today: Date) -> bool {
    let has_passed = |day: &str| Date::parse_iso(day).is_some_and(|d| d < today);
    !is_running_plan(doc) && holds(doc, ENDS, has_passed)
}

/// Whether `doc` is a plan that somebody still has to finish.
pub(crate) fn is_running_plan(doc: &Document) -> bool {
    doc.doc_type.as_deref() == Some("plan")
        && holds(doc, "progress", |word| matches!(word, "open" | "active"))
}

/// Whether one value of `label` is as `wanted`.
pub(crate) fn holds(doc: &Document, label: &str, wanted: impl Fn(&str) -> bool) -> bool {
    match read_values(doc.label(label)) {
        Values::These(values) => values.into_iter().any(wanted),
        _ => false,
    }
}

fn describes_pdf(doc: &Document) -> bool {
    doc.files()
        .iter()
        .any(|file| file.to_lowercase().ends_with(".pdf"))
}

/// The line of the title, or nothing if it is the name of the file.
fn title_line(doc: &Document) -> Option<usize> {
    if let Values::These(_) = read_values(doc.label("title")) {
        return doc.label("title").map(|field| field.line);
    }
    let heading = doc.body.headings.iter().find(|h| !h.text.trim().is_empty());
    heading.map(|heading| heading.line)
}

/// Looks for the words in the text, headings, title, tags and names of files.
/// The first line of the hits is one of the text whenever it can be.
fn look(question: &Question, doc: &Document) -> Hits {
    let mut hits = question.no_hits();
    if question.words().len() == 0 {
        return hits;
    }
    question.look(Place::Text, &doc.text, doc.first_line, &mut hits);
    let in_text = hits.first_line.take();
    let piece_in_text = hits.piece_first_line.take();
    for heading in &doc.body.headings {
        question.look(Place::Heading, &heading.text, heading.line, &mut hits);
    }
    let title_line = title_line(doc);
    question.look(Place::Title, &doc.title, title_line.unwrap_or(0), &mut hits);
    for (place, label) in [(Place::Title, "tags"), (Place::Text, "resource")] {
        if let Some(field) = doc.label(label) {
            if let Values::These(values) = read_values(Some(field)) {
                for value in values {
                    question.look(place, value, field.line, &mut hits);
                }
            }
        }
    }
    // Line 0 is the name of the file, which stands on no line.
    hits.first_line = in_text.or(hits.first_line.filter(|&line| line > 0));
    hits.piece_first_line = piece_in_text.or(hits.piece_first_line.filter(|&line| line > 0));
    hits
}

/// The line that shows where the words stand: the first one of the text, or
/// else the label that has them.
fn first_line(
    question: &Question,
    settings: &Config,
    doc: &Document,
    hits: &Hits,
    paths: Paths,
) -> Option<(usize, String)> {
    let line = hits.best_line()?;
    // Paths are hidden before the line is cut, so that no half path stays.
    if let Some(at) = line.checked_sub(doc.first_line) {
        let text = doc.text.split('\n').nth(at)?;
        return Some((line, excerpt(question, &show_text(paths, text))));
    }
    let field = doc.labels.fields.iter().find(|field| field.line == line)?;
    let Values::These(values) = read_values(Some(field)) else {
        return None;
    };
    let is_path = holds_path(settings, &field.key);
    let values: Vec<String> = values
        .iter()
        .map(|value| show_value(paths, value, is_path))
        .collect();
    let text = format!("{}: {}", field.key, values.join(", "));
    Some((line, excerpt(question, &text)))
}

/// Whether the label `name` holds a path. `resource` always does.
fn holds_path(settings: &Config, name: &str) -> bool {
    match settings.label(name) {
        Some(label) => label.form == Form::Path,
        None => name == "resource",
    }
}

/// `text` on one line and with no sign that could steer a terminal.
pub(crate) fn one_line(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// At most [`LINE_LENGTH`] characters of `line`, with the first fitting word
/// among them.
fn excerpt(question: &Question, line: &str) -> String {
    const CUT: &str = "...";
    let line = one_line(line);
    let length = line.chars().count();
    if length <= LINE_LENGTH {
        return line;
    }
    let (start, end) = question.first_in(&line).map_or((0, 0), |(byte, word)| {
        let start = line[..byte].chars().count();
        (start, start + word.chars().count())
    });
    let from = if end <= LINE_LENGTH - CUT.len() {
        0
    } else {
        start.saturating_sub(40)
    };
    let mut out = String::new();
    let mut room = LINE_LENGTH;
    if from > 0 {
        out.push_str(CUT);
        room -= CUT.len();
    }
    if length - from > room {
        out.extend(line.chars().skip(from).take(room - CUT.len()));
        out.push_str(CUT);
    } else {
        out.extend(line.chars().skip(from));
    }
    out
}

/// The labels that the question names, each once, with their values.
fn shown_labels<'a>(
    lookup: &Lookup<'a>,
    doc: &'a Document,
    tests: &[Test],
    missing: &[Asked],
) -> Vec<Shown> {
    let mut out: Vec<Shown> = Vec::new();
    for asked in tests.iter().map(|test| test.asked).chain(missing.to_vec()) {
        let label = asked.name();
        if out.iter().any(|shown| shown.label == label) {
            continue;
        }
        let (values, _) = lookup.values(doc, asked);
        out.push(Shown {
            label,
            values: values.iter().map(|held| held.value.to_string()).collect(),
            is_path: asked.label.form == Form::Path,
        });
    }
    out
}

pub(crate) fn show_path(paths: Paths, path: &TreePath) -> String {
    match paths {
        Paths::Revealed => one_line(&path.display()),
        Paths::Redacted => redact_bytes(path.as_bytes()),
    }
}

/// A value of a label. One that is a path is hidden as a whole.
pub(crate) fn show_value(paths: Paths, value: &str, is_path: bool) -> String {
    match paths {
        Paths::Redacted if is_path => redact(value),
        _ => show_text(paths, value),
    }
}

/// Any other text that a document or the question holds.
pub fn show_text(paths: Paths, text: &str) -> String {
    match paths {
        Paths::Revealed => text.to_string(),
        Paths::Redacted => hide_absolute(text),
    }
}

/// Hides an absolute path in `text`, and all that follows it: a path may hold
/// blanks, so nobody can say where it ends.
fn hide_absolute(text: &str) -> String {
    match split_at_absolute(text) {
        Some((before, path)) => format!("{before}{}", redact(path)),
        None => text.to_string(),
    }
}

/// The text before the first absolute path, and the rest without the blanks
/// at its end.
fn split_at_absolute(text: &str) -> Option<(&str, &str)> {
    text.char_indices()
        .map(|(at, _)| text.split_at(at))
        .find(|(before, rest)| begins_absolute(before, rest))
        .map(|(before, rest)| (before, rest.trim_end()))
}

/// The words of the question `text` as they are printed.
fn show_words(paths: Paths, text: &str) -> Result<Vec<String>, String> {
    let hidden = match paths {
        Paths::Revealed => None,
        Paths::Redacted => split_at_absolute(text),
    };
    let (open, path) = hidden.map_or((text, None), |(before, path)| (before, Some(path)));
    let question = Question::new(open)?;
    let words = question.words().map(str::to_string);
    Ok(words.chain(path.map(redact)).collect())
}

/// Whether an absolute path begins at the start of `rest`, which stands
/// behind `text`.
fn begins_absolute(text: &str, rest: &str) -> bool {
    let is_slash = |c: char| c == '/' || c == '\\';
    let ends_in_word = |text: &str| text.ends_with(char::is_alphanumeric);
    if ends_in_word(text) {
        return false;
    }
    let before = text.chars().next_back();
    let bytes = rest.as_bytes();
    let has_name = |from: usize| {
        let name = rest.get(from..).and_then(|rest| rest.chars().next());
        // `/>` ends a tag such as `<br />`.
        name.is_some_and(|c| !c.is_whitespace() && c != '>')
    };
    match bytes[0] {
        b'/' => {
            // `./a` and `../a` are relative, `://` belongs to a web address,
            // and `</b>` is a tag.
            let is_tag = || {
                let after = rest[1..].trim_start_matches(|c: char| c.is_ascii_alphanumeric());
                after.starts_with('>')
            };
            // The first folder may begin with a blank. Between two blanks a
            // slash may also mean "or", as in `tea / milk`; then only a
            // second slash makes it a path.
            let has_name = |from: usize| {
                let name = rest[from..].trim_start();
                let blank_before = before.is_some_and(char::is_whitespace);
                has_name(from)
                    || !name.is_empty()
                        && !name.starts_with('>')
                        && (!blank_before || name.contains(is_slash))
            };
            match before {
                Some('.') => ends_in_word(text.trim_end_matches('.')) && has_name(1),
                Some('/' | '\\') => false,
                Some(':') if rest.starts_with("//") && !rest.starts_with("///") => false,
                Some('<') if is_tag() => false,
                _ => has_name(1),
            }
        }
        // `\\server\folder`, but not the `\*` that Markdown writes for `*`.
        b'\\' => rest.starts_with("\\\\") && before != Some('\\') && has_name(2),
        // `~/folder` or `~name/folder`.
        b'~' => rest[1..]
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-')))
            .is_some_and(|end| rest[1 + end..].starts_with(is_slash)),
        b'f' | b'F' => bytes
            .get(..6)
            .is_some_and(|start| start.eq_ignore_ascii_case(b"file:/")),
        // `C:\folder` or `C:/folder`.
        drive if drive.is_ascii_alphabetic() => {
            bytes.get(1) == Some(&b':') && matches!(bytes.get(2), Some(b'/' | b'\\'))
        }
        _ => false,
    }
}

/// The title of `doc`. Without one of its own the document is called by its
/// file, which `paths` may hide.
pub(crate) fn show_title(paths: Paths, doc: &Document) -> String {
    match title_line(doc) {
        None if paths == Paths::Redacted => show_path(paths, &doc.path),
        _ => one_line(&show_text(paths, &doc.title)),
    }
}

/// The path and, if there is one, the line.
pub(crate) fn show_place(paths: Paths, path: &TreePath, line: Option<usize>) -> String {
    let path = show_path(paths, path);
    match line {
        Some(line) => format!("{path}:{line}"),
        None => path,
    }
}

/// Something that is not in the answer, as JSON.
pub(crate) fn gap_to_json(
    paths: Paths,
    path: &TreePath,
    line: Option<usize>,
    cause: &str,
    reason: &str,
) -> Value {
    json!({
        "path": show_path(paths, path),
        "line": line,
        "cause": cause,
        "reason": reason,
    })
}

/// The files that could not be read, as JSON.
pub(crate) fn unread_to_json(paths: Paths, unread: &[Unread]) -> Vec<Value> {
    unread
        .iter()
        .map(|u| {
            let reason = show_text(paths, &u.reason);
            gap_to_json(paths, &u.path, u.line, u.cause.as_str(), &reason)
        })
        .collect()
}

/// A line for each file that could not be read.
pub(crate) fn unread_lines(paths: Paths, unread: &[Unread]) -> impl Iterator<Item = String> + '_ {
    unread.iter().map(move |unread| {
        format!(
            "Not read: {}: {}",
            show_place(paths, &unread.path, unread.line),
            one_line(&show_text(paths, &unread.reason))
        )
    })
}

/// A line for each link that leaves the collection.
pub(crate) fn outside_lines(paths: Paths, links: &[TreePath]) -> impl Iterator<Item = String> + '_ {
    links.iter().map(move |link| {
        format!(
            "{}: a link that leaves the collection. Not read.",
            show_path(paths, link)
        )
    })
}

/// The line for documents without a type, if there are any.
pub(crate) fn not_labelled_line(count: usize) -> Option<String> {
    let (files, are) = match count {
        0 => return None,
        1 => ("file is", "is"),
        _ => ("files are", "are"),
    };
    Some(format!(
        "{count} {files} not labelled yet and {are} not in this answer."
    ))
}

impl Found<'_> {
    fn to_line(&self, paths: Paths, show_type: bool) -> String {
        let mut parts = vec![show_title(paths, self.document)];
        if show_type {
            let name = self.document.doc_type.iter();
            parts.extend(name.map(|name| one_line(&show_text(paths, name))));
        }
        for Shown {
            label,
            values,
            is_path,
        } in &self.asked
        {
            parts.push(if values.is_empty() {
                format!("no {label}")
            } else {
                let values: Vec<String> = values
                    .iter()
                    .map(|value| show_value(paths, value, *is_path))
                    .collect();
                one_line(&format!("{label} {}", values.join(", ")))
            });
        }
        if let Some(successor) = &self.replaced_by {
            let successor = show_value(paths, successor, true);
            parts.push(one_line(&format!("replaced by {successor}")));
        }
        parts.extend(self.not_found.iter().map(|remark| one_line(remark)));
        let path = show_path(paths, &self.document.path);
        parts.push(match &self.line {
            Some((line, text)) => format!("{path}:{line}: {text}"),
            None => path,
        });
        parts.join(" | ")
    }

    fn to_json(&self, paths: Paths, settings: &Config, by_words: bool) -> Value {
        let labels: Map<String, Value> = self
            .document
            .labels
            .fields
            .iter()
            .map(|field| {
                let is_path = holds_path(settings, &field.key);
                let show = |text: &str| json!(show_value(paths, text, is_path));
                let value = match (&field.value, &field.items) {
                    (FieldValue::Scalar(text), _) => show(text),
                    (_, Some(items)) => items.iter().map(|item| show(&item.text)).collect(),
                    _ => Value::Null,
                };
                (show_text(paths, &field.key), value)
            })
            .collect();
        let mut out = json!({
            "path": show_path(paths, &self.document.path),
            "title": show_title(paths, self.document),
            "type": self.document.doc_type.as_ref().map(|name| show_text(paths, name)),
            "labels": labels,
        });
        let asked: Map<String, Value> = self
            .asked
            .iter()
            .map(|shown| {
                let values = shown.values.iter();
                let values: Vec<String> = values
                    .map(|value| show_value(paths, value, shown.is_path))
                    .collect();
                (shown.label.clone(), json!(values))
            })
            .collect();
        out["asked"] = Value::Object(asked);
        if let Some(successor) = &self.replaced_by {
            out["replaced_by"] = json!(show_value(paths, successor, true));
        }
        if let Some(remark) = &self.not_found {
            out["successor_not_found"] = json!(remark);
        }
        if by_words {
            out["words_found"] = json!(self.words);
        }
        if let Some((line, text)) = &self.line {
            out["line"] = json!(line);
            out["text"] = json!(text);
        }
        out
    }
}

impl<'a> Answer<'a> {
    /// Whether everything was read and compared that may belong to it.
    pub fn is_complete(&self) -> bool {
        self.unread.is_empty() && self.not_compared.is_empty()
    }

    pub fn shown(&self) -> &[Found<'a>] {
        &self.found[..self.found.len().min(self.limit)]
    }

    /// How many documents have every word asked for.
    fn with_all_words(&self) -> usize {
        self.found
            .iter()
            .filter(|found| found.words == self.words)
            .count()
    }

    /// The first line: how many match, and how many of them are shown.
    fn headline(&self) -> String {
        let (matched, shown) = (self.found.len(), self.shown().len());
        let mut out = format!("{matched} of {} document", self.searched);
        if self.searched != 1 {
            out.push('s');
        }
        match self.types.as_slice() {
            [] => {}
            [one] => {
                let _ = write!(out, " of the type {one}");
            }
            more => {
                let _ = write!(out, " of the types {}", more.join(", "));
            }
        }
        out.push_str(" match");
        if self.words > 0 {
            let _ = write!(out, " \"{}\"", self.shown_words.join(" "));
        }
        if self.words > 1 && matched > 0 {
            let all = self.with_all_words();
            let some = matched - all;
            let _ = match self.words {
                2 => write!(out, " ({all} with both words, {some} with one)"),
                _ => write!(out, " ({all} with all words, {some} with some)"),
            };
        } else if self.words == 1 && matched > 0 {
            let all = self.with_all_words();
            if all < matched {
                let pieces = matched - all;
                let _ = write!(out, " ({all} full, {pieces} in pieces)");
            }
        }
        for without in self.without.iter().filter(|_| matched > 0) {
            let _ = write!(
                out,
                " ({} with {}, {} without)",
                without.with, without.label, without.without
            );
        }
        if matched > 0 {
            let _ = write!(out, ", {shown} shown");
        }
        out.push('.');
        if shown < matched {
            let _ = write!(out, " All with --limit {matched}.");
        }
        if self.ended > 0 {
            let _ = write!(out, " {}", ended_already(self.ended));
        }
        out
    }

    /// The first line says how many match, then each document has a line, then
    /// follows what is not in the answer.
    pub fn to_text(&self) -> String {
        let paths = self.paths;
        let mut lines = vec![self.headline()];
        let show_type = self.types.len() > 1;
        lines.extend(
            self.shown()
                .iter()
                .map(|found| found.to_line(paths, show_type)),
        );
        let them = |count: usize| if count == 1 { "it" } else { "them" };
        let s = |count: usize| if count == 1 { "" } else { "s" };
        if self.replaced > 0 {
            lines.push(format!(
                "{} replaced document{} not shown. Show {} with --all.",
                self.replaced,
                s(self.replaced),
                them(self.replaced)
            ));
        }
        if self.ended > 0 {
            lines.push(format!(
                "{} Show {} with --all.",
                ended_already(self.ended),
                them(self.ended)
            ));
        }
        lines.extend(not_labelled_line(self.not_labelled));
        if self.found.is_empty() && self.words > 0 && self.pdf_notes > 0 {
            lines.push(format!(
                "Of PDFs only the notes are searched ({} note{}).",
                self.pdf_notes,
                s(self.pdf_notes)
            ));
        }
        lines.extend(outside_lines(paths, self.outside));
        lines.extend(unread_lines(paths, self.unread));
        for fault in &self.not_compared {
            lines.push(format!(
                "Not compared: {}: {}",
                show_place(paths, &fault.path, fault.line),
                one_line(&fault.reason)
            ));
        }
        lines.push(String::new());
        lines.join("\n")
    }

    /// The same as `lore-find/v1` JSON: sorted keys, two-space indent, newline
    /// at the end. Values stand as the documents write them; a label that
    /// holds neither a value nor a list of values is `null`.
    pub fn to_json(&self) -> String {
        let paths = self.paths;
        let not_read = unread_to_json(paths, self.unread);
        let not_compared: Vec<Value> = self
            .not_compared
            .iter()
            .map(|f| gap_to_json(paths, &f.path, f.line, f.cause, &f.reason))
            .collect();
        let by_words = self.words > 0;
        let mut out = json!({
            "schema": SCHEMA,
            "as_of": self.as_of.to_string(),
            "paths": match paths {
                Paths::Redacted => "redacted",
                Paths::Revealed => "revealed",
            },
            "types": self.types,
            "words": self.shown_words,
            "searched": self.searched,
            "matched": self.found.len(),
            "shown": self.shown().len(),
            "left_out": {
                "replaced": self.replaced,
                "ended": self.ended,
                "not_labelled": self.not_labelled,
            },
            "not_read": not_read,
            "not_compared": not_compared,
            "links_outside": self
                .outside
                .iter()
                .map(|link| show_path(paths, link))
                .collect::<Vec<_>>(),
            "results": self
                .shown()
                .iter()
                .map(|found| found.to_json(paths, self.settings, by_words))
                .collect::<Vec<_>>(),
        });
        if by_words {
            out["with_all_words"] = json!(self.with_all_words());
            out["pdf_notes"] = json!(self.pdf_notes);
        }
        if !self.without.is_empty() {
            out["or_missing"] = self
                .without
                .iter()
                .map(|w| json!({"label": w.label, "with": w.with, "without": w.without}))
                .collect();
        }
        let mut text = serde_json::to_string_pretty(&out).expect("a JSON value always serializes");
        text.push('\n');
        text
    }
}

fn ended_already(count: usize) -> String {
    let verb = if count == 1 { "has" } else { "have" };
    format!("{count} {verb} ended already.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_compared_without_rounding() {
        let compare = |a: &str, b: &str| {
            Number::parse(a)
                .unwrap()
                .compare(&Number::parse(b).unwrap())
        };
        for (a, b) in [("74.30", "74.3"), ("007", "7"), ("-0", "0"), ("+1", "1.0")] {
            assert_eq!(compare(a, b), Ordering::Equal, "{a} {b}");
        }
        for (a, b) in [
            ("9", "10"),
            ("74.29", "74.3"),
            ("-2", "-1"),
            ("-1", "0.5"),
            ("0.09", "0.1"),
            ("99999999999999999999.1", "99999999999999999999.2"),
        ] {
            assert_eq!(compare(a, b), Ordering::Less, "{a} {b}");
            assert_eq!(compare(b, a), Ordering::Greater, "{b} {a}");
        }
        for bad in ["", "-", "1.", ".5", "1,5", "1e3", "a", "1.2.3"] {
            assert_eq!(Number::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_condition_is_read_from_its_text() {
        let read = |text| {
            let c = Condition::parse(text, Paths::Revealed).unwrap();
            (c.label, c.comparison, c.value)
        };
        for (text, comparison) in [
            ("ends=2027-01-01", Comparison::Equal),
            ("ends<2027-01-01", Comparison::Less),
            ("ends <= 2027-01-01", Comparison::LessOrEqual),
            ("ends>2027-01-01", Comparison::Greater),
            ("ends>=2027-01-01", Comparison::GreaterOrEqual),
        ] {
            let wanted = ("ends".to_string(), comparison, "2027-01-01".to_string());
            assert_eq!(read(text), wanted, "{text}");
        }
        assert_eq!(read("provider=a=b").2, "a=b");
        for bad in ["=x", "ends==2027-01-01", "ends=<2027-01-01", "ends="] {
            assert!(Condition::parse(bad, Paths::Revealed).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_path_in_a_label_starts_at_the_collection_or_beside_the_document() {
        let from = TreePath::from("results/2026/a.md");
        let to = |value| resolve(&from, value).map(|p| p.display().into_owned());
        for (value, path) in [
            ("/plans/b.md", "plans/b.md"),
            ("b.md", "results/2026/b.md"),
            ("./b.md#top", "results/2026/b.md"),
            ("../../plans/b.md", "plans/b.md"),
        ] {
            assert_eq!(to(value).as_deref(), Some(path), "{value}");
        }
        assert_eq!(to("../../../b.md"), None);
    }

    #[test]
    fn an_absolute_path_in_a_text_is_hidden_with_all_that_follows() {
        for path in [
            "/Users/example/My Papers/a.md",
            "/x",
            "/ Shared Papers/bill.md",
            "~/Papers/a.md",
            "~example/a.md",
            "C:\\Users\\example\\a.md",
            "c:/Users/a.md",
            "\\\\server\\papers\\a.md",
            "file:///Users/example/a.md",
        ] {
            for before in ["", "see ", "(", "<", "\"", "=", "**", "at:", "word."] {
                let shown = hide_absolute(&format!("{before}{path} "));
                assert_eq!(shown, format!("{before}{}", redact(path)), "{before}{path}");
            }
        }
        for text in [
            "2026-02-30",
            "and/or 1/2 km/h a / b",
            "tea / milk",
            "ends with a slash /",
            "./a.md ../a.md papers/a.md",
            "https://example.com/Users/a.md",
            "<b>bold</b> <br /> \\* ~5 about: ~~old~~",
        ] {
            assert_eq!(hide_absolute(text), text);
        }
        assert!(hide_absolute("editor:///Users/example/a.md").starts_with("editor:path#"));
        assert!(hide_absolute("https://example.com/?a=/Users/b").contains("?a=path#"));
    }

    /// Documents that need no files, since a Mac cannot hold two names that
    /// differ only in capitals.
    fn collection(documents: &[(&str, &str)]) -> Collection {
        let documents = documents.iter().map(|(path, labels)| Document {
            path: TreePath::from(*path),
            doc_type: Some("note".to_string()),
            title: "A".to_string(),
            labels: crate::frontmatter::parse(labels).unwrap(),
            body: Default::default(),
            text: String::new(),
            first_line: 1,
        });
        Collection {
            documents: documents.collect(),
            ..Collection::default()
        }
    }

    /// The paths found, and the reason of every value that was not compared.
    fn ask(collection: &Collection, condition: &str, paths: Paths) -> (Vec<String>, Vec<String>) {
        let settings = Config::parse(
            "labels: {about: {form: path}, progress: {form: word}}\ntypes: {note: {}}\n",
        )
        .unwrap();
        let query = Query {
            words: String::new(),
            types: Vec::new(),
            conditions: vec![Condition::parse(condition, paths).unwrap()],
            missing: Vec::new(),
            all: false,
            limit: DEFAULT_LIMIT,
        };
        let as_of = Date::parse_iso("2026-12-24").unwrap();
        let answer = find(collection, &settings, &query, as_of, paths).unwrap();
        let found = answer.found.iter();
        let faults = answer.not_compared.iter();
        (
            found
                .map(|f| f.document.path.display().into_owned())
                .collect(),
            faults.map(|f| f.reason.clone()).collect(),
        )
    }

    #[test]
    fn g15_and_g34_a_path_that_fits_several_files_is_not_guessed() {
        let two = collection(&[
            ("Plan.md", "progress: done"),
            ("plan.md", "progress: open"),
            ("a.md", "about: /PLAN.md"),
            ("b.md", "about: /plan.md"),
        ]);
        let reason = "about fits several files: Plan.md, plan.md. Write one of them exactly.";
        for progress in ["done", "open"] {
            let (found, faults) = ask(&two, &format!("about.progress={progress}"), Paths::Revealed);
            // The exact path leads to one of them, whatever the other is.
            let exact: &[&str] = if progress == "open" { &["b.md"] } else { &[] };
            assert_eq!(found, exact);
            assert_eq!(faults, [reason]);
        }
        // The same when the label itself is compared.
        let direct = ask(&two, "about=/plan.md", Paths::Revealed);
        assert_eq!(direct, (vec!["b.md".into()], vec![reason.into()]));
        let direct = ask(&two, "about=/a.md", Paths::Revealed);
        assert_eq!(direct, (vec![], vec![]));
        let (_, hidden) = ask(&two, "about=/plan.md", Paths::Redacted);
        assert!(!hidden[0].contains("lan.md"), "{hidden:?}");
        assert_eq!(hidden[0].matches("path#").count(), 2, "{hidden:?}");

        // Two ways to store an umlaut are one name too; one file is no guess.
        let umlaut = collection(&[
            ("Gebu\u{308}hr.md", "progress: done"),
            ("a.md", "about: /geb\u{fc}hr.md"),
        ]);
        let one = ask(&umlaut, "about.progress=done", Paths::Revealed);
        assert_eq!(one, (vec!["a.md".into()], vec![]));
    }

    /// `collection` with things at its paths that could not be read.
    fn with_unread(mut collection: Collection, unread: &[(&str, Cause)]) -> Collection {
        let unread = unread.iter().map(|&(path, cause)| Unread {
            path: TreePath::from(path),
            line: None,
            cause,
            reason: "It is broken.".to_string(),
        });
        collection.unread = unread.collect();
        collection
    }

    #[test]
    fn a_path_to_a_file_that_cannot_be_read_leads_to_no_other_file() {
        let documents = [
            ("plan.md", "progress: open"),
            ("a.md", "about: /Plan.md"),
            ("b.md", "about: /plan.md"),
            ("c.md", "about: /PLAN.md"),
        ];
        let one = with_unread(collection(&documents), &[("Plan.md", Cause::Labels)]);
        let unread = "about leads to Plan.md, which could not be read. Run lore check.";
        let several = "about fits several files: Plan.md, plan.md. Write one of them exactly.";
        let answer = ask(&one, "about.progress=open", Paths::Revealed);
        assert_eq!(
            answer,
            (vec!["b.md".into()], vec![unread.into(), several.into()])
        );
        // Which file it is can be said without reading it.
        for (value, found) in [("/Plan.md", "a.md"), ("/plan.md", "b.md")] {
            let answer = ask(&one, &format!("about={value}"), Paths::Revealed);
            assert_eq!(answer, (vec![found.into()], vec![several.into()]));
        }
        let (_, hidden) = ask(&one, "about.progress=open", Paths::Redacted);
        assert!(!hidden[0].contains("lan.md"), "{hidden:?}");

        // The same for a file in a folder that could not be read.
        let documents = [
            ("plans/x.md", "progress: open"),
            ("a.md", "about: /Plans/x.md"),
            ("b.md", "about: /plans/x.md"),
        ];
        let folder = with_unread(collection(&documents), &[("Plans", Cause::Folder)]);
        let unread = "about leads to Plans, which could not be read. Run lore check.";
        let answer = ask(&folder, "about.progress=open", Paths::Revealed);
        assert_eq!(answer, (vec!["b.md".into()], vec![unread.into()]));

        // And for a link that leaves the collection.
        let documents = [("plan.md", "progress: open"), ("a.md", "about: /Plan.md")];
        let mut link = collection(&documents);
        link.outside = vec![TreePath::from("Plan.md")];
        let outside = "about leads out of the collection. Write a path inside it.";
        let answer = ask(&link, "about.progress=open", Paths::Revealed);
        assert_eq!(answer, (vec![], vec![outside.into()]));
    }

    #[test]
    fn a_question_whose_path_fits_several_files_is_refused() {
        let two = collection(&[("Plan.md", ""), ("plan.md", "")]);
        let settings = Config::parse("labels: {about: {form: path}}\ntypes: {note: {}}\n").unwrap();
        let lookup = Lookup::new(&two, Paths::Revealed);
        let condition = Condition::parse("about=/PLAN.md", Paths::Revealed).unwrap();
        let refused = Test::new(&condition, &settings, &[], &two.documents, &lookup).err();
        assert_eq!(
            refused.as_deref(),
            Some(
                "--where about=/PLAN.md: the path fits several files: Plan.md, plan.md. Write \
                 one of them exactly."
            )
        );
    }

    #[test]
    fn a_long_line_is_cut_around_the_word() {
        let question = Question::new("needle").unwrap();
        let early = format!("needle {}", "ä".repeat(300));
        let cut = excerpt(&question, &early);
        assert_eq!(cut.chars().count(), LINE_LENGTH);
        assert!(cut.starts_with("needle") && cut.ends_with("..."));

        let late = format!("{} needle {}", "ä".repeat(300), "b ".repeat(300));
        let cut = excerpt(&question, &late);
        assert_eq!(cut.chars().count(), LINE_LENGTH);
        assert!(cut.starts_with("...") && cut.contains("needle") && cut.ends_with("..."));

        let last = format!("{} needle", "ä".repeat(300));
        assert!(excerpt(&question, &last).ends_with("needle"));
        assert_eq!(excerpt(&question, " a\u{1b}[31m needle "), "a [31m needle");
    }
}
