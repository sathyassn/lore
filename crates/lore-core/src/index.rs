//! The Markdown index and the `lore-manifest/v2` of a collection, and the
//! read-only check whether they still fit the documents.
//!
//! Like the rest of `lore-core`, this module never writes files, opens
//! network connections or spawns processes.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io::{ErrorKind, Read as _};
use std::path::{Component, Path, PathBuf};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::date::Date;
use crate::documents::{analyze, Cause, Unread};
use crate::files::Successor;
use crate::folder::{
    cause, format_limit, read_bounded_into, Folder, NotOpened, ReadBounded, MAX_OUTPUT_BYTES,
};
use crate::links::file_name;
use crate::privacy::{is_markdown_path, show_names, show_native_path};
use crate::report::{one_line, redact_bytes, Level, Paths, Report, TreePath};
use crate::{is_special, InputError};

#[path = "index_form.rs"]
mod form;

pub use form::is_generated;
use form::{begins_as_generated, was_generated};

/// The manifest schema identifier.
pub const MANIFEST_SCHEMA: &str = "lore-manifest/v2";

/// Stands in the first line of every index, before the day.
const MARK: &str = "Made by lore index on ";
/// Stands before [`MARK`] when something could not be read.
const OMISSIONS: &str = "Index written with omissions. ";
const HEADING: &str = "# Index";
const TABLE_HEAD: &str = "| Type | Title | State or date | Links |";
const TABLE_RULE: &str = "| --- | --- | --- | --- |";
const REPLACED: &str = "Replaced";
const REPLACED_HEAD: &str = "| Title | Links | Replaced by |";
const REPLACED_RULE: &str = "| --- | --- | --- |";
const NOT_LABELLED: &str = "Not labelled yet";
const NOT_READ: &str = "Could not be read";
/// Stands in place of a name that the settings exclude.
const LEFT_OUT: &str = "left out by the settings";

/// Every text that [`cause_of`] gives.
const CAUSES: [&str; 4] = ["frontmatter", "cannot be opened", "too large", "not UTF-8"];

/// One document in the index and the manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexDoc {
    /// Tree-relative path, exact to the byte.
    pub path: TreePath,
    /// The word in `type`, which the settings may not know.
    pub doc_type: Option<String>,
    /// Whether it has no `type` and should have one.
    pub needs_labels: bool,
    /// Frontmatter `title`, else first H1 heading, else file stem.
    pub title: String,
    /// True when the document matches `entry_points`.
    pub entry_point: bool,
    /// Lowercase SHA-256 hex digest of the document's exact bytes.
    pub sha256: String,
    /// Top-level scalar frontmatter fields, sorted by key.
    pub frontmatter: BTreeMap<String, String>,
    /// The words in `tags`, in their order.
    pub tags: Vec<String>,
    /// The files that this note describes.
    pub files: Vec<TreePath>,
    /// How many files its label `resource` names that the settings exclude.
    pub files_left_out: usize,
    /// What has taken the place of this document.
    pub replaced_by: Option<Successor>,
    /// GitHub-style heading anchor slugs, sorted.
    pub headings: Vec<String>,
    /// Sorted, deduplicated tree-relative paths of in-scope docs this doc links to.
    pub links_out: Vec<TreePath>,
    /// Sorted, deduplicated tree-relative paths of in-scope docs that link here.
    pub links_in: Vec<TreePath>,
}

/// What the index and the manifest say about a collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    /// The day for the first line. The index counts as unchanged when nothing
    /// but this line differs.
    pub made_on: Date,
    /// The types in the order of `lore.yaml` with their numbers of documents,
    /// then those in use that `lore.yaml` does not name.
    pub type_counts: Vec<(String, usize)>,
    /// The documents that could be read, sorted by exact `TreePath` bytes.
    pub documents: Vec<IndexDoc>,
    /// The files that need a note and have none, sorted.
    pub without_note: Vec<TreePath>,
    /// What could not be read, sorted, each with the files that lie beside it
    /// under its name.
    pub not_read: Vec<(Unread, Vec<TreePath>)>,
    /// How many files have a note or need one.
    pub files: usize,
    /// How many faults `lore check` finds, without those that come and go
    /// with the day: an index must not grow old overnight.
    pub faults: usize,
    /// Total number of resolved internal document-to-document links.
    pub total_links: usize,
}

/// An index, and what the checks say about the same collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexOutcome {
    pub index: Index,
    pub report: Report,
}

/// Builds the index of the tree at `root`, and checks every document against
/// `config` as of `as_of`. Faults do not stop it; what could not be read is
/// named in the index.
///
/// The files in `outputs`, which this run writes inside `root`, are not
/// documents. Links to them are valid even if they do not exist yet.
pub fn build(
    root: &Path,
    config: &Config,
    as_of: Date,
    outputs: &HashSet<TreePath>,
) -> Result<IndexOutcome, InputError> {
    let analysis = analyze(root, config, as_of, outputs, true)?;
    let documents = analysis.indexed;
    let mut of_notes = analysis.files.of_notes;
    let mut without_note = analysis.files.without_note;
    // An index is no file that waits for a note, whatever `note_for` says.
    without_note.retain(|path| !is_markdown_path(path) && !outputs.contains(path));

    let mut files: HashSet<&TreePath> = of_notes.values().flatten().collect();
    files.extend(&without_note);
    let files = files.len();

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for name in documents.iter().filter_map(|doc| doc.doc_type.as_deref()) {
        *counts.entry(name).or_insert(0) += 1;
    }
    let mut type_counts: Vec<(String, usize)> = Vec::new();
    for rule in &config.types {
        let count = counts.remove(rule.name.as_str()).unwrap_or(0);
        type_counts.push((rule.name.clone(), count));
    }
    type_counts.extend(counts.into_iter().map(|(name, n)| (name.to_string(), n)));

    let faults = analysis.report.findings.iter();
    let faults = faults.filter(|f| f.level == Level::Fault && f.code != "future-date");
    Ok(IndexOutcome {
        index: Index {
            made_on: as_of,
            type_counts,
            without_note,
            not_read: analysis
                .unread
                .into_iter()
                .map(|unread| {
                    let files = of_notes.remove(&unread.path).unwrap_or_default();
                    (unread, files)
                })
                .collect(),
            files,
            faults: faults.count(),
            total_links: documents.iter().map(|d| d.links_out.len()).sum(),
            documents,
        },
        report: analysis.report,
    })
}

/// Where an index lies, so that its links can count from there. Both parts are
/// paths below the deepest folder that holds the index and the collection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// The folder of the index.
    folder: TreePath,
    /// The top of the collection; empty if the index lies inside it.
    collection: TreePath,
}

impl Place {
    /// The place of an index in `folder`, which need not exist yet. Nothing if
    /// that folder shares none with the collection, except the top of the
    /// disk: each link would have to hold the full path of the collection.
    pub fn of(canonical_root: &Path, folder: &Path) -> Option<Place> {
        let folder = resolve_location(folder)?;
        if let Ok(below) = folder.strip_prefix(canonical_root) {
            return Some(Place {
                folder: tree_path(below),
                collection: TreePath::default(),
            });
        }
        let shared = canonical_root
            .ancestors()
            .filter(|above| above.file_name().is_some())
            .find(|above| folder.starts_with(above))?;
        Some(Place {
            folder: tree_path(folder.strip_prefix(shared).ok()?),
            collection: tree_path(canonical_root.strip_prefix(shared).ok()?),
        })
    }

    /// The address of the file at the tree path `path`.
    fn link_to(&self, path: &TreePath) -> Vec<u8> {
        if self.collection.as_bytes().is_empty() {
            return relative_link(&self.folder, path);
        }
        let path = [self.collection.as_bytes(), path.as_bytes()].join(&b'/');
        relative_link(&self.folder, &TreePath::from_bytes(path))
    }
}

/// The relative `path` with `/` between its names.
fn tree_path(path: &Path) -> TreePath {
    let names = path.components().map(|c| c.as_os_str().as_encoded_bytes());
    TreePath::from_bytes(names.collect::<Vec<_>>().join(&b'/'))
}

impl Index {
    /// Renders the Markdown index with links that count from the top of the
    /// collection, for an index there or on standard output.
    pub fn to_markdown(&self) -> String {
        self.to_markdown_at(&Place::default())
    }

    /// Renders the Markdown index for a file at `place`.
    pub fn to_markdown_at(&self, place: &Place) -> String {
        let mut out = format!(
            "{}\n\n{HEADING}\n\n{}\n",
            first_line(
                self.made_on,
                self.documents.len(),
                self.files,
                !self.not_read.is_empty()
            ),
            counts_line(self.documents.len(), self.files, self.faults),
        );
        let labelled = self.documents.iter().filter(|doc| !doc.needs_labels);
        let (replaced, mut listed): (Vec<_>, Vec<_>) =
            labelled.partition(|doc| doc.replaced_by.is_some());
        let mut order: Vec<Option<&str>> = Vec::with_capacity(self.type_counts.len() + 1);
        order.extend(self.type_counts.iter().map(|(name, _)| Some(name.as_str())));
        order.push(None);
        let places: BTreeMap<Option<&str>, usize> = order.iter().copied().zip(0..).collect();
        // The documents of one type stay in the order of their paths.
        listed.sort_by_key(|doc| places.get(&doc.doc_type.as_deref()));

        if !listed.is_empty() {
            let _ = write!(out, "\n{TABLE_HEAD}\n{TABLE_RULE}\n");
        }
        for doc in listed {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                cell(doc.doc_type.as_deref().unwrap_or_default()),
                cell(&doc.title),
                cell(&state_of(doc)),
                links_of(place, doc)
            );
        }
        if !replaced.is_empty() {
            let title = heading(REPLACED, replaced.len());
            let _ = write!(out, "\n{title}\n\n{REPLACED_HEAD}\n{REPLACED_RULE}\n");
        }
        for doc in replaced {
            let successor = match &doc.replaced_by {
                Some(Successor::At(_, path)) => links(place, path, &[]),
                Some(Successor::Named(text)) => cell(text),
                Some(Successor::LeftOut) => LEFT_OUT.to_string(),
                None => continue,
            };
            let _ = writeln!(
                out,
                "| {} | {} | {successor} |",
                cell(&doc.title),
                links_of(place, doc)
            );
        }
        let not_labelled = self.not_labelled();
        if !not_labelled.is_empty() {
            let _ = write!(out, "\n{}\n\n", heading(NOT_LABELLED, not_labelled.len()));
        }
        for (path, doc) in not_labelled {
            let links = doc.map_or_else(|| links(place, path, &[]), |doc| links_of(place, doc));
            let _ = writeln!(out, "- {links}");
        }
        if !self.not_read.is_empty() {
            let _ = write!(out, "\n{}\n\n", heading(NOT_READ, self.not_read.len()));
        }
        for (unread, files) in &self.not_read {
            let _ = writeln!(
                out,
                "- {}: {}",
                links(place, &unread.path, files),
                cause_of(unread)
            );
        }
        out
    }

    /// The documents without labels and the files without a note, sorted by
    /// their paths.
    fn not_labelled(&self) -> Vec<(&TreePath, Option<&IndexDoc>)> {
        let documents = self.documents.iter().filter(|doc| doc.needs_labels);
        let documents = documents.map(|doc| (&doc.path, Some(doc)));
        let files = self.without_note.iter().map(|path| (path, None));
        let mut all: Vec<_> = documents.chain(files).collect();
        all.sort_by_key(|(path, _)| *path);
        all
    }

    /// How many files the manifest shows under the name of another one: `\xff`
    /// in a name may be these four signs or one byte that is not UTF-8.
    fn files_shown_alike(&self) -> usize {
        let of_documents = self.documents.iter().flat_map(|doc| &doc.files);
        let of_unread = self.not_read.iter().flat_map(|(_, files)| files);
        let all = of_documents.chain(of_unread).chain(&self.without_note);
        let shown: HashSet<_> = all.map(TreePath::display).collect();
        self.files.saturating_sub(shown.len())
    }

    /// Renders the canonical `lore-manifest/v2` JSON manifest: sorted keys,
    /// two-space indent and trailing newline.
    pub fn to_manifest_json(&self) -> String {
        let shown = |paths: &[TreePath]| -> Vec<String> {
            paths.iter().map(|p| p.display().into_owned()).collect()
        };
        let mut by_type = Map::new();
        for (name, count) in &self.type_counts {
            by_type.insert(name.clone(), json!(count));
        }
        let documents: Vec<Value> = self
            .documents
            .iter()
            .map(|doc| {
                let successor = doc.replaced_by.as_ref().map(|successor| match successor {
                    Successor::At(text, path) => json!({"label": text, "path": path.display()}),
                    Successor::Named(text) => json!({"label": text, "path": null}),
                    Successor::LeftOut => json!({"label": null, "path": null}),
                });
                json!({
                    "entry_point": doc.entry_point,
                    "files": shown(&doc.files),
                    "files_left_out": doc.files_left_out,
                    "frontmatter": doc.frontmatter,
                    "headings": doc.headings,
                    "links_in": shown(&doc.links_in),
                    "links_out": shown(&doc.links_out),
                    "path": doc.path.display(),
                    "replaced_by": successor,
                    "sha256": doc.sha256,
                    "tags": doc.tags,
                    "title": doc.title,
                    "type": doc.doc_type,
                })
            })
            .collect();
        let not_labelled: Vec<_> = self.not_labelled();
        let not_labelled: Vec<_> = not_labelled
            .iter()
            .map(|(path, _)| path.display())
            .collect();
        let not_read: Vec<Value> = self
            .not_read
            .iter()
            .map(|(unread, files)| {
                json!({
                    "cause": cause_words(unread.cause),
                    "files": shown(files),
                    "line": unread.line,
                    "path": unread.path.display(),
                })
            })
            .collect();
        print_json(&json!({
            "schema": MANIFEST_SCHEMA,
            "summary": {
                "by_type": by_type,
                "documents": self.documents.len(),
                "faults": self.faults,
                "faults_not_counted": LEFT_UNCOUNTED,
                "files": self.files,
                "files_shown_alike": self.files_shown_alike(),
                "links": self.total_links,
                "not_labelled": not_labelled.len(),
                "not_read": not_read.len(),
            },
            "documents": documents,
            "not_labelled": not_labelled,
            "not_read": not_read,
        }))
    }

    /// How many faults `lore check` finds, as the index says it.
    pub fn faults_line(&self) -> String {
        faults_line(self.faults)
    }

    /// Names everything that could not be read, or nothing if all was. A name
    /// with private data of a kind that is not in `off` stays hidden.
    pub fn omissions(&self, paths: Paths, off: &[String]) -> Option<String> {
        let named: Vec<String> = self
            .not_read
            .iter()
            .map(|(unread, _)| {
                let path = one_line(&show_names(paths, &unread.path, off, false));
                format!("{path} ({})", cause_of(unread))
            })
            .collect();
        (!named.is_empty()).then(|| format!("Could not be read: {}", named.join(", ")))
    }
}

/// `frontmatter, line 4`
fn cause_of(unread: &Unread) -> String {
    let words = cause_words(unread.cause);
    match unread.line {
        Some(line) => format!("{words}, line {line}"),
        None => words.to_string(),
    }
}

fn cause_words(cause: Cause) -> &'static str {
    match cause {
        Cause::Labels => CAUSES[0],
        Cause::Folder | Cause::File => CAUSES[1],
        Cause::TooLarge => CAUSES[2],
        Cause::NotUtf8 => CAUSES[3],
    }
}

/// `open, due 29 Dec 2026`, or the day of the document if it has no state and
/// no such day. It says nothing about today, so it stays true.
fn state_of(doc: &IndexDoc) -> String {
    let label = |name: &str| {
        let value = doc.frontmatter.get(name).map(|value| value.trim());
        value.filter(|value| !value.is_empty())
    };
    let mut parts: Vec<String> = Vec::new();
    parts.extend(label("progress").or(label("status")).map(str::to_string));
    for name in ["due", "ends"] {
        parts.extend(label(name).map(|day| format!("{name} {}", in_words(day))));
    }
    if parts.is_empty() {
        parts.extend(label("date").map(in_words));
    }
    parts.join(", ")
}

/// `31 Mar 2027` for `2027-03-31`. Another text stays as it is.
fn in_words(day: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    if Date::parse_iso(day).is_none() {
        return day.to_string();
    }
    let month = day[5..7].parse().unwrap_or(1);
    let (year, day) = (&day[..4], day[8..].trim_start_matches('0'));
    format!("{day} {} {year}", MONTHS[month - 1])
}

fn first_line(made_on: Date, documents: usize, files: usize, omissions: bool) -> String {
    format!(
        "<!-- {}{MARK}{made_on} from {} and {}. Do not edit. -->",
        if omissions { OMISSIONS } else { "" },
        number_of(documents, "document"),
        number_of(files, "file")
    )
}

/// Faults that stop `lore check` and that [`Index::faults`] leaves out: the
/// index does not search for the first, and the second depends on the day.
const LEFT_UNCOUNTED: [&str; 2] = ["private data", "a last_reviewed in the future"];

/// How many faults `lore check` finds, and which of them are not in the number.
fn faults_line(faults: usize) -> String {
    let [private, future] = LEFT_UNCOUNTED;
    let private = private.replacen('p', "P", 1);
    format!(
        "lore check finds {}. {private} and {future} are not counted.",
        number_of(faults, "fault")
    )
}

fn counts_line(documents: usize, files: usize, faults: usize) -> String {
    format!(
        "{} and {}. {}",
        number_of(documents, "document"),
        number_of(files, "file"),
        faults_line(faults)
    )
}

/// [`counts_line`] in the two ways in which Lore wrote it before. The second one
/// named private data only. Without a fault both say nothing about faults.
fn earlier_counts_lines(documents: usize, files: usize, faults: usize) -> [String; 2] {
    let (documents, files) = (number_of(documents, "document"), number_of(files, "file"));
    ["", ", private data not counted"].map(|end| match faults {
        0 => format!("{documents} and {files}."),
        _ => {
            let faults = number_of(faults, "fault");
            format!("{documents} and {files}. lore check finds {faults}{end}.")
        }
    })
}

fn heading(name: &str, count: usize) -> String {
    format!("## {name} ({count})")
}

/// [`links`] for a document, with the number of its files that the settings
/// leave out.
fn links_of(place: &Place, doc: &IndexDoc) -> String {
    let mut out = links(place, &doc.path, &doc.files);
    if doc.files_left_out > 0 {
        let _ = write!(out, ", {}", files_left_out(doc.files_left_out));
    }
    out
}

fn files_left_out(count: usize) -> String {
    format!("{} {LEFT_OUT}", number_of(count, "file"))
}

/// Links to the document or file at `path` and to its `files`, from an index
/// at `place`.
fn links(place: &Place, path: &TreePath, files: &[TreePath]) -> String {
    let all: Vec<String> = [path]
        .into_iter()
        .chain(files)
        .map(|path| {
            let url = encode_destination(&place.link_to(path));
            format!("[{}]({url})", name_of(path))
        })
        .collect();
    all.join(", ")
}

/// The name of the file at `path` as the text of a link.
fn name_of(path: &TreePath) -> String {
    let name = TreePath::from_bytes(file_name(path.as_bytes()).to_vec());
    let name = name.display();
    escape(&name)
}

/// `text` as a cell of a table, `-` if there is none.
fn cell(text: &str) -> String {
    match escape(text).trim() {
        "" => "-".to_string(),
        text => text.to_string(),
    }
}

/// `text` on one line, so that no sign in it begins a link, a cell or HTML.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, sign) in text.char_indices() {
        match sign {
            '\r' | '\n' => out.push(' '),
            sign => {
                if form::is_escaped(sign) || form::begins_entity(&text[at..]) {
                    out.push('\\');
                }
                out.push(sign);
            }
        }
    }
    out
}

/// Which generated artifact a target file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ArtifactKind {
    Markdown,
    Manifest,
}

impl ArtifactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ArtifactKind::Markdown => "markdown",
            ArtifactKind::Manifest => "manifest",
        }
    }

    /// Whether the output with the content `old`, which is Lore's own, need
    /// not be written, because `new` says the same: nothing but the first line
    /// of an index differs, which holds the day.
    pub fn says_the_same(self, old: &[u8], new: &str) -> bool {
        match self {
            ArtifactKind::Manifest => old == new.as_bytes(),
            ArtifactKind::Markdown => {
                let below = |text: &[u8]| text.iter().position(|b| *b == b'\n');
                let new = new.as_bytes();
                match (below(old), below(new)) {
                    (Some(a), Some(b)) => old[a..] == new[b..],
                    _ => false,
                }
            }
        }
    }
}

/// Whether an existing generated file fits the documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriftStatus {
    UpToDate,
    Missing,
    /// A file that Lore did not make, or that somebody changed by hand.
    Foreign,
    /// Made by an earlier version, or something about it says so little that
    /// no numbers can be given.
    Outdated,
    /// How many documents and how many files have another entry now.
    Stale {
        documents: usize,
        files: usize,
    },
}

/// Drift check result for one generated output file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriftItem {
    pub kind: ArtifactKind,
    pub target: PathBuf,
    pub status: DriftStatus,
}

/// Result of `lore index --check` across one or more generated output files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriftReport {
    pub items: Vec<DriftItem>,
}

impl DriftReport {
    pub fn is_up_to_date(&self) -> bool {
        self.items
            .iter()
            .all(|item| item.status == DriftStatus::UpToDate)
    }

    /// One line for each file. `names` are what messages call the files, in
    /// the order of the items.
    pub fn to_text(&self, names: &[&str]) -> String {
        let mut out = String::new();
        for (item, name) in self.items.iter().zip(names) {
            out.push_str(name);
            let _ = match item.status {
                DriftStatus::UpToDate => writeln!(out, " is up to date."),
                DriftStatus::Missing => writeln!(out, " is missing. Run lore index."),
                DriftStatus::Foreign => writeln!(
                    out,
                    " is not the index: Lore did not make it, or it was changed by hand."
                ),
                DriftStatus::Outdated => {
                    writeln!(out, " is out of date: an earlier version of Lore made it.")
                }
                DriftStatus::Stale { documents, files } => {
                    let mut changed = Vec::new();
                    if documents > 0 {
                        changed.push(number_of(documents, "document"));
                    }
                    if files > 0 {
                        changed.push(number_of(files, "file"));
                    }
                    match changed.join(" and ").as_str() {
                        "" => writeln!(out, " is out of date."),
                        changed => writeln!(out, " is out of date: {changed} changed."),
                    }
                }
            };
        }
        out
    }
}

/// Compares each `(kind, target_path, expected_content)` against disk without
/// writing anything.
pub fn check_drift(targets: &[(ArtifactKind, PathBuf, String)]) -> Result<DriftReport, InputError> {
    let mut items = Vec::with_capacity(targets.len());
    for (kind, target, expected) in targets {
        if is_symlink_path(target) {
            return Err(InputError(format!(
                "refusing symbolic link output {}",
                target.display()
            )));
        }
        if is_special(target) {
            return Err(InputError(format!(
                "output {} is not a regular file",
                target.display()
            )));
        }
        let status = match read_existing(target) {
            Ok(Existing::Nothing) => DriftStatus::Missing,
            Ok(Existing::Foreign { .. }) => DriftStatus::Foreign,
            Ok(Existing::Own(actual)) => status_of(*kind, &actual, expected),
            Ok(Existing::TooLarge { limit }) => {
                return Err(InputError(format!(
                    "cannot read output {}: larger than {}. Nothing written.",
                    target.display(),
                    format_limit(limit)
                )));
            }
            Err(e) => {
                return Err(InputError(format!(
                    "cannot read output {}: {}",
                    target.display(),
                    cause(e.kind())
                )));
            }
        };
        items.push(DriftItem {
            kind: *kind,
            target: target.clone(),
            status,
        });
    }
    Ok(DriftReport { items })
}

/// What is at the place of an output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Existing {
    Nothing,
    /// The content of a file that `lore index` made, or of an empty one, which
    /// holds nothing to lose and which an interrupted run may have left.
    Own(Vec<u8>),
    /// Any other regular file. `by_hand` says that Lore made it once and that
    /// somebody has changed it since.
    Foreign {
        by_hand: bool,
    },
    /// An existing file whose beginning looks generated (or is empty) and that
    /// exceeds the bounded output read limit.
    TooLarge {
        limit: u64,
    },
}

/// Reads the regular file at `target`, and only the beginning of one that
/// cannot be an index: such a file may be larger than the memory. A file whose
/// beginning looks generated is also bounded by [`MAX_OUTPUT_BYTES`].
pub fn read_existing(target: &Path) -> std::io::Result<Existing> {
    let mut file = match open_output(target) {
        Ok(file) => file,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(Existing::Nothing)
        }
        Err(e) => return Err(e),
    };
    let mut content = Vec::new();
    file.by_ref().take(64).read_to_end(&mut content)?;
    if !content.is_empty() && !begins_as_generated(&content) {
        return Ok(Existing::Foreign { by_hand: false });
    }
    match read_bounded_into(&file, &mut content, MAX_OUTPUT_BYTES) {
        Ok(()) => Ok(existing_of(content)),
        Err(ReadBounded::NotRegular) => Err(ErrorKind::InvalidInput.into()),
        Err(ReadBounded::TooLarge { limit, .. }) => Ok(Existing::TooLarge { limit }),
        Err(ReadBounded::Io(e)) => Err(e),
    }
}

/// What the regular file with `content` is to `lore index`.
pub fn existing_of(content: Vec<u8>) -> Existing {
    // As `read_existing` judges it: a file that does not begin as Lore's own
    // is somebody else's, even if a generated text follows later.
    let start = &content[..content.len().min(64)];
    if !content.is_empty() && !begins_as_generated(start) {
        return Existing::Foreign { by_hand: false };
    }
    if content.is_empty() || is_generated(&content) {
        Existing::Own(content)
    } else {
        let by_hand = was_generated(&content);
        Existing::Foreign { by_hand }
    }
}

/// Opens the regular file at `target` from the folder that it lies in. A link
/// that takes its place meanwhile is not followed.
fn open_output(target: &Path) -> std::io::Result<fs::File> {
    let name = target.file_name().ok_or(ErrorKind::InvalidInput)?;
    let folder = target.parent().filter(|f| !f.as_os_str().is_empty());
    let folder = fs::canonicalize(folder.unwrap_or(Path::new(".")))?;
    let file = Folder::open(&folder).and_then(|folder| folder.file(Path::new(name)));
    file.map_err(|e| match e {
        NotOpened::Unreadable(e) => e,
        NotOpened::NoFile | NotOpened::Exchanged => ErrorKind::InvalidInput.into(),
    })
}

/// How the output with the content `actual`, which is Lore's own, differs.
fn status_of(kind: ArtifactKind, actual: &[u8], expected: &str) -> DriftStatus {
    if kind.says_the_same(actual, expected) {
        return DriftStatus::UpToDate;
    }
    if actual.is_empty() {
        return DriftStatus::Stale {
            documents: 0,
            files: 0,
        };
    }
    let actual = String::from_utf8_lossy(actual);
    let changed = match kind {
        ArtifactKind::Markdown => form::changed_in_index(&actual, expected),
        ArtifactKind::Manifest => form::changed_in_manifest(&actual, expected),
    };
    match changed {
        Some((documents, files)) => DriftStatus::Stale { documents, files },
        None => DriftStatus::Outdated,
    }
}

fn print_json(value: &Value) -> String {
    let mut out = serde_json::to_string_pretty(value).expect("a JSON value always serializes");
    out.push('\n');
    out
}

/// Where a write to `target` lands: absolute, with symbolic links and `..`
/// resolved in the order the file system does, even if the last parts of
/// `target` do not exist yet.
pub fn resolve_location(target: &Path) -> Option<PathBuf> {
    let absolute = if target.is_absolute() {
        target.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(target)
    };
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(name) => {
                resolved.push(name);
                if let Ok(real) = fs::canonicalize(&resolved) {
                    resolved = real;
                }
            }
            other => resolved.push(other.as_os_str()),
        }
    }
    Some(resolved)
}

/// Resolves `target` relative to `canonical_root` when `target` lies inside
/// the tree, even if `target` (or its parent folders) does not exist yet.
pub fn tree_relative_path(canonical_root: &Path, target: &Path) -> Option<TreePath> {
    let resolved = resolve_location(target)?;
    let rel = resolved.strip_prefix(canonical_root).ok()?;
    if rel.as_os_str().is_empty() {
        return None;
    }
    Some(tree_path(rel))
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The name of an output as messages give it.
pub fn show_target(paths: Paths, target: &Path) -> String {
    match paths {
        Paths::Revealed => {
            let short = target.strip_prefix(".").unwrap_or(target);
            show_native_path(Paths::Revealed, short)
        }
        Paths::Redacted => redact_bytes(target.as_os_str().as_encoded_bytes()),
    }
}

/// `1 document`, `2 documents`
pub fn number_of(count: usize, thing: &str) -> String {
    format!("{count} {thing}{}", plural(count))
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

pub(crate) fn is_symlink_path(path: &Path) -> bool {
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        cleaned.push(component.as_os_str());
    }
    cleaned
        .symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_symlink())
}

/// The exact path from the tree folder `folder` to the document at `path`. A
/// first name with a colon gets `./`, or it would read as a URL scheme.
fn relative_link(folder: &TreePath, path: &TreePath) -> Vec<u8> {
    let from: Vec<&[u8]> = match folder.as_bytes() {
        b"" => Vec::new(),
        bytes => bytes.split(|&b| b == b'/').collect(),
    };
    let to: Vec<&[u8]> = path.as_bytes().split(|&b| b == b'/').collect();
    // A folder that could not be read may be one that `folder` lies in. Its
    // name stands in the link all the same.
    let same = from.iter().zip(&to[..to.len() - 1]);
    let shared = same.take_while(|(a, b)| a == b).count();
    let mut link = b"../".repeat(from.len() - shared);
    if link.is_empty() && to.get(shared).is_some_and(|name| name.contains(&b':')) {
        link.extend_from_slice(b"./");
    }
    link.extend(to[shared..].join(&b'/'));
    link
}

/// `path` as the address of a link. A `&` could begin a sign such as `&amp;`,
/// and a backtick could begin code that swallows the end of the link.
fn encode_destination(path: &[u8]) -> String {
    let mut out = String::with_capacity(path.len());
    for &byte in path {
        match byte {
            b' '
            | b'&'
            | b'`'
            | b'('
            | b')'
            | b'<'
            | b'>'
            | b'\\'
            | b'%'
            | b'#'
            | b'?'
            | b'|'
            | 0x00..=0x1F
            | 0x7F..=0xFF => {
                let _ = write!(out, "%{byte:02X}");
            }
            _ => out.push(char::from(byte)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn sample_doc(path: &str, doc_type: &str, title: &str) -> IndexDoc {
        let mut frontmatter = BTreeMap::new();
        frontmatter.insert("last_reviewed".into(), "2026-06-01".into());
        frontmatter.insert("owner".into(), "docs-team".into());
        frontmatter.insert("source".into(), "synthetic".into());
        frontmatter.insert("status".into(), "active".into());
        IndexDoc {
            path: TreePath::from(path),
            doc_type: Some(doc_type.into()),
            needs_labels: false,
            title: title.into(),
            entry_point: path == "README.md",
            sha256: sha256_hex(path.as_bytes()),
            frontmatter,
            tags: Vec::new(),
            files: Vec::new(),
            files_left_out: 0,
            replaced_by: None,
            headings: vec!["home".into()],
            links_out: Vec::new(),
            links_in: Vec::new(),
        }
    }

    /// The place of an index in the folder `folder` of the collection.
    pub(super) fn inside(folder: &str) -> Place {
        Place {
            folder: TreePath::from(folder),
            collection: TreePath::default(),
        }
    }

    /// The top of a disk is shared by everything on it.
    #[cfg(unix)]
    #[test]
    fn the_place_of_an_index_counts_from_the_deepest_shared_folder() {
        let root = Path::new("/no-such-top/papers/affairs");
        let place = |folder: &str| Place::of(root, Path::new(folder));
        let of = |folder: &str, collection: &str| {
            Some(Place {
                folder: TreePath::from(folder),
                collection: TreePath::from(collection),
            })
        };
        assert_eq!(place("/no-such-top/papers/affairs"), of("", ""));
        assert_eq!(place("/no-such-top/papers/affairs/a/b"), of("a/b", ""));
        assert_eq!(place("/no-such-top/papers"), of("", "affairs"));
        assert_eq!(place("/no-such-top/papers/aff"), of("aff", "affairs"));
        assert_eq!(place("/no-such-top/x/y"), of("x/y", "papers/affairs"));
        assert_eq!(place("/no-such-other/x"), None);
        assert_eq!(place("/"), None);
        let link = |folder: &str| place(folder).unwrap().link_to(&TreePath::from("a.md"));
        assert_eq!(link("/no-such-top/papers"), b"affairs/a.md");
        assert_eq!(link("/no-such-top/x/y"), b"../../papers/affairs/a.md");
        // A collection that is the whole disk holds every index.
        let all = Place::of(Path::new("/"), Path::new("/no-such-top/x"));
        assert_eq!(all, of("no-such-top/x", ""));
    }

    pub(super) fn index_of(documents: Vec<IndexDoc>) -> Index {
        let mut type_counts: Vec<(String, usize)> = Vec::new();
        for name in documents.iter().filter_map(|doc| doc.doc_type.as_ref()) {
            match type_counts.iter_mut().find(|(known, _)| known == name) {
                Some((_, count)) => *count += 1,
                None => type_counts.push((name.clone(), 1)),
            }
        }
        Index {
            made_on: Date::parse_iso("2026-06-30").unwrap(),
            type_counts,
            total_links: documents.iter().map(|doc| doc.links_out.len()).sum(),
            documents,
            without_note: Vec::new(),
            not_read: Vec::new(),
            files: 0,
            faults: 0,
        }
    }

    #[test]
    fn markdown_renders_empty_and_escaped_tables() {
        assert_eq!(
            index_of(Vec::new()).to_markdown(),
            "<!-- Made by lore index on 2026-06-30 from 0 documents and 0 files. Do not edit. \
             -->\n\n# Index\n\n0 documents and 0 files. lore check finds 0 faults. Private data \
             and a last_reviewed in the future are not counted.\n"
        );

        let mut doc = sample_doc("notes/a b(1)|2.md", "note", "A | [B] \\ <C>");
        doc.frontmatter.insert("status".into(), "a|b".into());
        let md = index_of(vec![doc]).to_markdown();
        assert!(md.contains("\n1 document and 0 files. "), "{md}");
        let row = "| note | A \\| \\[B\\] \\\\ \\<C> | a\\|b | \
                   [a b(1)\\|2.md](notes/a%20b%281%29%7C2.md) |\n";
        assert!(md.contains(row), "{md}");
    }

    #[test]
    fn the_state_or_the_day_of_a_document_stands_in_words() {
        let mut doc = sample_doc("a.md", "bill", "A");
        doc.frontmatter.clear();
        let mut state = |labels: &[(&str, &str)]| {
            let labels = labels.iter().map(|(k, v)| (k.to_string(), v.to_string()));
            doc.frontmatter = labels.collect();
            state_of(&doc)
        };
        let day = ("date", "2026-04-01");
        assert_eq!(state(&[]), "");
        assert_eq!(state(&[day]), "1 Apr 2026");
        assert_eq!(state(&[day, ("ends", "2027-03-31")]), "ends 31 Mar 2027");
        assert_eq!(
            state(&[day, ("progress", "open"), ("due", "2026-12-29")]),
            "open, due 29 Dec 2026"
        );
        assert_eq!(state(&[day, ("status", "stable")]), "stable");
        assert_eq!(state(&[("ends", "soon"), ("status", " ")]), "ends soon");
    }

    #[test]
    fn links_never_gain_a_scheme_and_keep_the_exact_name() {
        let mut odd = sample_doc("notes/odd.md", "note", "Odd");
        odd.path = TreePath::from_bytes(b"notes/a\xff.md".to_vec());
        let index = index_of(vec![
            sample_doc("notes/data:plan.md", "note", "Colon"),
            sample_doc("mail:to/x.md", "note", "Folder"),
            odd,
        ]);
        let links = |md: String| -> Vec<String> {
            md.lines()
                .filter_map(|line| line.split_once("]("))
                .map(|(_, rest)| rest.split_once(')').unwrap().0.to_string())
                .collect()
        };
        let inside = index.to_markdown_at(&inside("notes"));
        assert!(is_generated(inside.as_bytes()), "{inside}");
        assert_eq!(
            links(inside),
            ["./data:plan.md", "../mail:to/x.md", "a%FF.md"]
        );
        assert_eq!(
            links(index.to_markdown()),
            ["notes/data:plan.md", "./mail:to/x.md", "notes/a%FF.md"]
        );
        let outside = Place::of(Path::new("/p/docs"), Path::new("/p/site/public")).unwrap();
        assert_eq!(
            links(index.to_markdown_at(&outside)),
            [
                "../../docs/notes/data:plan.md",
                "../../docs/mail:to/x.md",
                "../../docs/notes/a%FF.md"
            ]
        );
    }

    #[test]
    fn an_index_outside_the_tree_reaches_the_root_from_its_folder() {
        let doc = TreePath::from("guide.md");
        let link = |root: &str, folder: &str| {
            let place = Place::of(Path::new(root), Path::new(folder))?;
            Some(String::from_utf8(place.link_to(&doc)).unwrap())
        };
        assert_eq!(
            link("/p/docs", "/p/site").as_deref(),
            Some("../docs/guide.md")
        );
        assert_eq!(
            link("/p", "/p/docs/a/b").as_deref(),
            Some("../../../guide.md")
        );
        assert_eq!(link("/p/docs", "/q/site"), None);
    }

    #[test]
    fn a_folder_that_was_not_read_is_named_also_from_below_it() {
        let mut index = index_of(Vec::new());
        let unread = Unread {
            path: TreePath::from("a/b"),
            line: None,
            cause: Cause::Folder,
            reason: String::new(),
        };
        index.not_read.push((unread, Vec::new()));
        for (folder, link) in [("", "a/b"), ("a/b", "../b"), ("a/b/c", "../../b")] {
            let md = index.to_markdown_at(&inside(folder));
            let line = format!("\n- [b]({link}): cannot be opened\n");
            assert!(md.ends_with(&line), "{md}");
            assert!(is_generated(md.as_bytes()), "{md}");
        }
    }

    #[test]
    fn manifest_json_is_canonical_and_sorted() {
        let mut readme = sample_doc("README.md", "doc", "Home");
        readme.links_out.push(TreePath::from("notes/plan.md"));
        let mut plan = sample_doc("notes/plan.md", "note", "Plan");
        plan.links_in.push(TreePath::from("README.md"));
        let raw = index_of(vec![readme, plan]).to_manifest_json();
        let parsed: Value = serde_json::from_str(&raw).expect("valid JSON");
        let mut reprinted = serde_json::to_string_pretty(&parsed).unwrap();
        reprinted.push('\n');
        assert_eq!(raw, reprinted);
        assert_eq!(parsed["schema"], MANIFEST_SCHEMA);
        assert_eq!(parsed["summary"]["documents"], 2);
        assert_eq!(parsed["summary"]["links"], 1);
        assert_eq!(parsed["summary"]["by_type"]["doc"], 1);
        assert_eq!(parsed["summary"]["by_type"]["note"], 1);
        assert_eq!(parsed["documents"][0]["path"], "README.md");
        assert_eq!(parsed["documents"][0]["entry_point"], true);
        assert_eq!(
            parsed["documents"][0]["links_out"],
            json!(["notes/plan.md"])
        );
        assert_eq!(parsed["documents"][1]["links_in"], json!(["README.md"]));
    }

    #[test]
    fn a_drift_report_says_what_is_wrong_with_each_file() {
        let changed = |documents, files| DriftStatus::Stale { documents, files };
        let item = |status| DriftItem {
            kind: ArtifactKind::Markdown,
            target: PathBuf::from("/out/index.md"),
            status,
        };
        let statuses = [changed(2, 1), DriftStatus::Missing, changed(0, 0)];
        let report = DriftReport {
            items: statuses.map(item).into(),
        };
        assert!(!report.is_up_to_date());
        assert_eq!(
            report.to_text(&["a", "b", "c"]),
            "a is out of date: 2 documents and 1 file changed.\n\
             b is missing. Run lore index.\n\
             c is out of date.\n"
        );
    }

    #[test]
    fn an_output_is_shown_with_its_name_unless_it_is_to_be_hidden() {
        let shown = show_target(Paths::Revealed, Path::new("./out/index.md"));
        assert_eq!(shown, "out/index.md");
        let hidden = show_target(Paths::Redacted, Path::new("/out/index.md"));
        assert!(hidden.starts_with("path#"), "{hidden}");
    }

    #[test]
    fn show_target_hides_home_user_name_when_paths_revealed() {
        for raw in [
            "/Users/loretestuser/notes/index.md",
            "/home/loretestuser/notes/index.md",
        ] {
            let shown = show_target(Paths::Revealed, Path::new(raw));
            assert!(!shown.contains("loretestuser"), "{raw} -> {shown}");
            assert!(shown.contains("[hidden]"), "{raw} -> {shown}");
        }
    }

    #[test]
    fn only_the_first_line_of_an_index_may_differ() {
        let mut index = index_of(vec![sample_doc("a.md", "doc", "A")]);
        let old = index.to_markdown();
        index.made_on = Date::parse_iso("2026-07-01").unwrap();
        let new = index.to_markdown();
        assert_ne!(old, new);
        let same = |old: &str, new: &str| ArtifactKind::Markdown.says_the_same(old.as_bytes(), new);
        assert!(same(&old, &new));
        index.documents[0].title = "B".into();
        assert!(!same(&old, &index.to_markdown()));
        assert_eq!(
            status_of(ArtifactKind::Markdown, old.as_bytes(), &index.to_markdown()),
            DriftStatus::Stale {
                documents: 1,
                files: 0
            }
        );
    }

    #[test]
    fn encoding_preserves_slashes_and_escapes_link_chars() {
        assert_eq!(
            encode_destination(b"docs/my guide (v1).md"),
            "docs/my%20guide%20%28v1%29.md"
        );
        assert_eq!(
            encode_destination("docs/café.md".as_bytes()),
            "docs/caf%C3%A9.md"
        );
        assert_eq!(
            encode_destination("docs/日本語.md".as_bytes()),
            "docs/%E6%97%A5%E6%9C%AC%E8%AA%9E.md"
        );
        assert_eq!(cell(""), "-");
        assert_eq!(cell("  "), "-");
        assert_eq!(cell("a|b\nc"), "a\\|b c");
    }

    #[test]
    fn markdown_renders_non_ascii_paths_without_mojibake() {
        let doc = sample_doc("docs/café.md", "doc", "Café Guide");
        let md = index_of(vec![doc]).to_markdown();
        let row = "| doc | Café Guide | active | [café.md](docs/caf%C3%A9.md) |";
        assert!(md.contains(row), "{md}");
        assert!(!md.contains("cafÃ©"), "mojibake found in output: {md}");
    }
}
