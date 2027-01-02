//! Findings and the `lore-report/v2` report.

use std::borrow::Cow;
use std::fmt::Write as _;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::config::Enforce;
use crate::date::Date;
use crate::documents::Unread;
use crate::layers::{Base, Layer, ADDED_AT_TOP, ADDED_IN_PRIVACY};
use crate::privacy::{conceal, show_names, target_is_private, HIDDEN};
use crate::unfinished::{show_call, UNFINISHED_RUN};

/// The report schema identifier.
pub const SCHEMA: &str = "lore-report/v2";

/// Which check produced a finding. The order here is the report order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    /// Whether the block of labels at the top can be read.
    Frontmatter,
    /// The labels, compared with the type of the document.
    Labels,
    Freshness,
    /// The folder and the name of a file, and what a symbolic link names.
    Files,
    Links,
    Orphans,
    /// The title, the headings, the sections and the code blocks.
    Style,
    /// Private data. It stops whatever the settings enforce.
    Privacy,
}

impl Check {
    pub const ALL: [Check; 8] = [
        Check::Frontmatter,
        Check::Labels,
        Check::Freshness,
        Check::Files,
        Check::Links,
        Check::Orphans,
        Check::Style,
        Check::Privacy,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Check::Frontmatter => "frontmatter",
            Check::Labels => "labels",
            Check::Freshness => "freshness",
            Check::Files => "files",
            Check::Links => "links",
            Check::Orphans => "orphans",
            Check::Style => "style",
            Check::Privacy => "privacy",
        }
    }
}

/// A fact attached to a finding. Paths and link targets are redactable;
/// field names, dates and numbers are not.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fact {
    Field(String),
    Target(String),
    LastReviewed(String),
    AgeDays(i64),
    MaxAgeDays(u32),
    DocType(String),
    Matches(usize),
    /// The layer below the settings file that gives the rule.
    RuleFrom(Layer),
}

/// A tree-relative path with `/` separators, kept as the exact bytes the
/// operating system gave for each name.
///
/// Identity, order and redaction use these bytes, so two names that differ
/// only in bytes that are not valid UTF-8 stay two paths. For a UTF-8 path
/// the bytes are its text, so order and redaction match the text's.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreePath(Vec<u8>);

impl TreePath {
    /// A path from its exact bytes (`OsStr::as_encoded_bytes` of each name,
    /// joined with `/`).
    pub fn from_bytes(bytes: Vec<u8>) -> TreePath {
        TreePath(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The path as text when it is valid UTF-8.
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    /// How the path is shown and matched against globs: the text itself when
    /// it is valid UTF-8, otherwise the valid parts with each other byte
    /// written as `\xNN`.
    pub fn display(&self) -> Cow<'_, str> {
        if let Some(text) = self.as_str() {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(self.0.len() + 8);
        for chunk in self.0.utf8_chunks() {
            out.push_str(chunk.valid());
            for byte in chunk.invalid() {
                let _ = write!(out, "\\x{byte:02x}");
            }
        }
        Cow::Owned(out)
    }
}

impl From<&str> for TreePath {
    fn from(text: &str) -> TreePath {
        TreePath(text.as_bytes().to_vec())
    }
}

/// Whether a finding stops the check or is only listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Stops: exit 1, unless the settings only ask for a list.
    Fault,
    /// Only listed.
    Hint,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Fault => "fault",
            Level::Hint => "hint",
        }
    }
}

/// A piece of the sentence that explains a finding. Paths stand apart from
/// the text, so that the report can hide them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Text(String),
    Path(String),
    Call(String),
}

/// One problem in one file. Faults sort before hints.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub level: Level,
    /// The tree-relative path of the file.
    pub path: TreePath,
    pub line: Option<usize>,
    pub check: Check,
    pub code: &'static str,
    pub facts: Vec<Fact>,
    /// What is wrong and what to do next, in this order.
    pub message: Vec<Part>,
}

impl Finding {
    /// A fault.
    pub fn new(check: Check, code: &'static str, path: impl Into<TreePath>) -> Finding {
        Finding {
            level: Level::Fault,
            path: path.into(),
            line: None,
            check,
            code,
            facts: Vec::new(),
            message: Vec::new(),
        }
    }

    /// A hint, which is listed and does not stop.
    pub fn hint(check: Check, code: &'static str, path: impl Into<TreePath>) -> Finding {
        Finding {
            level: Level::Hint,
            ..Finding::new(check, code, path)
        }
    }

    /// Adds `text` to the message.
    pub fn say(mut self, text: impl Into<String>) -> Finding {
        self.message.push(Part::Text(text.into()));
        self
    }

    /// Adds a path or link target to the message.
    pub fn say_path(mut self, path: impl Into<String>) -> Finding {
        self.message.push(Part::Path(path.into()));
        self
    }

    /// Adds a runnable Lore command to the message.
    pub fn say_call(mut self, call: impl Into<String>) -> Finding {
        self.message.push(Part::Call(call.into()));
        self
    }

    pub fn at(mut self, line: usize) -> Finding {
        self.line = Some(line);
        self
    }

    pub fn with(mut self, fact: Fact) -> Finding {
        self.facts.push(fact);
        self
    }

    /// Says at the end that the rule comes from the layer `from`, if it does
    /// not stand in the settings file itself.
    pub(crate) fn ruled_by(self, from: Option<&Layer>) -> Finding {
        let Some(layer) = from else { return self };
        let finding = self.say(" (rule from ");
        let finding = match layer {
            Layer::Set(_) => finding.say(layer.to_string()),
            Layer::File(path) => finding.say_path(path),
        };
        finding.say(")").with(Fact::RuleFrom(layer.clone()))
    }

    /// The sentence that explains the finding, on one line and without private
    /// values.
    pub fn sentence(&self, paths: Paths) -> String {
        self.sentence_with(paths, &[])
    }

    /// [`Finding::sentence`], in which values of the kinds in `off` may stand.
    fn sentence_with(&self, paths: Paths, off: &[String]) -> String {
        let shown = self.message.iter().map(|part| match part {
            Part::Text(text) => conceal(text, off),
            Part::Path(path) => paths.show(path, off),
            Part::Call(call) => match paths {
                Paths::Revealed => show_call(call),
                Paths::Redacted => redact(call),
            },
        });
        one_line(&shown.collect::<String>())
    }
}

/// `text` with every control sign written out, so that a name with a line
/// break cannot begin a line of the report.
pub(crate) fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// How paths and link targets appear in output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paths {
    /// `path#<first 12 hex digits of SHA-256>`.
    Redacted,
    /// The tree-relative path as written, without the names that hold a
    /// private value.
    Revealed,
}

impl Paths {
    /// A path or link target as a document has it, or nothing of it if it
    /// holds a private value. Those of the kinds in `off` may be shown.
    fn show(self, text: &str, off: &[String]) -> String {
        match self {
            Paths::Revealed if target_is_private(text, off) => HIDDEN.to_string(),
            Paths::Revealed => text.to_string(),
            Paths::Redacted => redact(text),
        }
    }

    fn show_path(self, path: &TreePath, off: &[String]) -> String {
        show_names(self, path, off, false)
    }

    /// A layer as `extends` names it.
    fn show_layer(self, layer: &Layer, off: &[String]) -> String {
        match layer {
            Layer::Set(name) => name.clone(),
            Layer::File(path) => self.show(path, off),
        }
    }
}

/// `path#` followed by the first 12 hex digits of the SHA-256 of `text`.
pub fn redact(text: &str) -> String {
    redact_bytes(text.as_bytes())
}

/// [`redact`] over exact bytes, for a path that may not be valid UTF-8.
pub fn redact_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::from("path#");
    for byte in &digest[..6] {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The result of one `lore check` run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub as_of: Date,
    /// Whether faults stop, or are only shown.
    pub enforce: Enforce,
    /// The documents that were read and checked. The report shows how many.
    pub documents: Vec<TreePath>,
    /// Those of `documents` that are records of CodeFlow. Only their links,
    /// their type and private data were looked at.
    pub records: Vec<TreePath>,
    /// Faults first, then sorted by path, line, check, code and facts.
    pub findings: Vec<Finding>,
    /// Documents without labels or without `type`, if they are only listed.
    pub not_labelled: Vec<TreePath>,
    /// What could not be read, so that nothing is known about it.
    pub not_read: Vec<Unread>,
    /// The kinds of private data that the settings switch off. Names and
    /// messages may show their values.
    pub privacy_off: Vec<String>,
    /// The layers below the settings file, if it extends something.
    pub base: Option<Base>,
}

impl Report {
    /// Whether everything was read and there is no fault. Hints are listed and
    /// do not count.
    pub fn is_clean(&self) -> bool {
        self.faults() == 0 && self.not_read.is_empty()
    }

    /// 2 if something could not be read, 1 if a fault stops, or else 0.
    pub fn exit_code(&self) -> u8 {
        if !self.not_read.is_empty() {
            2
        } else {
            u8::from(self.findings.iter().any(|f| self.stops(f)))
        }
    }

    /// The fault that an unfinished run is, if there is one.
    pub fn unfinished_run(&self) -> Option<&Finding> {
        self.findings.iter().find(|f| f.code == UNFINISHED_RUN)
    }

    /// Whether `finding` stops. Private data and an unfinished run do so
    /// whatever is enforced.
    fn stops(&self, finding: &Finding) -> bool {
        let is_always = finding.check == Check::Privacy || finding.code == UNFINISHED_RUN;
        finding.level == Level::Fault && (self.enforce == Enforce::Block || is_always)
    }

    fn faults(&self) -> usize {
        let faults = self.findings.iter().filter(|f| f.level == Level::Fault);
        faults.count()
    }

    /// How many faults stop, how many would stop, and how many things are
    /// only listed.
    fn totals(&self) -> (usize, usize, usize) {
        let faults = self.faults();
        let listed = self.findings.len() - faults + self.not_labelled.len();
        let stop = self.findings.iter().filter(|f| self.stops(f)).count();
        (stop, faults - stop, listed)
    }

    fn count(&self, check: Check) -> usize {
        self.findings.iter().filter(|f| f.check == check).count()
    }

    /// The layers, and the lists to which each of them adds, so that a person
    /// can see what a layer below leaves out.
    fn settings_to_json(&self, base: &Base, paths: Paths) -> Value {
        let off = &self.privacy_off;
        let entries = |list: &str| -> Vec<Value> {
            let added = base.added.iter().filter(|added| added.list == list);
            added
                .map(|added| {
                    let mut entry = Map::new();
                    let name = if list == "allow" { "file" } else { "value" };
                    // An allowed value stays private, also if its rule is off.
                    let value = match added.list {
                        "allow_emails"
                            if paths == Paths::Revealed && !added.value.starts_with("*@") =>
                        {
                            HIDDEN.to_string()
                        }
                        _ => paths.show(&added.value, &[]),
                    };
                    entry.insert(name.into(), json!(value));
                    if let Some(kind) = &added.kind {
                        entry.insert("kind".into(), json!(kind));
                    }
                    if let Some(from) = &added.from {
                        entry.insert("rule_from".into(), json!(paths.show_layer(from, off)));
                    }
                    Value::Object(entry)
                })
                .collect()
        };
        let layers = base.layers.iter().map(|l| paths.show_layer(l, off));
        let mut settings = Map::new();
        settings.insert("extends".into(), layers.collect());
        for list in ADDED_AT_TOP {
            let values = entries(list);
            if list != "exclude_checks" || !values.is_empty() {
                settings.insert(list.into(), json!(values));
            }
        }
        let privacy = ADDED_IN_PRIVACY.map(|list| (list.to_string(), json!(entries(list))));
        settings.insert("privacy".into(), privacy.into_iter().collect());
        Value::Object(settings)
    }

    /// The canonical JSON report: sorted keys, two-space indent, trailing
    /// newline. The same input gives the same bytes.
    pub fn to_json(&self, paths: Paths) -> String {
        let off = &self.privacy_off;
        let findings: Vec<Value> = self
            .findings
            .iter()
            .map(|f| {
                let mut object = Map::new();
                object.insert("level".into(), json!(f.level.as_str()));
                object.insert("check".into(), json!(f.check.as_str()));
                object.insert("code".into(), json!(f.code));
                object.insert("path".into(), json!(paths.show_path(&f.path, off)));
                object.insert("message".into(), json!(f.sentence_with(paths, off)));
                if let Some(line) = f.line {
                    object.insert("line".into(), json!(line));
                }
                for fact in &f.facts {
                    let (key, value) = match fact {
                        Fact::Field(s) => ("field", json!(conceal(s, off))),
                        Fact::Target(s) => ("target", json!(paths.show(s, off))),
                        Fact::LastReviewed(s) => ("last_reviewed", json!(conceal(s, off))),
                        Fact::AgeDays(n) => ("age_days", json!(n)),
                        Fact::MaxAgeDays(n) => ("max_age_days", json!(n)),
                        Fact::DocType(s) => ("type", json!(conceal(s, off))),
                        Fact::Matches(n) => ("matches", json!(n)),
                        Fact::RuleFrom(l) => ("rule_from", json!(paths.show_layer(l, off))),
                    };
                    object.insert(key.into(), value);
                }
                Value::Object(object)
            })
            .collect();
        let mut by_check = Map::new();
        for check in Check::ALL {
            let count = self.count(check);
            // Style and private data are named only where some was found.
            if !matches!(check, Check::Style | Check::Privacy) || count > 0 {
                by_check.insert(check.as_str().into(), json!(count));
            }
        }
        let not_read: Vec<Value> = self
            .not_read
            .iter()
            .map(|unread| {
                json!({
                    "path": paths.show_path(&unread.path, off),
                    "code": unread.cause.as_str(),
                    "message": one_line(&conceal(&unread.reason, off)),
                })
            })
            .collect();
        let not_labelled = self.not_labelled.iter().map(|p| paths.show_path(p, off));
        let (stop, would_stop, listed) = self.totals();
        let mut report = json!({
            "schema": SCHEMA,
            "as_of": self.as_of.to_string(),
            "paths": match paths {
                Paths::Redacted => "hidden",
                Paths::Revealed => "shown",
            },
            "enforce": match self.enforce {
                Enforce::Block => "block",
                Enforce::List => "list",
            },
            "summary": {
                "documents": self.documents.len(),
                "stop": stop,
                "would_stop": would_stop,
                "listed": listed,
                "not_labelled": self.not_labelled.len(),
                "not_read": self.not_read.len(),
                "by_check": by_check,
            },
            "findings": findings,
            "not_labelled": not_labelled.collect::<Vec<String>>(),
            "not_read": not_read,
        });
        if !self.records.is_empty() {
            report["summary"]["records"] = json!(self.records.len());
        }
        if let Some(base) = &self.base {
            report["settings"] = self.settings_to_json(base, paths);
        }
        // serde_json's map keeps keys sorted, so this is canonical.
        let mut out =
            serde_json::to_string_pretty(&report).expect("a JSON value always serializes");
        out.push('\n');
        out
    }

    /// The totals on one line, then one line for each thing not read, each
    /// fault and each hint.
    pub fn to_text(&self, paths: Paths) -> String {
        let off = &self.privacy_off;
        let (stop, would_stop, listed) = self.totals();
        let mut out = format!(
            "{} document{} checked, {stop} stop, ",
            self.documents.len(),
            plural(self.documents.len())
        );
        if would_stop > 0 {
            let _ = write!(out, "{would_stop} would stop, ");
        }
        let _ = write!(out, "{listed} listed");
        if !self.not_read.is_empty() {
            let _ = write!(out, ", {} not read", self.not_read.len());
        }
        out.push('\n');
        for unread in &self.not_read {
            let path = one_line(&paths.show_path(&unread.path, off));
            let reason = one_line(&conceal(&unread.reason, off));
            let _ = writeln!(out, "unread  {path}: {reason}");
        }
        for f in &self.findings {
            let (word, end) = match f.level {
                Level::Hint => ("listed ", ""),
                Level::Fault if self.stops(f) => ("stops  ", ""),
                Level::Fault => ("would stop ", " (enforce: list)"),
            };
            let _ = write!(out, "{word} {}", one_line(&paths.show_path(&f.path, off)));
            if let Some(line) = f.line {
                let _ = write!(out, ":{line}");
            }
            let _ = writeln!(out, ": {}{end}", f.sentence_with(paths, off));
        }
        if !self.not_labelled.is_empty() {
            let count = self.not_labelled.len();
            let _ = writeln!(
                out,
                "listed  Not labelled yet: {count} file{}",
                plural(count)
            );
        }
        match self.records.len() {
            0 => {}
            1 => out.push_str(
                "1 of the documents is a record of CodeFlow. Only its links, its type and \
                 private data were checked.\n",
            ),
            count => {
                let _ = writeln!(
                    out,
                    "{count} of the documents are records of CodeFlow. Only their links, their \
                     type and private data were checked."
                );
            }
        }
        out
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

#[cfg(test)]
mod tests {
    use super::{redact, redact_bytes, Check, Fact, Finding, Level, Part, Paths, Report, TreePath};
    use crate::config::Enforce;
    use crate::date::Date;
    use crate::documents::{Cause, Unread};

    fn report(findings: Vec<Finding>) -> Report {
        Report {
            as_of: Date::parse_iso("2026-06-30").unwrap(),
            enforce: Enforce::Block,
            documents: vec!["a.md".into()],
            records: Vec::new(),
            findings,
            not_labelled: Vec::new(),
            not_read: Vec::new(),
            privacy_off: Vec::new(),
            base: None,
        }
    }

    fn fault() -> Finding {
        Finding::new(Check::Links, "broken-link", "b.md")
            .at(3)
            .with(Fact::Target("gone.md".to_string()))
            .say_path("gone.md")
            .say(" not found")
    }

    fn hint() -> Finding {
        Finding::hint(Check::Orphans, "orphan", "a.md").say("nobody links here")
    }

    #[test]
    fn a_target_with_a_private_value_is_hidden_as_a_whole() {
        let targets = [
            "staff/alice@corp.test.md",
            "staff/alice%40corp.test.md",
            "staff/alice%2540corp.test.md#notes",
            "staff/alice%40corp%2Etest.md",
            "files/10%2E1.2.3.md",
            "/home/jotest/a.md",
        ];
        let shown = |target: &str, off: &[String]| {
            let fault = Finding::new(Check::Links, "broken-link", "b.md")
                .with(Fact::Target(target.to_string()))
                .say_path(target)
                .say(" not found");
            let mut report = report(vec![fault]);
            report.privacy_off = off.to_vec();
            [
                report.to_text(Paths::Revealed),
                report.to_json(Paths::Revealed),
            ]
        };
        for target in targets {
            let [text, json] = shown(target, &[]);
            assert!(text.contains(" b.md: [hidden] not found\n"), "{text}");
            assert!(json.contains("\"target\": \"[hidden]\""), "{json}");
        }
        let off = ["email-address".to_string()];
        for target in ["staff/alice%40corp.test.md", "100%/a%20b.md", "a%zz.md"] {
            let [text, json] = shown(target, &off);
            assert!(text.contains(&format!("{target} not found")), "{text}");
            assert!(json.contains(target), "{json}");
        }
    }

    #[test]
    fn a_label_that_holds_an_address_and_more_is_hidden() {
        let label = "owner@corp.test_old";
        let fault = Finding::new(Check::Labels, "double-label", "b.md")
            .with(Fact::Field(label.to_string()))
            .say(format!("{label} stands twice"));
        let report = report(vec![fault]);
        for out in [
            report.to_text(Paths::Revealed),
            report.to_json(Paths::Revealed),
        ] {
            assert!(out.contains("[hidden]_old stands twice"), "{out}");
            assert!(!out.contains("owner"), "{out}");
        }
    }

    #[test]
    fn check_3_a_hint_alone_is_shown_and_does_not_stop() {
        let report = report(vec![hint()]);
        assert!(report.is_clean());
        assert_eq!(report.exit_code(), 0);
        assert_eq!(
            report.to_text(Paths::Revealed),
            "1 document checked, 0 stop, 1 listed\nlisted  a.md: nobody links here\n"
        );
        assert!(report.to_json(Paths::Revealed).contains("\"a.md\""));
    }

    #[test]
    fn g5_a_fault_beside_a_hint_stops() {
        let report = report(vec![fault(), hint()]);
        assert!(!report.is_clean());
        assert_eq!(report.exit_code(), 1);
        assert_eq!(
            report.to_text(Paths::Revealed),
            "1 document checked, 1 stop, 1 listed\nstops   b.md:3: gone.md not found\n\
             listed  a.md: nobody links here\n"
        );
    }

    #[test]
    fn check_4_with_enforce_list_a_fault_would_stop() {
        let mut report = report(vec![fault()]);
        report.enforce = Enforce::List;
        assert_eq!(report.exit_code(), 0);
        assert_eq!(
            report.to_text(Paths::Revealed),
            "1 document checked, 0 stop, 1 would stop, 0 listed\n\
             would stop  b.md:3: gone.md not found (enforce: list)\n"
        );
    }

    #[test]
    fn g5_something_not_read_gives_2_also_with_enforce_list() {
        let mut report = report(vec![fault()]);
        report.not_read.push(Unread {
            path: "private".into(),
            line: None,
            cause: Cause::Folder,
            reason: "the folder cannot be read.".to_string(),
        });
        assert_eq!(report.exit_code(), 2);
        report.enforce = Enforce::List;
        assert_eq!(report.exit_code(), 2);
        assert!(!report.is_clean());
        let text = report.to_text(Paths::Revealed);
        assert!(text.contains(", 1 not read\n"), "{text}");
        assert!(
            text.contains("\nunread  private: the folder cannot be read.\n"),
            "{text}"
        );
    }

    #[test]
    fn hidden_paths_stand_nowhere_in_the_report() {
        let mut report = report(vec![fault()]);
        report.not_labelled.push("secret-plan.md".into());
        for shown in [
            report.to_text(Paths::Redacted),
            report.to_json(Paths::Redacted),
        ] {
            for name in ["b.md", "gone.md", "secret-plan.md"] {
                assert!(!shown.contains(name), "{name} in {shown}");
            }
        }
        let json = report.to_json(Paths::Redacted);
        assert!(json.contains(&redact("secret-plan.md")), "{json}");
    }

    #[test]
    fn a_line_break_in_a_name_begins_no_line() {
        let odd = Finding::new(Check::Links, "broken-link", "a\nstops   b.md")
            .say_path("c\nd.md")
            .say(" not found");
        let text = report(vec![odd]).to_text(Paths::Revealed);
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(
            text.contains("a\\nstops   b.md: c\\nd.md not found"),
            "{text}"
        );
    }

    #[test]
    fn a_new_finding_is_a_fault_and_faults_come_first() {
        let fault = Finding::new(Check::Links, "broken-link", "z.md")
            .say("not found: ")
            .say_path("y.md");
        let hint = Finding::hint(Check::Orphans, "orphan", "a.md");
        assert_eq!(fault.level, Level::Fault);
        assert_eq!(hint.level, Level::Hint);
        assert!(fault < hint);
        assert_eq!(
            fault.message,
            [Part::Text("not found: ".into()), Part::Path("y.md".into())]
        );
    }

    #[test]
    fn paths_that_differ_only_in_invalid_bytes_stay_distinct() {
        let ff = TreePath::from_bytes(b"dir/a\xff.md".to_vec());
        let fe = TreePath::from_bytes(b"dir/a\xfe.md".to_vec());
        // A lossy decoding would make both `dir/a\u{FFFD}.md`.
        assert_eq!(
            String::from_utf8_lossy(ff.as_bytes()),
            String::from_utf8_lossy(fe.as_bytes())
        );
        assert_ne!(ff, fe);
        assert!(fe < ff);
        assert_eq!(ff.display(), "dir/a\\xff.md");
        assert_eq!(fe.display(), "dir/a\\xfe.md");
        assert_ne!(redact_bytes(ff.as_bytes()), redact_bytes(fe.as_bytes()));
        assert_eq!(ff.as_str(), None);
        // A UTF-8 path keeps its text, order and redaction.
        let text = TreePath::from("docs/README.md");
        assert_eq!(text.display(), "docs/README.md");
        assert_eq!(redact_bytes(text.as_bytes()), redact("docs/README.md"));
        assert!(TreePath::from("a.md") < TreePath::from("b.md"));
    }

    #[test]
    fn redaction_is_a_stable_twelve_digit_prefix() {
        // SHA-256 of the empty string starts e3b0c44298fc.
        assert_eq!(redact(""), "path#e3b0c44298fc");
        let r = redact("README.md");
        assert_eq!(r.len(), "path#".len() + 12);
        assert!(r.starts_with("path#"));
        assert_eq!(r, redact("README.md"));
        assert_ne!(r, redact("readme.md"));
    }
}
