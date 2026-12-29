//! Which dates of the documents come due, for `lore due`.
//!
//! The settings say for each type which labels count. A date that cannot be
//! read is named, so that no document is missing in silence.

use serde_json::{json, Map, Value};

use crate::config::{Config, SuccessorForm, TypeRule};
use crate::date::Date;
use crate::documents::{Collection, Document, Unread};
use crate::files::DAYS_IN_INBOX;
use crate::find::{
    gap_to_json, holds, is_running_plan, not_labelled_line, one_line, outside_lines, read_values,
    show_path, show_place, show_text, show_title, show_value, unread_lines, unread_to_json,
    NotCompared, SuccessorFault, SuccessorGraph, Values, ENDS, WRITE_A_DAY,
};
use crate::report::{Paths, TreePath};
use crate::words::same;

pub const SCHEMA: &str = "lore-due/v1";

const DUE: &str = "due";
const CANCEL_BY: &str = "cancel_by";
const LAST_REVIEWED: &str = "last_reviewed";

/// The labels that count in a document whose type the settings do not name.
const WITHOUT_A_RULE: [&str; 3] = [DUE, CANCEL_BY, ENDS];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Day,
    Week,
    Month,
}

/// How far ahead somebody asks, such as `90d`, `12w` or `3m`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Within {
    count: u32,
    unit: Unit,
}

impl Default for Within {
    fn default() -> Within {
        Within {
            count: 90,
            unit: Unit::Day,
        }
    }
}

impl Within {
    /// Reads a whole number above 0 with `d`, `w` or `m` right behind it.
    pub fn parse(text: &str) -> Option<Within> {
        let (count, unit) = if let Some(count) = text.strip_suffix('d') {
            (count, Unit::Day)
        } else if let Some(count) = text.strip_suffix('w') {
            (count, Unit::Week)
        } else {
            (text.strip_suffix('m')?, Unit::Month)
        };
        if !count.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let count = count.parse().ok().filter(|&count| count > 0)?;
        Some(Within { count, unit })
    }

    /// The last day of this time from `start` on, or nothing if it lies after
    /// the year 9999. A month ends on the same day of a later month, or on the
    /// last day of that month if it is shorter.
    fn last_day(self, start: Date) -> Option<Date> {
        let count = i64::from(self.count);
        let days = match self.unit {
            Unit::Day => count,
            Unit::Week => count * 7,
            Unit::Month => return months_later(start, count),
        };
        let day = Date::from_days_since_epoch(start.days_since_epoch() + days);
        (day <= Date::parse_iso("9999-12-31")?).then_some(day)
    }

    /// Such as `90 days`, or only `day` for one.
    fn in_words(self) -> String {
        let unit = match self.unit {
            Unit::Day => "day",
            Unit::Week => "week",
            Unit::Month => "month",
        };
        match self.count {
            1 => unit.to_string(),
            count => format!("{count} {unit}s"),
        }
    }

    fn as_written(self) -> String {
        let unit = match self.unit {
            Unit::Day => 'd',
            Unit::Week => 'w',
            Unit::Month => 'm',
        };
        format!("{}{unit}", self.count)
    }
}

/// Year, month and day of `date` as numbers.
fn numbers(date: Date) -> Option<[i64; 3]> {
    let text = date.to_string();
    let mut parts = text.split('-').map(|part| part.parse().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}

fn months_later(start: Date, count: i64) -> Option<Date> {
    let [year, month, day] = numbers(start)?;
    let months = year * 12 + month - 1 + count;
    let (year, month) = (months / 12, months % 12 + 1);
    // No month is shorter than 28 days.
    (28.min(day)..=day)
        .rev()
        .find_map(|day| Date::parse_iso(&format!("{year:04}-{month:02}-{day:02}")))
}

/// `date` as `29 Dec 2026`.
fn in_words(date: Date) -> String {
    let name = |month: i64| MONTHS.get(usize::try_from(month - 1).ok()?);
    numbers(date)
        .and_then(|[year, month, day]| Some(format!("{day} {} {year}", name(month)?)))
        .unwrap_or_else(|| date.to_string())
}

/// A label whose date counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counted<'a> {
    label: &'a str,
    /// The days after its date on which the document comes due.
    age: Option<u32>,
}

impl Counted<'_> {
    fn in_words(self) -> String {
        match self.age {
            None => self.label.to_string(),
            Some(1) => format!("{} + 1 day", self.label),
            Some(days) => format!("{} + {days} days", self.label),
        }
    }
}

/// The labels that count for the type `rule`. `last_reviewed` alone is a day
/// that has passed, so it counts only with an age.
fn counted_labels<'a>(settings: &Config, rule: Option<&'a TypeRule>) -> Vec<Counted<'a>> {
    let labels = match rule {
        Some(rule) => settings.due_labels(rule),
        None => WITHOUT_A_RULE.to_vec(),
    };
    let own = labels.into_iter().filter(|&label| label != LAST_REVIEWED);
    let mut out: Vec<Counted> = own.map(|label| Counted { label, age: None }).collect();
    if let Some(days) = rule.and_then(|rule| rule.max_age_days) {
        out.push(Counted {
            label: LAST_REVIEWED,
            age: Some(days),
        });
    }
    out
}

/// Says for each type which labels count, one type on a line, and then what
/// was not read.
pub fn labels_to_text(settings: &Config, unread: &[Unread], paths: Paths) -> String {
    let mut out = String::new();
    for rule in &settings.types {
        let labels: Vec<String> = counted_labels(settings, Some(rule))
            .into_iter()
            .map(Counted::in_words)
            .collect();
        let labels = match labels.as_slice() {
            [] => "no date".to_string(),
            labels => labels.join(", "),
        };
        out.push_str(&format!("{}: {labels}\n", rule.name));
    }
    out.extend(unread_lines(paths, unread).map(|line| line + "\n"));
    out
}

/// [`labels_to_text`] as JSON.
pub fn labels_to_json(settings: &Config, unread: &[Unread], paths: Paths) -> String {
    to_text(&json!({
        "schema": SCHEMA,
        "counted": counted_to_json(settings),
        "not_read": unread_to_json(paths, unread),
    }))
}

fn counted_to_json(settings: &Config) -> Value {
    let types: Map<String, Value> = settings
        .types
        .iter()
        .map(|rule| {
            let labels = counted_labels(settings, Some(rule))
                .iter()
                .map(|counted| json!({"label": counted.label, "days_after": counted.age}))
                .collect();
            (rule.name.clone(), labels)
        })
        .collect();
    Value::Object(types)
}

fn to_text(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("a JSON value always serializes");
    text.push('\n');
    text
}

/// How a date stands to today. The order is that of the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Overdue,
    Coming,
    Ended,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Overdue => "overdue",
            State::Coming => "coming",
            State::Ended => "ended",
        }
    }
}

/// One date of one document.
#[derive(Clone, Debug)]
pub struct Entry<'a> {
    pub document: &'a Document,
    pub label: &'a str,
    /// The date as the document has it.
    value: &'a str,
    /// The day on which it comes due.
    pub day: Date,
    pub state: State,
}

impl Entry<'_> {
    fn to_line(&self, paths: Paths) -> String {
        let title = show_title(paths, self.document);
        let path = show_path(paths, &self.document.path);
        let day = in_words(self.day);
        match (self.state, self.label) {
            (State::Ended, _) => format!("{title}: ended {day} ({path})"),
            (State::Overdue, DUE | ENDS) => format!("overdue since {day}: {title} ({path})"),
            (State::Overdue, LAST_REVIEWED) => {
                format!("review overdue since {day}: {title} ({path})")
            }
            (State::Overdue, label) => format!("overdue since {day}: {title}, {label} ({path})"),
            (State::Coming, label) => {
                let what = match label {
                    DUE if self.document.doc_type.as_deref() == Some("bill") => "pay by",
                    CANCEL_BY => "cancel by",
                    LAST_REVIEWED => "review by",
                    other => other,
                };
                format!("{title}: {what} {day} ({path})")
            }
        }
    }

    fn to_json(&self, paths: Paths) -> Value {
        let doc = self.document;
        json!({
            "path": show_path(paths, &doc.path),
            "line": doc.label(self.label).map(|field| field.line),
            "title": show_title(paths, doc),
            "type": doc.doc_type.as_ref().map(|name| show_text(paths, name)),
            "label": self.label,
            "value": self.value,
            "day": self.day.to_string(),
            "state": self.state.as_str(),
        })
    }
}

/// A replaced document that would have had a line in the answer.
#[derive(Clone, Debug)]
struct Replaced<'a> {
    document: &'a Document,
    /// The successor as the label names it.
    by: String,
}

/// What comes due, and what is not in the answer.
#[derive(Clone, Debug)]
pub struct Answer<'a> {
    pub as_of: Date,
    until: Date,
    within: Within,
    paths: Paths,
    settings: &'a Config,
    all: bool,
    /// What is shown, in order.
    pub entries: Vec<Entry<'a>>,
    /// How many open documents have a date that counts.
    pub with_dates: usize,
    /// How many documents have ended and have no other date in the answer.
    pub ended: usize,
    replaced: Vec<Replaced<'a>>,
    unread: &'a [Unread],
    /// Dates that cannot be read, and labels that decide about them.
    pub faults: Vec<NotCompared>,
    /// The open documents with a date that cannot be read.
    bad_dates: Vec<&'a TreePath>,
    outside: &'a [TreePath],
    not_labelled: usize,
    /// The papers that lie in the inbox for too long, with their days.
    in_inbox: Vec<(&'a TreePath, i64)>,
}

/// The dates of `collection` that come due `within` the time after `as_of`, and
/// those that are overdue. With `all` also what has ended.
pub fn due<'a>(
    collection: &'a Collection,
    settings: &'a Config,
    within: Within,
    as_of: Date,
    all: bool,
    paths: Paths,
) -> Result<Answer<'a>, String> {
    let until = within.last_day(as_of).ok_or_else(|| {
        format!(
            "--within \"{}\" ends after the year 9999. Write a shorter time.",
            within.as_written()
        )
    })?;
    let graph = SuccessorGraph::new(collection, settings);
    let mut answer = Answer {
        as_of,
        until,
        within,
        paths,
        settings,
        all,
        entries: Vec::new(),
        with_dates: 0,
        ended: 0,
        replaced: Vec::new(),
        unread: &collection.unread,
        faults: Vec::new(),
        bad_dates: Vec::new(),
        outside: &collection.outside,
        not_labelled: collection.not_labelled(),
        in_inbox: collection
            .in_inbox
            .iter()
            .filter_map(|paper| Some((&paper.path, paper.days_too_long(as_of)?)))
            .collect(),
    };
    for (index, doc) in collection.documents.iter().enumerate() {
        answer.add(collection, &graph, index, doc);
    }
    // The nearest day first, so of those that have ended the last one. Dates
    // of one day stay in the order of their paths and labels.
    let today = as_of.days_since_epoch();
    answer.entries.sort_by_key(|entry| {
        let day = entry.day.days_since_epoch();
        match entry.state {
            State::Ended => (entry.state, today - day),
            _ => (entry.state, day),
        }
    });
    Ok(answer)
}

impl<'a> Answer<'a> {
    fn add(
        &mut self,
        collection: &Collection,
        graph: &SuccessorGraph,
        index: usize,
        doc: &'a Document,
    ) {
        let Some(name) = &doc.doc_type else {
            // A type that is missing is counted with the files without labels.
            if let Values::Other = read_values(doc.label("type")) {
                self.faults.push(NotCompared::not_plain(doc, "type"));
            }
            return;
        };
        let rule = self.settings.type_rule(name);
        let default = TypeRule::default();
        let successor = &rule.unwrap_or(&default).successor;
        let is = |label: &str, word: &str| holds(doc, label, |value| same(word, value));
        let is_closed = is("progress", "done")
            || is("progress", "dropped")
            || is("status", &successor.closing_word);

        let (dates, mut faults) = self.dates(doc, rule);
        let is_shown = |entry: &Entry| entry.state != State::Ended;
        // The successor comes first: a replaced document is often closed too.
        let judged = graph.judge(collection, self.settings, index, self.paths, true);
        if let Some(by) = judged.found.as_ref().filter(|_| judged.faults.is_empty()) {
            if dates.iter().flatten().any(is_shown) {
                self.replaced.push(Replaced {
                    document: doc,
                    by: by.clone(),
                });
            }
            return;
        }
        let successor_fault = if judged.is_unreadable() {
            (!dates.is_empty() || !is_closed).then(|| NotCompared::not_plain(doc, &successor.label))
        } else if !judged.faults.is_empty() && !dates.is_empty() {
            let remark = judged.remark().unwrap_or_default();
            let only_cycle = judged
                .faults
                .iter()
                .all(|fault| matches!(fault, SuccessorFault::Cycle { .. }));
            let cause = if only_cycle {
                "replacement-circle"
            } else {
                "successor-not-found"
            };
            let what = if successor.form == SuccessorForm::Id {
                "id"
            } else {
                "path"
            };
            let reason = match (&judged.found, only_cycle) {
                (Some(by), true) => {
                    let by = show_value(self.paths, by, true);
                    format!("replaced by {by}, but {remark}. Remove this entry.")
                }
                (None, true) => {
                    format!("{remark}. Remove the label from the one that counts.")
                }
                (Some(by), false) => {
                    let by = show_value(self.paths, by, true);
                    format!(
                        "replaced by {by}, but {remark}. Correct the {what}, or remove this entry."
                    )
                }
                (None, false) => {
                    format!("{remark}. Correct the {what}, or remove the label.")
                }
            };
            let field = doc.label(&successor.label);
            Some(NotCompared::new(doc, field, cause, reason))
        } else {
            None
        };
        if is_closed {
            self.faults.extend(successor_fault);
            return;
        }
        if !faults.is_empty() {
            self.bad_dates.push(&doc.path);
        }
        // Its dates are shown, but perhaps another document has taken its place.
        faults.extend(successor_fault);
        // Whoever cannot read whether a matter is open must not hide its dates.
        for label in ["progress", "status"] {
            if let Values::Other = read_values(doc.label(label)) {
                faults.push(NotCompared::not_plain(doc, label));
            }
        }
        self.faults.append(&mut faults);
        if !dates.is_empty() {
            self.with_dates += 1;
        }
        let (open, ended): (Vec<Entry>, Vec<Entry>) =
            dates.into_iter().flatten().partition(is_shown);
        // An open payment outlasts its contract, and a document counts once.
        if open.is_empty() && !ended.is_empty() {
            self.ended += 1;
            if self.all {
                self.entries.extend(ended);
            }
        }
        self.entries.extend(open);
    }

    /// Every date of `doc` that counts, with nothing for one that is neither
    /// overdue nor near nor the end; and those that cannot be read.
    fn dates(
        &self,
        doc: &'a Document,
        rule: Option<&'a TypeRule>,
    ) -> (Vec<Option<Entry<'a>>>, Vec<NotCompared>) {
        let (mut dates, mut faults) = (Vec::new(), Vec::new());
        for Counted { label, age } in counted_labels(self.settings, rule) {
            let field = doc.label(label);
            let values = match read_values(field) {
                Values::Missing => continue,
                Values::Other => {
                    faults.push(NotCompared::not_plain(doc, label));
                    continue;
                }
                Values::These(values) => values,
            };
            for value in values {
                let Some(date) = Date::parse_iso(value) else {
                    let shown = show_text(self.paths, value);
                    let reason = format!("{label} \"{shown}\" is not a date. {WRITE_A_DAY}");
                    faults.push(NotCompared::new(doc, field, "not-a-date", reason));
                    continue;
                };
                let day = Date::from_days_since_epoch(
                    date.days_since_epoch() + i64::from(age.unwrap_or(0)),
                );
                dates.push(self.state(doc, label, day).map(|state| Entry {
                    document: doc,
                    label,
                    value,
                    day,
                    state,
                }));
            }
        }
        (dates, faults)
    }

    /// How `day` stands to today, or nothing if it is not near, or if the
    /// last day to cancel has passed: then the chance is gone.
    fn state(&self, doc: &Document, label: &str, day: Date) -> Option<State> {
        if day >= self.as_of {
            return (day <= self.until).then_some(State::Coming);
        }
        match label {
            CANCEL_BY => None,
            ENDS if !is_running_plan(doc) => Some(State::Ended),
            _ => Some(State::Overdue),
        }
    }

    /// Whether everything was read that may belong to it.
    pub fn is_complete(&self) -> bool {
        self.unread.is_empty() && self.faults.is_empty()
    }

    /// First the day that counts as today, then a line for each date, then
    /// what is not in the answer.
    pub fn to_text(&self) -> String {
        let paths = self.paths;
        let mut lines = vec![format!("as of {}", in_words(self.as_of))];
        if self.entries.iter().all(|entry| entry.state == State::Ended) {
            lines.push(self.nothing_due());
        }
        lines.extend(self.entries.iter().map(|entry| entry.to_line(paths)));
        for replaced in &self.replaced {
            lines.push(one_line(&format!(
                "{} is replaced; {} counts.",
                show_path(paths, &replaced.document.path),
                show_value(paths, &replaced.by, true)
            )));
        }
        match self.ended {
            _ if self.all => {}
            0 => {}
            1 => lines.push("1 has ended. Show it with --all.".to_string()),
            count => lines.push(format!("{count} have ended. Show them with --all.")),
        }
        lines.extend(not_labelled_line(self.not_labelled));
        lines.extend(outside_lines(paths, self.outside));
        lines.extend(unread_lines(paths, self.unread));
        for fault in &self.faults {
            lines.push(format!(
                "Not read: {}: {}",
                show_place(paths, &fault.path, fault.line),
                one_line(&fault.reason)
            ));
        }
        if !self.in_inbox.is_empty() {
            let papers = self.in_inbox.iter();
            let papers: Vec<String> = papers
                .map(|(path, days)| format!("{} ({days} days)", show_path(paths, path)))
                .collect();
            lines.push(format!(
                "In the inbox for more than {DAYS_IN_INBOX} days: {}.",
                papers.join(", ")
            ));
        }
        lines.push(String::new());
        lines.join("\n")
    }

    /// The line for an answer without a date. It says "nothing due" only if
    /// everything was read.
    fn nothing_due(&self) -> String {
        let time = self.within.in_words();
        if self.is_complete() {
            let documents = match self.with_dates {
                0 => "No document has a date that can come due.".to_string(),
                1 => "1 document has dates.".to_string(),
                count => format!("{count} documents have dates."),
            };
            return format!("Nothing due in the next {time}. {documents}");
        }
        let gap = match self.bad_dates.as_slice() {
            [] => "not everything could be read".to_string(),
            [path] => format!(
                "a date in {} could not be read",
                show_path(self.paths, path)
            ),
            paths => format!("dates in {} documents could not be read", paths.len()),
        };
        let documents = match self.with_dates {
            0 => "No other date was found.".to_string(),
            1 => "1 document has dates that can be read.".to_string(),
            count => format!("{count} documents have dates that can be read."),
        };
        format!("No date found in the next {time}, but {gap}. {documents}")
    }

    /// The same as `lore-due/v1` JSON: sorted keys, two-space indent, newline
    /// at the end.
    pub fn to_json(&self) -> String {
        let paths = self.paths;
        let mut not_read = unread_to_json(paths, self.unread);
        not_read.extend(
            self.faults
                .iter()
                .map(|f| gap_to_json(paths, &f.path, f.line, f.cause, &f.reason)),
        );
        let replaced: Vec<Value> = self
            .replaced
            .iter()
            .map(|r| {
                json!({
                    "path": show_path(paths, &r.document.path),
                    "replaced_by": show_value(paths, &r.by, true),
                })
            })
            .collect();
        to_text(&json!({
            "schema": SCHEMA,
            "as_of": self.as_of.to_string(),
            "within": self.within.as_written(),
            "until": self.until.to_string(),
            "paths": match paths {
                Paths::Redacted => "redacted",
                Paths::Revealed => "revealed",
            },
            "counted": counted_to_json(self.settings),
            "with_dates": self.with_dates,
            "matched": self.entries.len(),
            "shown": self.entries.len(),
            "left_out": {
                "replaced": replaced,
                "ended": if self.all { 0 } else { self.ended },
                "not_labelled": self.not_labelled,
            },
            "in_inbox": self
                .in_inbox
                .iter()
                .map(|(path, days)| json!({"path": show_path(paths, path), "days": days}))
                .collect::<Vec<_>>(),
            "not_read": not_read,
            "links_outside": self
                .outside
                .iter()
                .map(|link| show_path(paths, link))
                .collect::<Vec<_>>(),
            "results": self
                .entries
                .iter()
                .map(|entry| entry.to_json(paths))
                .collect::<Vec<_>>(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> Date {
        Date::parse_iso(text).unwrap()
    }

    #[test]
    fn a_time_is_a_number_with_its_unit() {
        for text in ["90d", "12w", "3m", "1d"] {
            assert_eq!(Within::parse(text).unwrap().as_written(), text);
        }
        for bad in [
            "",
            "d",
            "90",
            "3 months",
            "3M",
            "0d",
            "-1d",
            "+1d",
            "1.5m",
            "1y",
            "4294967296d",
            "٣d",
        ] {
            assert_eq!(Within::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_time_ends_on_its_last_day() {
        for (start, within, end) in [
            ("2026-12-24", "90d", Some("2027-03-24")),
            ("2026-12-24", "12w", Some("2027-03-18")),
            ("2026-12-24", "3m", Some("2027-03-24")),
            ("2026-11-30", "3m", Some("2027-02-28")),
            ("2027-11-30", "3m", Some("2028-02-29")),
            ("2026-10-31", "1m", Some("2026-11-30")),
            ("2026-12-31", "12m", Some("2027-12-31")),
            ("9999-12-31", "1d", None),
            ("9999-12-31", "1m", None),
            ("2026-12-24", "4294967295w", None),
            ("2026-12-24", "4294967295m", None),
        ] {
            let within = Within::parse(within).unwrap();
            assert_eq!(
                within.last_day(date(start)),
                end.map(date),
                "{start} {within:?}"
            );
        }
    }

    #[test]
    fn a_successor_is_found_from_the_folder_of_its_document() {
        let places = |doc: &str, name: &str| {
            crate::find::successor_places(&TreePath::from(doc), name).map(|list| {
                list.into_iter()
                    .map(|path| path.display().into_owned())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            places("insurance/car.md", "car-2028.md"),
            Some(vec!["insurance/car-2028.md".to_string()])
        );
        assert_eq!(
            places("insurance/car.md", "renewal#draft.md"),
            Some(vec![
                "insurance/renewal#draft.md".to_string(),
                "insurance/renewal".to_string(),
            ])
        );
        assert_eq!(
            places("insurance/car.md", "/bills/a.md#top"),
            Some(vec!["bills/a.md#top".to_string(), "bills/a.md".to_string(),])
        );
        assert_eq!(
            places("a/b/c.md", "../d.md"),
            Some(vec!["a/d.md".to_string()])
        );
        assert_eq!(places("c.md", "../d.md"), None);
    }

    #[test]
    fn a_day_is_written_with_the_name_of_its_month() {
        assert_eq!(in_words(date("2026-12-01")), "1 Dec 2026");
        assert_eq!(in_words(date("2027-01-31")), "31 Jan 2027");
    }
}
