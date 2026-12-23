//! lore-core: read-only checks, index generation and privacy scanning for a
//! Markdown tree.
//!
//! [`check`] walks a tree, reads the documents its [`Config`] puts in scope,
//! and returns a [`Report`] of frontmatter, provenance, freshness, link and
//! orphan findings. [`index::build`] reuses the same validation pipeline to
//! produce a deterministic Markdown index and `lore-manifest/v1` manifest.
//! [`privacy::scan`] runs the read-only privacy and secret scanner and returns
//! a redacted `lore-privacy/v1` [`PrivacyReport`]. Nothing in `lore-core`
//! writes a file, opens a network connection or runs another program.

pub mod config;
pub mod date;
pub mod frontmatter;
pub mod glob;
pub mod index;
pub mod markdown;
pub mod privacy;
pub mod report;
pub mod walk;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub use config::{Config, ConfigError, PrivacyConfig, CONFIG_FILE};
pub use date::Date;
pub use index::{
    ArtifactKind, DriftItem, DriftReport, DriftStatus, Index, IndexDoc, IndexOutcome,
    MANIFEST_SCHEMA,
};
pub use privacy::{
    IpAllowRule, PrivacyCategory, PrivacyFinding, PrivacyOptions, PrivacyReport, PRIVACY_SCHEMA,
};
pub use report::{Check, Fact, Finding, Paths, Report, TreePath, SCHEMA};

use frontmatter::{FieldValue, Fields, Split};
use glob::Show;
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
    load_config_as(path, &path.display().to_string(), &str::to_string)
}

/// [`load_config`], with errors that call the file `shown` and give the
/// values written in it as `show` does.
pub fn load_config_as(path: &Path, shown: &str, show: Show) -> Result<Config, InputError> {
    if is_special(path) {
        return Err(InputError(format!("config {shown} is not a regular file")));
    }
    let bytes = fs::read(path)
        .map_err(|e| InputError(format!("cannot read config {shown}: {}", e.kind())))?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| InputError(format!("config {shown} is not UTF-8")))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Config::parse_as(text, show).map_err(|e| InputError(format!("config {shown}: {e}")))
}

/// Whether something other than a regular file is at `path`, behind links too.
/// Reading a named pipe would wait for a writer, and a device may never end.
pub(crate) fn is_special(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| !meta.is_file())
}

struct Doc<'a> {
    path: &'a TreePath,
    /// The native path the document was read from.
    full: &'a Path,
    type_index: usize,
    body: Option<Body>,
    sha256: Option<String>,
    frontmatter: BTreeMap<String, String>,
}

pub(crate) struct Analysis {
    pub report: Report,
    pub indexed: Vec<IndexDoc>,
}

/// Runs the five checks on the tree at `root`, as of `as_of`.
pub fn check(root: &Path, config: &Config, as_of: Date) -> Result<Report, InputError> {
    let empty = HashSet::new();
    Ok(analyze(root, config, as_of, &empty, false)?.report)
}

pub(crate) fn analyze(
    root: &Path,
    config: &Config,
    as_of: Date,
    outputs: &HashSet<TreePath>,
    collect_index: bool,
) -> Result<Analysis, InputError> {
    let root = fs::canonicalize(root)
        .map_err(|e| InputError(format!("cannot open tree {}: {}", root.display(), e.kind())))?;
    if !root.is_dir() {
        return Err(InputError(format!("{} is not a directory", root.display())));
    }
    let tree = walk::walk(&root);
    let mut findings = Vec::new();
    for (dir, _reason) in &tree.unreadable {
        findings.push(Finding::new(
            Check::Input,
            "unreadable-directory",
            dir.clone(),
        ));
    }

    // Files a wikilink may name: everything not excluded, and the outputs of
    // `lore index`, which exist once it is done. Globs match the displayed
    // path; identity and lookups use the exact bytes.
    let candidates: Vec<&walk::File> = tree
        .files
        .iter()
        .filter(|f| !config.is_excluded(&f.path.display()))
        .collect();
    let candidate_paths: BTreeSet<&[u8]> = candidates
        .iter()
        .map(|f| &f.path)
        .chain(outputs.iter().filter(|p| !config.is_excluded(&p.display())))
        .map(TreePath::as_bytes)
        .collect();
    let candidate_paths: Vec<&[u8]> = candidate_paths.into_iter().collect();
    let mut by_name: BTreeMap<&[u8], Vec<&[u8]>> = BTreeMap::new();
    for &path in &candidate_paths {
        let name = file_name(path);
        by_name.entry(name).or_default().push(path);
        let stem = strip_extension(name);
        if stem != name {
            by_name.entry(stem).or_default().push(path);
        }
    }

    let mut docs: Vec<Doc> = Vec::new();
    for file in &candidates {
        if outputs.contains(&file.path) {
            continue;
        }
        if let Some(type_index) = config.type_of(&file.path.display()) {
            let parsed = read_document(
                file,
                type_index,
                config,
                as_of,
                collect_index,
                &mut findings,
            );
            if parsed.generated {
                continue;
            }
            docs.push(Doc {
                path: &file.path,
                full: &file.full,
                type_index,
                body: parsed.body,
                sha256: parsed.sha256,
                frontmatter: parsed.frontmatter,
            });
        }
    }
    let doc_index: HashMap<&[u8], usize> = docs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.path.as_bytes(), i))
        .collect();

    let mut resolver = Resolver {
        root: &root,
        cache: HashMap::new(),
        known: tree
            .files
            .iter()
            .map(|f| &f.path)
            .chain(tree.dirs.iter())
            .chain(outputs.iter())
            .map(TreePath::as_bytes)
            .collect(),
        outputs: outputs.iter().map(TreePath::as_bytes).collect(),
        folders: tree.dirs.iter().map(TreePath::as_bytes).collect(),
        has_symlinks: !tree.symlinks.is_empty(),
    };
    let mut inbound = vec![false; docs.len()];
    let mut links_out: Vec<BTreeSet<TreePath>> = if collect_index {
        vec![BTreeSet::new(); docs.len()]
    } else {
        Vec::new()
    };
    let mut links_in: Vec<BTreeSet<TreePath>> = if collect_index {
        vec![BTreeSet::new(); docs.len()]
    } else {
        Vec::new()
    };
    for (index, doc) in docs.iter().enumerate() {
        let Some(body) = &doc.body else { continue };
        let dir = parent(doc.path.as_bytes());
        let native_dir = doc.full.parent().unwrap_or(&root);
        for link in &body.links {
            let target_doc = match link.kind {
                LinkKind::Markdown => match resolver.markdown(dir, native_dir, &link.target) {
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
                        let target = doc_index.get(path.as_slice()).copied();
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
                        let matches = wiki_matches(name, &by_name, &candidate_paths);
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
                    if collect_index {
                        links_out[index].insert(docs[t].path.clone());
                        links_in[t].insert(doc.path.clone());
                    }
                }
            }
        }
    }

    for (index, doc) in docs.iter().enumerate() {
        if !inbound[index] && !config.is_entry_point(&doc.path.display()) {
            findings.push(
                Finding::new(Check::Orphans, "orphan", doc.path.clone())
                    .with(Fact::DocType(config.types[doc.type_index].name.clone())),
            );
        }
    }

    findings.sort();
    let report = Report {
        as_of,
        documents: docs.len(),
        findings,
    };

    let indexed = if collect_index && report.is_clean() {
        docs.into_iter()
            .zip(links_out)
            .zip(links_in)
            .map(|((doc, out), incoming)| {
                let headings = doc
                    .body
                    .as_ref()
                    .map(|b| b.anchors.iter().cloned().collect())
                    .unwrap_or_default();
                let title = resolve_title(&doc.frontmatter, doc.body.as_ref(), doc.path);
                IndexDoc {
                    path: doc.path.clone(),
                    doc_type: config.types[doc.type_index].name.clone(),
                    title,
                    entry_point: config.is_entry_point(&doc.path.display()),
                    sha256: doc.sha256.unwrap_or_default(),
                    frontmatter: doc.frontmatter,
                    headings,
                    links_out: out.into_iter().collect(),
                    links_in: incoming.into_iter().collect(),
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    Ok(Analysis { report, indexed })
}

fn resolve_title(
    frontmatter: &BTreeMap<String, String>,
    body: Option<&Body>,
    path: &TreePath,
) -> String {
    if let Some(title) = frontmatter
        .get("title")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return title.to_string();
    }
    if let Some(h1) = body.and_then(|b| b.title.as_deref()) {
        return h1.to_string();
    }
    let stem = strip_extension(file_name(path.as_bytes()));
    TreePath::from_bytes(stem.to_vec()).display().into_owned()
}

fn link_finding(code: &'static str, doc: &Doc, link: &markdown::Link) -> Finding {
    Finding::new(Check::Links, code, doc.path.clone())
        .at(link.line)
        .with(Fact::Target(link.target.clone()))
}

#[derive(Default)]
struct ParsedDocument {
    /// An index or manifest of an earlier run, which is not a document.
    generated: bool,
    body: Option<Body>,
    sha256: Option<String>,
    frontmatter: BTreeMap<String, String>,
}

/// Reads one in-scope document, records its frontmatter, provenance and
/// freshness findings, and returns its parsed body and metadata.
fn read_document(
    file: &walk::File,
    type_index: usize,
    config: &Config,
    as_of: Date,
    collect_index: bool,
    findings: &mut Vec<Finding>,
) -> ParsedDocument {
    let path = &file.path;
    let full = &file.full;
    match fs::metadata(full) {
        Ok(meta) if meta.len() > config.max_file_bytes => {
            findings.push(Finding::new(Check::Input, "file-too-large", path.clone()));
            return ParsedDocument::default();
        }
        Ok(_) => {}
        Err(_) => {
            findings.push(Finding::new(Check::Input, "unreadable-file", path.clone()));
            return ParsedDocument::default();
        }
    }
    let Ok(bytes) = fs::read(full) else {
        findings.push(Finding::new(Check::Input, "unreadable-file", path.clone()));
        return ParsedDocument::default();
    };
    let sha256 = if collect_index {
        Some(index::sha256_hex(&bytes))
    } else {
        None
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        findings.push(Finding::new(Check::Input, "not-utf8", path.clone()));
        return ParsedDocument::default();
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

    match frontmatter::split(text) {
        Split::Missing if index::is_generated(&bytes) => ParsedDocument {
            generated: true,
            ..ParsedDocument::default()
        },
        Split::Missing => {
            findings.push(Finding::new(
                Check::Frontmatter,
                "missing-frontmatter",
                path.clone(),
            ));
            ParsedDocument {
                body: Some(markdown::parse(text, 1)),
                sha256,
                ..ParsedDocument::default()
            }
        }
        Split::Unterminated => {
            findings.push(
                Finding::new(Check::Frontmatter, "malformed-frontmatter", path.clone()).at(1),
            );
            ParsedDocument {
                body: Some(markdown::parse(text, 1)),
                sha256,
                ..ParsedDocument::default()
            }
        }
        Split::Block {
            yaml,
            body_offset,
            body_line,
        } => {
            let mut frontmatter = BTreeMap::new();
            match frontmatter::parse(yaml) {
                Ok(fields) => {
                    for dup in &fields.duplicates {
                        findings.push(
                            Finding::new(Check::Frontmatter, "duplicate-field", path.clone())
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
                    if collect_index {
                        for field in fields.fields {
                            if let FieldValue::Scalar(value) = field.value {
                                frontmatter.insert(field.key, value);
                            }
                        }
                    }
                }
                Err(malformed) => {
                    let mut finding =
                        Finding::new(Check::Frontmatter, "malformed-frontmatter", path.clone());
                    if let Some(line) = malformed.line {
                        finding = finding.at(line);
                    }
                    findings.push(finding);
                }
            }
            ParsedDocument {
                generated: false,
                body: Some(markdown::parse(&text[body_offset..], body_line)),
                sha256,
                frontmatter,
            }
        }
    }
}

const LAST_REVIEWED: &str = "last_reviewed";

fn check_provenance(
    path: &TreePath,
    fields: &Fields,
    config: &Config,
    findings: &mut Vec<Finding>,
) {
    for required in &config.required {
        let present = match fields.get(required) {
            None | Some(FieldValue::Null | FieldValue::Empty) => false,
            Some(FieldValue::Scalar(s)) => !s.trim().is_empty(),
            Some(FieldValue::Complex) => true,
        };
        if !present {
            findings.push(
                Finding::new(Check::Provenance, "missing-field", path.clone())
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
            Finding::new(Check::Provenance, "invalid-date", path.clone())
                .at(field.line)
                .with(Fact::Field(LAST_REVIEWED.to_string())),
        );
    }
}

fn check_freshness(
    path: &TreePath,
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
        Finding::new(Check::Freshness, code, path.clone())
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
    /// A file or folder inside the tree, by its exact relative path bytes.
    File {
        path: Vec<u8>,
        fragment: Option<String>,
    },
    Escapes,
    Broken,
}

struct Resolver<'a> {
    root: &'a Path,
    /// Where each path leads, by its exact text: two equal `PathBuf`s may
    /// differ in a closing slash, which only a folder may have.
    cache: HashMap<OsString, Option<PathBuf>>,
    /// Every walked file and folder, and the outputs. A resolved path must be
    /// one of these exactly, so a link whose letter case differs from the file
    /// name is broken on every file system, as it is on a case-sensitive one.
    known: HashSet<&'a [u8]>,
    /// The files `lore index` is about to write, which may not exist yet.
    outputs: HashSet<&'a [u8]>,
    /// The walked folders alone, a subset of what [`Resolver::is_folder`] finds.
    folders: HashSet<&'a [u8]>,
    has_symlinks: bool,
}

impl Resolver<'_> {
    /// Whether the folder at the tree path `rel` exists, walked or skipped
    /// (as `.git` is), under exactly this name and not through a link.
    fn is_folder(&self, rel: &[u8]) -> bool {
        if self.folders.contains(rel) {
            return true;
        }
        let Ok(rel) = std::str::from_utf8(rel) else {
            return false;
        };
        let full = self.root.join(rel);
        full.is_dir() && fs::canonicalize(&full).is_ok_and(|real| real == full)
    }

    /// Resolves a Markdown link target written in a document in the folder
    /// `dir` (exact relative bytes), which is `native_dir` on disk.
    fn markdown(&mut self, dir: &[u8], native_dir: &Path, raw: &str) -> Resolved {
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
        let mut parts: Vec<&[u8]> = if absolute || dir.is_empty() {
            Vec::new()
        } else {
            dir.split(|&b| b == b'/').collect()
        };
        let mut missing_folder = false;
        for part in path_text.as_bytes().split(|&b| b == b'/') {
            match part {
                b"" | b"." => {}
                b".." => {
                    missing_folder |= !self.is_folder(&parts.join(&b'/'));
                    if parts.pop().is_none() {
                        return Resolved::Escapes;
                    }
                }
                other => parts.push(other),
            }
        }

        // With no symbolic link in the tree, the path as written is the
        // physical path, and the walk already lists every file and folder.
        let written = parts.join(&b'/');
        if !self.has_symlinks {
            return if !missing_folder && self.known.contains(written.as_slice()) {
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
            native_dir.join(&path_text)
        };
        let resolved = self
            .cache
            .entry(joined.into_os_string())
            .or_insert_with_key(|p| {
                real_location(Path::new(p)).or_else(|| {
                    // Only an output may be missing, and it is no folder.
                    let (real, needs_folder) = planned_location(Path::new(p), &mut 40)?;
                    let rel = tree_bytes(real.strip_prefix(self.root).ok()?);
                    (!needs_folder && self.outputs.contains(rel.as_slice())).then_some(real)
                })
            })
            .clone();
        match resolved {
            None => Resolved::Broken,
            Some(real) => match real.strip_prefix(self.root) {
                Ok(rel) => {
                    let path = tree_bytes(rel);
                    // On a case-insensitive file system the resolved path
                    // carries the on-disk case; differing only in case from
                    // the path as written means the link breaks elsewhere.
                    let case_only = path != written && same_ignoring_case(&path, &written);
                    if self.known.contains(path.as_slice()) && !case_only {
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

/// The bytes of a tree path, with `/` between the names.
fn tree_bytes(rel: &Path) -> Vec<u8> {
    rel.components()
        .map(|c| c.as_os_str().as_encoded_bytes())
        .collect::<Vec<_>>()
        .join(&b'/')
}

/// Where `path` leads if it exists. `canonicalize` alone accepts a file with a
/// closing slash on macOS, but nothing can open such a path.
fn real_location(path: &Path) -> Option<PathBuf> {
    fs::metadata(path).and_then(|_| fs::canonicalize(path)).ok()
}

/// Where the absolute `path` leads if its last parts do not exist yet, and
/// whether only a folder may be there, because `path` or a link it ends in has
/// a closing slash. Follows at most `links` symbolic links that lead to
/// nothing, also in a loop. `..` needs an existing folder, as it does for the
/// file system.
fn planned_location(path: &Path, links: &mut u8) -> Option<(PathBuf, bool)> {
    let text = path.as_os_str().as_encoded_bytes();
    let closed = text.ends_with(b"/") || text.ends_with(b"/.");
    let mut needs_folder = false;
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.is_dir().then_some(())?;
                resolved.pop();
            }
            Component::Normal(name) => {
                let next = resolved.join(name);
                (resolved, needs_folder) = if let Some(real) = real_location(&next) {
                    (real, false)
                } else if let Ok(target) = fs::read_link(&next) {
                    *links = links.checked_sub(1)?;
                    planned_location(&resolved.join(target), links)?
                } else {
                    (next, false)
                };
            }
            other => resolved.push(other.as_os_str()),
        }
    }
    Some((resolved, needs_folder || closed))
}

/// Candidates a wikilink `name` matches. Names are compared as exact bytes,
/// so a file name that is not valid UTF-8 matches no wikilink text.
fn wiki_matches<'a>(
    name: &str,
    by_name: &BTreeMap<&[u8], Vec<&'a [u8]>>,
    candidates: &[&'a [u8]],
) -> Vec<&'a [u8]> {
    let name = name.trim_start_matches('/').as_bytes();
    if !name.contains(&b'/') {
        return by_name.get(name).cloned().unwrap_or_default();
    }
    let mut suffix = Vec::with_capacity(name.len() + 1);
    suffix.push(b'/');
    suffix.extend_from_slice(name);
    candidates
        .iter()
        .copied()
        .filter(|path| {
            let bare = strip_extension_of_path(path);
            *path == name || bare == name || path.ends_with(&suffix) || bare.ends_with(&suffix)
        })
        .collect()
}

/// Whether two paths differ only in letter case: Unicode case for UTF-8
/// paths, ASCII case otherwise.
fn same_ignoring_case(a: &[u8], b: &[u8]) -> bool {
    match (std::str::from_utf8(a), std::str::from_utf8(b)) {
        (Ok(a), Ok(b)) => a.to_lowercase() == b.to_lowercase(),
        _ => a.eq_ignore_ascii_case(b),
    }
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

fn file_name(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&b| b == b'/') {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

fn parent(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&b| b == b'/') {
        Some(i) => &path[..i],
        None => b"",
    }
}

/// `a.b.md` becomes `a.b`; a name with no dot, or only a leading dot, is kept.
fn strip_extension(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&b| b == b'.') {
        Some(0) | None => name,
        Some(i) => &name[..i],
    }
}

fn strip_extension_of_path(path: &[u8]) -> &[u8] {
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
        assert_eq!(strip_extension(b"a.b.md"), b"a.b");
        assert_eq!(strip_extension(b".hidden"), b".hidden");
        assert_eq!(strip_extension_of_path(b"x/y.md"), b"x/y");
        assert_eq!(strip_extension_of_path(b"x.d/y"), b"x.d/y");
        assert_eq!(file_name(b"x/y.md"), b"y.md");
        assert_eq!(parent(b"x/y.md"), b"x");
        assert_eq!(parent(b"y.md"), b"");
    }

    #[test]
    fn wikilink_text_never_matches_a_non_utf8_name() {
        let ff: &[u8] = b"a\xff.md";
        let mut by_name: BTreeMap<&[u8], Vec<&[u8]>> = BTreeMap::new();
        by_name.entry(file_name(ff)).or_default().push(ff);
        by_name.entry(strip_extension(ff)).or_default().push(ff);
        for text in ["a\u{FFFD}", "a\u{FFFD}.md", "a\\xff", "a\\xff.md"] {
            assert!(wiki_matches(text, &by_name, &[ff]).is_empty(), "{text}");
        }
        assert!(same_ignoring_case(b"A\xff.md", b"a\xff.md"));
        assert!(!same_ignoring_case(b"a\xfe.md", b"a\xff.md"));
    }
}
