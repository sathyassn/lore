//! Findings and the `lore-report/v1` report.

use std::borrow::Cow;
use std::fmt::Write as _;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::date::Date;

/// The report schema identifier.
pub const SCHEMA: &str = "lore-report/v1";

/// Which check produced a finding. The order here is the report order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    /// A file that could not be read as a document.
    Input,
    Frontmatter,
    Provenance,
    Freshness,
    Links,
    Orphans,
}

impl Check {
    pub const ALL: [Check; 6] = [
        Check::Input,
        Check::Frontmatter,
        Check::Provenance,
        Check::Freshness,
        Check::Links,
        Check::Orphans,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Check::Input => "input",
            Check::Frontmatter => "frontmatter",
            Check::Provenance => "provenance",
            Check::Freshness => "freshness",
            Check::Links => "links",
            Check::Orphans => "orphans",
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

/// One problem in one file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    /// The tree-relative path of the file.
    pub path: TreePath,
    pub line: Option<usize>,
    pub check: Check,
    pub code: &'static str,
    pub facts: Vec<Fact>,
}

impl Finding {
    pub fn new(check: Check, code: &'static str, path: impl Into<TreePath>) -> Finding {
        Finding {
            path: path.into(),
            line: None,
            check,
            code,
            facts: Vec::new(),
        }
    }

    pub fn at(mut self, line: usize) -> Finding {
        self.line = Some(line);
        self
    }

    pub fn with(mut self, fact: Fact) -> Finding {
        self.facts.push(fact);
        self
    }
}

/// How paths and link targets appear in output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paths {
    /// `path#<first 12 hex digits of SHA-256>`, the default.
    Redacted,
    /// The tree-relative path as written.
    Revealed,
}

impl Paths {
    fn show(self, text: &str) -> String {
        match self {
            Paths::Revealed => text.to_string(),
            Paths::Redacted => redact(text),
        }
    }

    fn show_path(self, path: &TreePath) -> String {
        match self {
            Paths::Revealed => path.display().into_owned(),
            Paths::Redacted => redact_bytes(path.as_bytes()),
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
    /// In-scope documents.
    pub documents: usize,
    /// Sorted by path, line, check, code and facts.
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }

    fn count(&self, check: Check) -> usize {
        self.findings.iter().filter(|f| f.check == check).count()
    }

    /// The canonical JSON report: sorted keys, two-space indent, trailing
    /// newline. The same input gives the same bytes.
    pub fn to_json(&self, paths: Paths) -> String {
        let findings: Vec<Value> = self
            .findings
            .iter()
            .map(|f| {
                let mut object = Map::new();
                object.insert("check".into(), json!(f.check.as_str()));
                object.insert("code".into(), json!(f.code));
                object.insert("path".into(), json!(paths.show_path(&f.path)));
                if let Some(line) = f.line {
                    object.insert("line".into(), json!(line));
                }
                for fact in &f.facts {
                    let (key, value) = match fact {
                        Fact::Field(s) => ("field", json!(s)),
                        Fact::Target(s) => ("target", json!(paths.show(s))),
                        Fact::LastReviewed(s) => ("last_reviewed", json!(s)),
                        Fact::AgeDays(n) => ("age_days", json!(n)),
                        Fact::MaxAgeDays(n) => ("max_age_days", json!(n)),
                        Fact::DocType(s) => ("type", json!(s)),
                        Fact::Matches(n) => ("matches", json!(n)),
                    };
                    object.insert(key.into(), value);
                }
                Value::Object(object)
            })
            .collect();
        let mut by_check = Map::new();
        for check in Check::ALL {
            by_check.insert(check.as_str().into(), json!(self.count(check)));
        }
        let paths_mode = match paths {
            Paths::Redacted => "redacted",
            Paths::Revealed => "revealed",
        };
        let report = json!({
            "schema": SCHEMA,
            "as_of": self.as_of.to_string(),
            "paths": paths_mode,
            "summary": {
                "documents": self.documents,
                "findings": self.findings.len(),
                "by_check": by_check,
            },
            "findings": findings,
        });
        // serde_json's map keeps keys sorted, so this is canonical.
        let mut out =
            serde_json::to_string_pretty(&report).expect("a JSON value always serializes");
        out.push('\n');
        out
    }

    /// A short human summary, one line per finding.
    pub fn to_text(&self, paths: Paths) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "lore check: {} finding{} in {} document{} (as of {})",
            self.findings.len(),
            plural(self.findings.len()),
            self.documents,
            plural(self.documents),
            self.as_of
        );
        let counts: Vec<String> = Check::ALL
            .iter()
            .map(|&c| format!("{} {}", c.as_str(), self.count(c)))
            .collect();
        let _ = writeln!(out, "{}", counts.join(", "));
        for f in &self.findings {
            let location = match f.line {
                Some(line) => format!("{}:{line}", paths.show_path(&f.path)),
                None => paths.show_path(&f.path),
            };
            let mut details = Vec::new();
            for fact in &f.facts {
                details.push(match fact {
                    Fact::Field(s) => format!("field={s}"),
                    Fact::Target(s) => format!("target={}", paths.show(s)),
                    Fact::LastReviewed(s) => format!("last_reviewed={s}"),
                    Fact::AgeDays(n) => format!("age_days={n}"),
                    Fact::MaxAgeDays(n) => format!("max_age_days={n}"),
                    Fact::DocType(s) => format!("type={s}"),
                    Fact::Matches(n) => format!("matches={n}"),
                });
            }
            let _ = write!(out, "{location} {}/{}", f.check.as_str(), f.code);
            if !details.is_empty() {
                let _ = write!(out, " {}", details.join(" "));
            }
            out.push('\n');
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
    use super::{redact, redact_bytes, TreePath};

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
