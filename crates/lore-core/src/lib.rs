//! lore-core: read-only checks for a Markdown documentation tree.
//!
//! [`check`] walks a tree, reads the documents its [`Config`] puts in scope,
//! and returns a [`Report`] of frontmatter, provenance, freshness, link and
//! orphan findings. It never writes a file, opens a network connection or
//! runs another program.

pub mod config;
pub mod date;
pub mod frontmatter;
pub mod glob;
pub mod markdown;
pub mod report;
pub mod walk;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub use config::{Config, ConfigError, CONFIG_FILE};
pub use date::Date;
pub use report::{Check, Fact, Finding, Paths, Report, SCHEMA};

use frontmatter::{FieldValue, Fields, Split};
use markdown::{Body, LinkKind};

/// Input the check cannot run on: a missing tree or an unusable config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputError(pub String);

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InputError {}

/// Reads and validates a config file.
pub fn load_config(path: &Path) -> Result<Config, InputError> {
    let bytes = fs::read(path).map_err(|e| {
        InputError(format!(
            "cannot read config {}: {}",
            path.display(),
            e.kind()
        ))
    })?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| InputError(format!("config {} is not UTF-8", path.display())))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Config::parse(text).map_err(|e| InputError(format!("config {}: {e}", path.display())))
}

struct Doc {
    path: String,
    type_index: usize,
    body: Option<Body>,
}

/// Runs the five checks on the tree at `root`, as of `as_of`.
pub fn check(root: &Path, config: &Config, as_of: Date) -> Result<Report, InputError> {
    let root = fs::canonicalize(root)
        .map_err(|e| InputError(format!("cannot open tree {}: {}", root.display(), e.kind())))?;
    if !root.is_dir() {
        return Err(InputError(format!("{} is not a directory", root.display())));
    }
    let tree = walk::walk(&root);
    let mut findings = Vec::new();
    for (dir, _reason) in &tree.unreadable {
        findings.push(Finding::new(Check::Input, "unreadable-directory", dir));
    }

    // Files a wikilink may name: everything not excluded.
    let candidates: Vec<&str> = tree
        .files
        .iter()
        .map(String::as_str)
        .filter(|p| !config.is_excluded(p))
        .collect();
    let mut by_name: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for &path in &candidates {
        let name = file_name(path);
        by_name.entry(name).or_default().push(path);
        let stem = strip_extension(name);
        if stem != name {
            by_name.entry(stem).or_default().push(path);
        }
    }

    let mut docs: Vec<Doc> = Vec::new();
    for &path in &candidates {
        if let Some(type_index) = config.type_of(path) {
            let body = read_document(&root, path, type_index, config, as_of, &mut findings);
            docs.push(Doc {
                path: path.to_string(),
                type_index,
                body,
            });
        }
    }
    let doc_index: HashMap<&str, usize> = docs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.path.as_str(), i))
        .collect();

    let mut resolver = Resolver {
        root: &root,
        cache: HashMap::new(),
        known: tree
            .files
            .iter()
            .chain(tree.dirs.iter())
            .map(String::as_str)
            .collect(),
        has_symlinks: !tree.symlinks.is_empty(),
    };
    let mut inbound = vec![false; docs.len()];
    for (index, doc) in docs.iter().enumerate() {
        let Some(body) = &doc.body else { continue };
        let dir = parent(&doc.path);
        for link in &body.links {
            let target_doc = match link.kind {
                LinkKind::Markdown => match resolver.markdown(dir, &link.target) {
                    Resolved::Skip => None,
                    Resolved::Anchor(fragment) => {
                        if !body.anchors.contains(&fragment) {
                            findings.push(link_finding("broken-anchor", doc, link));
                        }
                        None
                    }
                    Resolved::Escapes => {
                        findings.push(link_finding("link-escapes-root", doc, link));
                        None
                    }
                    Resolved::Broken => {
                        findings.push(link_finding("broken-link", doc, link));
                        None
                    }
                    Resolved::File { path, fragment } => {
                        let target = doc_index.get(path.as_str()).copied();
                        if let (Some(t), Some(fragment)) = (target, fragment) {
                            if let Some(target_body) = &docs[t].body {
                                if !target_body.anchors.contains(&fragment) {
                                    findings.push(link_finding("broken-anchor", doc, link));
                                }
                            }
                        }
                        target
                    }
                },
                LinkKind::Wiki => {
                    let name = link.target.split(['#', '^']).next().unwrap_or("").trim();
                    if name.is_empty() {
                        None
                    } else {
                        let matches = wiki_matches(name, &by_name, &candidates);
                        match matches.as_slice() {
                            [] => {
                                findings.push(link_finding("wikilink-unresolved", doc, link));
                                None
                            }
                            [one] => doc_index.get(one).copied(),
                            many => {
                                findings.push(
                                    link_finding("wikilink-ambiguous", doc, link)
                                        .with(Fact::Matches(many.len())),
                                );
                                None
                            }
                        }
                    }
                }
            };
            if let Some(t) = target_doc {
                if t != index {
                    inbound[t] = true;
                }
            }
        }
    }

    for (index, doc) in docs.iter().enumerate() {
        if !inbound[index] && !config.is_entry_point(&doc.path) {
            findings.push(
                Finding::new(Check::Orphans, "orphan", &doc.path)
                    .with(Fact::DocType(config.types[doc.type_index].name.clone())),
            );
        }
    }

    findings.sort();
    Ok(Report {
        as_of,
        documents: docs.len(),
        findings,
    })
}

fn link_finding(code: &'static str, doc: &Doc, link: &markdown::Link) -> Finding {
    Finding::new(Check::Links, code, &doc.path)
        .at(link.line)
        .with(Fact::Target(link.target.clone()))
}

/// Reads one in-scope document, records its frontmatter, provenance and
/// freshness findings, and returns its links and anchors.
fn read_document(
    root: &Path,
    path: &str,
    type_index: usize,
    config: &Config,
    as_of: Date,
    findings: &mut Vec<Finding>,
) -> Option<Body> {
    let full = root.join(path);
    match fs::metadata(&full) {
        Ok(meta) if meta.len() > config.max_file_bytes => {
            findings.push(Finding::new(Check::Input, "file-too-large", path));
            return None;
        }
        Ok(_) => {}
        Err(_) => {
            findings.push(Finding::new(Check::Input, "unreadable-file", path));
            return None;
        }
    }
    let Ok(bytes) = fs::read(&full) else {
        findings.push(Finding::new(Check::Input, "unreadable-file", path));
        return None;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        findings.push(Finding::new(Check::Input, "not-utf8", path));
        return None;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

    match frontmatter::split(text) {
        Split::Missing => {
            findings.push(Finding::new(
                Check::Frontmatter,
                "missing-frontmatter",
                path,
            ));
            Some(markdown::parse(text, 1))
        }
        Split::Unterminated => {
            findings.push(Finding::new(Check::Frontmatter, "malformed-frontmatter", path).at(1));
            Some(markdown::parse(text, 1))
        }
        Split::Block {
            yaml,
            body_offset,
            body_line,
        } => {
            match frontmatter::parse(yaml) {
                Ok(fields) => {
                    for dup in &fields.duplicates {
                        findings.push(
                            Finding::new(Check::Frontmatter, "duplicate-field", path)
                                .at(dup.line)
                                .with(Fact::Field(dup.key.clone())),
                        );
                    }
                    check_provenance(path, &fields, config, findings);
                    check_freshness(
                        path,
                        &fields,
                        &config.types[type_index],
                        config,
                        as_of,
                        findings,
                    );
                }
                Err(malformed) => {
                    let mut finding =
                        Finding::new(Check::Frontmatter, "malformed-frontmatter", path);
                    if let Some(line) = malformed.line {
                        finding = finding.at(line);
                    }
                    findings.push(finding);
                }
            }
            Some(markdown::parse(&text[body_offset..], body_line))
        }
    }
}

const LAST_REVIEWED: &str = "last_reviewed";

fn check_provenance(path: &str, fields: &Fields, config: &Config, findings: &mut Vec<Finding>) {
    for required in &config.required {
        let present = match fields.get(required) {
            None | Some(FieldValue::Null | FieldValue::Empty) => false,
            Some(FieldValue::Scalar(s)) => !s.trim().is_empty(),
            Some(FieldValue::Complex) => true,
        };
        if !present {
            findings.push(
                Finding::new(Check::Provenance, "missing-field", path)
                    .with(Fact::Field(required.clone())),
            );
        }
    }
    let Some(field) = fields.fields.iter().find(|f| f.key == LAST_REVIEWED) else {
        return;
    };
    let valid = match &field.value {
        FieldValue::Null | FieldValue::Empty => return,
        FieldValue::Scalar(s) if s.trim().is_empty() => return,
        FieldValue::Scalar(s) => Date::parse_iso(s).is_some(),
        FieldValue::Complex => false,
    };
    if !valid {
        findings.push(
            Finding::new(Check::Provenance, "invalid-date", path)
                .at(field.line)
                .with(Fact::Field(LAST_REVIEWED.to_string())),
        );
    }
}

fn check_freshness(
    path: &str,
    fields: &Fields,
    doc_type: &config::DocType,
    config: &Config,
    as_of: Date,
    findings: &mut Vec<Finding>,
) {
    if let Some(FieldValue::Scalar(status)) = fields.get("status") {
        if config.exempt_status.iter().any(|s| s == status.trim()) {
            return;
        }
    }
    let Some(field) = fields.fields.iter().find(|f| f.key == LAST_REVIEWED) else {
        return;
    };
    let FieldValue::Scalar(text) = &field.value else {
        return;
    };
    let Some(reviewed) = Date::parse_iso(text) else {
        return;
    };
    let age = as_of.days_since_epoch() - reviewed.days_since_epoch();
    let code = if age < 0 {
        "future-date"
    } else if age > i64::from(doc_type.max_age_days) {
        "stale"
    } else {
        return;
    };
    findings.push(
        Finding::new(Check::Freshness, code, path)
            .at(field.line)
            .with(Fact::DocType(doc_type.name.clone()))
            .with(Fact::LastReviewed(reviewed.to_string()))
            .with(Fact::AgeDays(age))
            .with(Fact::MaxAgeDays(doc_type.max_age_days)),
    );
}

enum Resolved {
    /// A URL, an empty target or another target lore does not check.
    Skip,
    /// `#fragment` in the same document.
    Anchor(String),
    /// A file or folder inside the tree.
    File {
        path: String,
        fragment: Option<String>,
    },
    Escapes,
    Broken,
}

struct Resolver<'a> {
    root: &'a Path,
    cache: HashMap<PathBuf, Option<PathBuf>>,
    /// Every walked file and folder. A resolved path must be one of these
    /// exactly, so a link whose letter case differs from the file name is
    /// broken on every file system, as it is on a case-sensitive one.
    known: HashSet<&'a str>,
    has_symlinks: bool,
}

impl Resolver<'_> {
    /// Resolves a Markdown link target written in a document in `dir`.
    fn markdown(&mut self, dir: &str, raw: &str) -> Resolved {
        let target = raw.trim();
        if target.is_empty() || target.starts_with("//") || has_scheme(target) {
            return Resolved::Skip;
        }
        let (before_fragment, fragment) = match target.split_once('#') {
            Some((before, fragment)) => (before, Some(percent_decode(fragment))),
            None => (target, None),
        };
        let fragment = fragment.filter(|f| !f.is_empty());
        let path_text = percent_decode(before_fragment.split('?').next().unwrap_or(""));
        if path_text.is_empty() {
            return match fragment {
                Some(f) => Resolved::Anchor(f),
                None => Resolved::Skip,
            };
        }

        // A target that leaves the root as written escapes, wherever a
        // symbolic link might happen to lead.
        let absolute = path_text.starts_with('/');
        let mut parts: Vec<&str> = if absolute || dir.is_empty() {
            Vec::new()
        } else {
            dir.split('/').collect()
        };
        for part in path_text.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Resolved::Escapes;
                    }
                }
                other => parts.push(other),
            }
        }

        // With no symbolic link in the tree, the path as written is the
        // physical path, and the walk already lists every file and folder.
        if !self.has_symlinks {
            let written = parts.join("/");
            return if self.known.contains(written.as_str()) {
                Resolved::File {
                    path: written,
                    fragment,
                }
            } else {
                Resolved::Broken
            };
        }

        // Otherwise resolve through symbolic links as the file system does.
        let joined = if absolute {
            self.root.join(path_text.trim_start_matches('/'))
        } else {
            self.root.join(dir).join(&path_text)
        };
        let resolved = self
            .cache
            .entry(joined)
            .or_insert_with_key(|p| fs::canonicalize(p).ok())
            .clone();
        match resolved {
            None => Resolved::Broken,
            Some(real) => match real.strip_prefix(self.root) {
                Ok(rel) => {
                    let path = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/");
                    // On a case-insensitive file system the resolved path
                    // carries the on-disk case; differing only in case from
                    // the path as written means the link breaks elsewhere.
                    let written = parts.join("/");
                    let case_only =
                        path != written && path.to_lowercase() == written.to_lowercase();
                    if self.known.contains(path.as_str()) && !case_only {
                        Resolved::File { path, fragment }
                    } else {
                        Resolved::Broken
                    }
                }
                Err(_) => Resolved::Escapes,
            },
        }
    }
}

fn wiki_matches<'a>(
    name: &str,
    by_name: &BTreeMap<&str, Vec<&'a str>>,
    candidates: &[&'a str],
) -> Vec<&'a str> {
    let name = name.trim_start_matches('/');
    if !name.contains('/') {
        return by_name.get(name).cloned().unwrap_or_default();
    }
    let suffix = format!("/{name}");
    candidates
        .iter()
        .copied()
        .filter(|path| {
            let bare = strip_extension_of_path(path);
            *path == name || bare == name || path.ends_with(&suffix) || bare.ends_with(&suffix)
        })
        .collect()
}

fn has_scheme(target: &str) -> bool {
    let bytes = target.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return false;
    }
    for &b in &bytes[1..] {
        if b == b':' {
            return true;
        }
        if !(b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.') {
            return false;
        }
    }
    false
}

fn percent_decode(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| {
                char::from(b)
                    .to_digit(16)
                    .and_then(|d| u8::try_from(d).ok())
            };
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("")
}

/// `a.b.md` becomes `a.b`; a name with no dot, or only a leading dot, is kept.
fn strip_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(0) | None => name,
        Some(i) => &name[..i],
    }
}

fn strip_extension_of_path(path: &str) -> &str {
    let name = file_name(path);
    let stem = strip_extension(name);
    &path[..path.len() - (name.len() - stem.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes_are_recognized() {
        for url in [
            "http://x",
            "https://x",
            "mailto:a@b",
            "ftp://x",
            "tel:1",
            "data:x",
        ] {
            assert!(has_scheme(url), "{url}");
        }
        for path in ["a.md", "./a.md", "a/b:c.md", "#x", "../a.md"] {
            assert!(!has_scheme(path), "{path}");
        }
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("my%20file.md"), "my file.md");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("%ff"), "%ff");
    }

    #[test]
    fn extensions() {
        assert_eq!(strip_extension("a.b.md"), "a.b");
        assert_eq!(strip_extension(".hidden"), ".hidden");
        assert_eq!(strip_extension_of_path("x/y.md"), "x/y");
        assert_eq!(strip_extension_of_path("x.d/y"), "x.d/y");
    }
}
