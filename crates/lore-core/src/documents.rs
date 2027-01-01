//! Finds a collection, reads its documents and runs the checks over all of
//! them.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{Config, SuccessorForm, Switch, TypeRule, CONFIG_FILE, OLD_CONFIG_FILE};
use crate::date::Date;
use crate::files::{self, Files, Follow, InInbox, Successor};
use crate::find::{lost_successors, Lost};
use crate::folder::{cause, format_limit, read_bounded, NotOpened, ReadBounded};
use crate::frontmatter::{self, Field, FieldValue, Fields, Malformed, Split};
use crate::index::{self, IndexDoc};
use crate::labels::{check_labels, check_names, check_type, has_value};
use crate::links::{
    check_links, file_name, ids_of, label_with_id, strip_extension, Between, Resolver,
};
use crate::markdown::{self, Body};
use crate::privacy::{self, is_markdown_path, show_native_path, PrivacyOptions};
use crate::report::{Check, Fact, Finding, Paths, Report, TreePath};
use crate::style::{check_style, Styled};
use crate::words::name_letters;
use crate::{unfinished, walk, InputError};

/// The documents of a collection, and what Lore could not read of it.
#[derive(Debug, Default)]
pub struct Collection {
    /// Every document that could be read, sorted by its path. One without
    /// labels is among them, with no `doc_type`.
    pub documents: Vec<Document>,
    /// What could not be read, sorted by its path. An answer from this
    /// collection has to name it, because it may be missing something.
    pub unread: Vec<Unread>,
    /// How many documents have no labels or no `type`, apart from the pages
    /// that need none.
    pub unlabelled: usize,
    /// Symbolic links that leave the collection. They are not followed.
    pub outside: Vec<TreePath>,
    /// The files of each note that has any.
    pub notes: BTreeMap<TreePath, Vec<TreePath>>,
    /// The files that need a note and have none, also those in the inbox.
    /// `unlabelled` does not count them.
    pub without_note: Vec<TreePath>,
    /// The papers in the inbox. Those without labels are counted in
    /// `unlabelled` or stand in `without_note` too.
    pub in_inbox: Vec<InInbox>,
    /// The files that need no note because a document shows them as a picture,
    /// each with the first such document.
    pub pictures: Vec<(TreePath, TreePath)>,
    /// By the document that has them, the paths of successors that lead to no
    /// file, as the label gives them.
    pub(crate) lost: BTreeMap<TreePath, Vec<(String, Lost)>>,
}

impl Collection {
    /// The documents of the type `doc_type` with this `id`. There should be one.
    pub(crate) fn with_id(&self, doc_type: &str, id: &str) -> Vec<&Document> {
        let has_id = |doc: &&Document| {
            doc.doc_type.as_deref() == Some(doc_type) && id_of(&doc.labels) == Some(id)
        };
        self.documents.iter().filter(has_id).collect()
    }

    /// How many files no question by label can find: documents without labels,
    /// and other files that need a note and have none.
    pub(crate) fn not_labelled(&self) -> usize {
        let files = self.without_note.iter();
        self.unlabelled + files.filter(|path| !is_markdown_path(path)).count()
    }
}

/// One document of a collection.
#[derive(Clone, Debug)]
pub struct Document {
    pub path: TreePath,
    /// The word in `type`, which the settings may not know, or the type that
    /// its folder gives.
    pub doc_type: Option<String>,
    /// The label `title`, or else the first heading, or else the name of the
    /// file.
    pub title: String,
    /// The labels in their order, each with its line. Their forms stand in
    /// the settings.
    pub labels: Fields,
    pub body: Body,
    /// The text below the labels.
    pub text: String,
    /// The line of the file on which `text` begins.
    pub first_line: usize,
}

impl Document {
    pub fn label(&self, name: &str) -> Option<&Field> {
        self.labels.fields.iter().find(|field| field.key == name)
    }

    /// The files that this note describes, as its label `resource` names them.
    pub fn files(&self) -> Vec<&str> {
        let Some(field) = self.label("resource") else {
            return Vec::new();
        };
        match (&field.value, &field.items) {
            (FieldValue::Scalar(file), _) => vec![file.trim()],
            (_, Some(items)) => items.iter().map(|item| item.text.trim()).collect(),
            _ => Vec::new(),
        }
        .into_iter()
        .filter(|file| !file.is_empty())
        .collect()
    }
}

/// A file or folder that could not be read, or a document whose labels could
/// not.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unread {
    pub path: TreePath,
    /// The line of the file, when one line is to blame.
    pub line: Option<usize>,
    pub cause: Cause,
    /// What is wrong and what to do next.
    pub reason: String,
}

/// Why something was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    Folder,
    File,
    TooLarge,
    NotUtf8,
    /// The file could be read, but not the labels at its top.
    Labels,
}

impl Cause {
    /// The cause as a JSON report names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Cause::Folder => "unreadable-directory",
            Cause::File => "unreadable-file",
            Cause::TooLarge => "file-too-large",
            Cause::NotUtf8 => "not-utf8",
            Cause::Labels => "broken-labels",
        }
    }
}

/// The folder of the collection that `start`, a file or a folder, lies in:
/// the nearest one upwards that holds `lore.yaml`. A folder with only the
/// settings file of earlier versions is an error. The search ends at the home
/// folder, or at the top of the disk when `start` lies outside it.
/// [`Config::load_from_collection`] reads the settings of the folder.
/// Paths in errors hide home user names in the same way across all commands.
pub fn find_collection(start: &Path) -> Result<PathBuf, InputError> {
    find_collection_shown(start, Paths::Revealed)
}

/// [`find_collection`], formatting paths in errors according to `paths`.
pub fn find_collection_shown(start: &Path, paths: Paths) -> Result<PathBuf, InputError> {
    find_collection_below_shown(start, std::env::home_dir().as_deref(), paths)
}

/// [`find_collection`], with `home` as the home folder.
pub fn find_collection_below(start: &Path, home: Option<&Path>) -> Result<PathBuf, InputError> {
    find_collection_below_shown(start, home, Paths::Revealed)
}

/// [`find_collection_below`], formatting paths in errors according to `paths`.
pub fn find_collection_below_shown(
    start: &Path,
    home: Option<&Path>,
    paths: Paths,
) -> Result<PathBuf, InputError> {
    let show = |path: &Path| show_native_path(paths, path);
    let start = fs::canonicalize(start)
        .map_err(|e| InputError(format!("cannot open {}: {}", show(start), cause(e.kind()))))?;
    let start = if start.is_dir() {
        start.as_path()
    } else {
        start.parent().unwrap_or(&start)
    };
    let home = home.and_then(|home| fs::canonicalize(home).ok());
    let disk = disk_of(start);
    for folder in start.ancestors() {
        if disk_of(folder) != disk {
            break;
        }
        refuse_old_settings(folder, &show(folder))?;
        if holds(folder, CONFIG_FILE) {
            return Ok(folder.to_path_buf());
        }
        if home.as_deref() == Some(folder) {
            break;
        }
    }
    Err(InputError(format!(
        "no {CONFIG_FILE} in {} or a folder above it. Make this folder a collection with: lore \
         init",
        show(start)
    )))
}

/// Refuses `folder`, which errors call `shown`, if the settings file of
/// earlier versions lies in it. For a command that looks nowhere else.
pub fn refuse_old_settings(folder: &Path, shown: &str) -> Result<(), InputError> {
    match (holds(folder, CONFIG_FILE), holds(folder, OLD_CONFIG_FILE)) {
        (_, false) => Ok(()),
        (true, true) => Err(two_settings_files()),
        (false, true) => Err(only_old_settings(shown)),
    }
}

fn two_settings_files() -> InputError {
    InputError(format!(
        "Two settings files: {CONFIG_FILE} and {OLD_CONFIG_FILE}. Lore reads {CONFIG_FILE}. \
         Remove {OLD_CONFIG_FILE}."
    ))
}

fn only_old_settings(folder: &str) -> InputError {
    InputError(format!(
        "{folder} holds only {OLD_CONFIG_FILE}. {OLD_CONFIG_FILE} is not read any more. Write \
         the settings into {CONFIG_FILE}, then remove {OLD_CONFIG_FILE}."
    ))
}

/// Whether a file `name`, or a link of this name, lies in `folder`.
fn holds(folder: &Path, name: &str) -> bool {
    let file = folder.join(name);
    file.symlink_metadata().is_ok_and(|meta| !meta.is_dir())
}

#[cfg(unix)]
fn disk_of(folder: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(folder).ok().map(|meta| meta.dev())
}

/// Elsewhere the folders above a path never leave its disk.
#[cfg(not(unix))]
fn disk_of(_folder: &Path) -> Option<u64> {
    None
}

/// The full path of the folder at `root`.
fn open(root: &Path) -> Result<PathBuf, InputError> {
    let root = fs::canonicalize(root).map_err(|e| {
        InputError(format!(
            "cannot open tree {}: {}",
            privacy::show_native_path(Paths::Revealed, root),
            cause(e.kind())
        ))
    })?;
    if !root.is_dir() {
        return Err(InputError(format!(
            "{} is not a directory",
            privacy::show_native_path(Paths::Revealed, &root)
        )));
    }
    Ok(root)
}

/// The folders that the walk could not read and the settings do not exclude.
fn unread_folders(tree: &walk::Tree, settings: &Config) -> Vec<Unread> {
    let folders = tree.unreadable.iter();
    folders
        .filter(|(folder, _)| !settings.is_excluded(&folder.display()))
        .map(|(folder, reason)| Unread {
            path: folder.clone(),
            line: None,
            cause: Cause::Folder,
            reason: format!(
                "the folder cannot be read ({reason}). Allow reading it, or exclude it."
            ),
        })
        .collect()
}

/// Reads every Markdown file below `root` that `settings` do not exclude. An
/// index that Lore wrote is not a document.
pub fn read(root: &Path, settings: &Config) -> Result<Collection, InputError> {
    let root = open(root)?;
    let tree = walk::walk(&root);
    let mut out = Collection {
        unread: unread_folders(&tree, settings),
        ..Collection::default()
    };
    for link in &tree.symlinks {
        if settings.is_excluded(&link.display()) {
            continue;
        }
        let real = native(link).and_then(|link| fs::canonicalize(root.join(link)).ok());
        if real.is_some_and(|real| !real.starts_with(&root)) {
            out.outside.push(link.clone());
        }
    }
    // The native folder of each document.
    let mut folders = Vec::new();
    // Most collections never ask for this.
    let names = OnceCell::new();
    let is_known = |path: &TreePath| {
        let of_all = || {
            let files = tree.files.iter();
            files.map(|f| name_letters(&f.path.display())).collect()
        };
        let names: &HashSet<Vec<char>> = names.get_or_init(of_all);
        names.contains(&name_letters(&path.display()))
    };
    for file in &tree.files {
        let shown = file.path.display();
        if !is_markdown_path(&file.path) || settings.is_excluded(&shown) {
            continue;
        }
        let needs_labels = !settings.is_without_labels(&shown);
        let page = match read_page(&tree, file, settings, false) {
            Ok(None) => continue,
            Ok(Some(page)) if page.faults.is_empty() => page,
            Ok(Some(mut page)) => {
                let fault = page.faults.swap_remove(0);
                out.unread.push(fault.of(file.path.clone()));
                continue;
            }
            Err(failure) => {
                out.unread.push(failure.of(file.path.clone()));
                continue;
            }
        };
        let document = page.into_document(file.path.clone(), settings);
        let lost = lost_successors(&root, settings, &document, is_known);
        if !lost.is_empty() {
            out.lost.insert(file.path.clone(), lost);
        }
        let has_type = document.doc_type.is_some() || has_value(document.label("type"));
        if needs_labels && !has_type {
            out.unlabelled += 1;
        }
        out.documents.push(document);
        folders.push(file.full.parent().unwrap_or(&root));
    }
    out.unread.sort();
    let pages = out.documents.iter().zip(folders);
    let pages: Vec<files::Page> = pages
        .map(|(document, folder)| files::Page {
            path: &document.path,
            folder,
            labels: &document.labels,
            body: Some(&document.body),
        })
        .collect();
    let candidates: Vec<&walk::File> = tree
        .files
        .iter()
        .filter(|file| !settings.is_excluded(&file.path.display()))
        .collect();
    let mut resolver = Resolver {
        root: &root,
        cache: HashMap::new(),
        known: tree
            .files
            .iter()
            .map(|file| &file.path)
            .chain(&tree.dirs)
            .map(TreePath::as_bytes)
            .collect(),
        outputs: HashSet::new(),
        folders: tree.dirs.iter().map(TreePath::as_bytes).collect(),
        symlinks: &tree.symlinks,
    };
    let Files {
        of_notes,
        without_note,
        in_inbox,
        pictures,
        ..
    } = files::sort(settings, &tree, &candidates, &pages, &mut resolver);
    out.notes = of_notes;
    out.without_note = without_note;
    out.in_inbox = in_inbox;
    out.pictures = pictures;
    Ok(out)
}

/// The path as the file system takes it.
#[cfg(unix)]
pub(crate) fn native(path: &TreePath) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    Some(std::ffi::OsStr::from_bytes(path.as_bytes()).into())
}

#[cfg(not(unix))]
pub(crate) fn native(path: &TreePath) -> Option<PathBuf> {
    std::str::from_utf8(path.as_bytes()).ok().map(PathBuf::from)
}

/// Why something was not read.
#[derive(Debug)]
struct Failure {
    cause: Cause,
    line: Option<usize>,
    reason: String,
}

impl Failure {
    fn new(cause: Cause, line: Option<usize>, reason: impl Into<String>) -> Failure {
        Failure {
            cause,
            line,
            reason: reason.into(),
        }
    }

    fn of(self, path: TreePath) -> Unread {
        Unread {
            path,
            line: self.line,
            cause: self.cause,
            reason: self.reason,
        }
    }
}

/// A Markdown file as it was read.
struct Page {
    /// The labels, or none if they cannot be read.
    labels: Fields,
    /// What is wrong with the block of labels, in the order of its lines.
    faults: Vec<Failure>,
    body: Body,
    /// The text below the labels.
    text: String,
    first_line: usize,
    /// The digest of the whole file, if it was asked for.
    sha256: Option<String>,
}

impl Page {
    fn into_document(self, path: TreePath, settings: &Config) -> Document {
        let title = one_value(&self.labels, "title").map(str::to_string);
        let first_heading = || {
            let mut texts = self.body.headings.iter().map(|heading| heading.text.trim());
            texts.find(|text| !text.is_empty()).map(str::to_string)
        };
        Document {
            doc_type: type_of(&path, &self.labels, settings).map(str::to_string),
            title: title
                .or_else(first_heading)
                .unwrap_or_else(|| name_of_file(&path)),
            path,
            labels: self.labels,
            body: self.body,
            text: self.text,
            first_line: self.first_line,
        }
    }
}

/// Reads the Markdown body of one walked file through the collection's guarded
/// reader. Returns `None` if the file was exchanged, is unreadable, is not
/// valid UTF-8, exceeds `max_file_bytes`, or is a generated index.
pub(crate) fn read_body(
    tree: &walk::Tree,
    file: &walk::File,
    settings: &Config,
) -> Option<markdown::Body> {
    read_page(tree, file, settings, false)
        .ok()
        .flatten()
        .map(|page| page.body)
}

/// Reads one Markdown file, or nothing if it is an index that Lore wrote. A
/// page that carries no labels is text from its first line, even if that is a
/// dividing line. A file that was exchanged since the walk, for a link too, is
/// not read.
fn read_page(
    tree: &walk::Tree,
    file: &walk::File,
    settings: &Config,
    with_digest: bool,
) -> Result<Option<Page>, Failure> {
    let max_bytes = settings.max_file_bytes;
    let unreadable = |e: std::io::Error| {
        let reason = format!(
            "the file cannot be read ({}). Allow reading it, or exclude it.",
            cause(e.kind())
        );
        Failure::new(Cause::File, None, reason)
    };
    let changed = || {
        let reason = "it changed while it was read. Run again.";
        Failure::new(Cause::File, None, reason)
    };
    // From here on only the open file counts, whatever takes its place.
    let open = tree.open(file).map_err(|e| match e {
        NotOpened::Unreadable(e) => unreadable(e),
        // The walk saw a regular file.
        NotOpened::NoFile | NotOpened::Exchanged => changed(),
    })?;
    let bytes = read_bounded(&open, max_bytes).map_err(|e| match e {
        ReadBounded::NotRegular => changed(),
        ReadBounded::TooLarge { limit, .. } => {
            let reason = format!(
                "larger than {}, not read. Raise max_file_bytes or exclude it.",
                format_limit(limit)
            );
            Failure::new(Cause::TooLarge, None, reason)
        }
        ReadBounded::Io(e) => unreadable(e),
    })?;
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let reason = "not UTF-8. Save it as UTF-8.";
        return Err(Failure::new(Cause::NotUtf8, None, reason));
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut faults = Vec::new();
    let split = if settings.is_without_labels(&file.path.display()) {
        Split::Missing
    } else {
        frontmatter::split(text)
    };
    let (labels, text, first_line) = match split {
        Split::Missing if index::is_generated(&bytes) => return Ok(None),
        Split::Missing => (Fields::default(), text, 1),
        Split::Unterminated => {
            faults.push(broken_labels(text, None));
            (Fields::default(), text, 1)
        }
        Split::Block {
            yaml,
            body_offset,
            body_line,
        } => {
            let labels = frontmatter::parse(yaml).unwrap_or_else(|malformed| {
                faults.push(broken_labels(text, Some(malformed)));
                Fields::default()
            });
            (labels, &text[body_offset..], body_line)
        }
    };
    for double in &labels.duplicates {
        let first = labels.fields.iter().find(|field| field.key == double.key);
        let reason = format!(
            "{} stands twice (lines {} and {}). Remove one.",
            double.key,
            first.map_or(double.line, |field| field.line),
            double.line
        );
        faults.push(Failure::new(Cause::Labels, Some(double.line), reason));
    }
    Ok(Some(Page {
        labels,
        faults,
        // `text` is the end of the file, so what stands before it is the rest.
        body: markdown::parse_at(text, first_line, bytes.len() - text.len()),
        text: text.to_string(),
        first_line,
        sha256: with_digest.then(|| index::sha256_hex(&bytes)),
    }))
}

/// Says why the block at the top of `text` cannot be read: `malformed`, or
/// that it has no end.
fn broken_labels(text: &str, malformed: Option<Malformed>) -> Failure {
    // Whoever begins a text with a dividing line did not mean labels.
    // Labels may stand below comments, which begin with #.
    let first = text
        .lines()
        .skip(1)
        .find(|line| !line.trim().is_empty() && !line.starts_with('#'));
    let looks_like_label = first.is_some_and(|line| {
        line.split_once(':')
            .is_some_and(|(name, _)| !name.is_empty() && !name.contains(char::is_whitespace))
    });
    let (line, reason) = match malformed {
        _ if !looks_like_label => (
            Some(1),
            "A line --- at the very top begins the labels. Put an empty line before it."
                .to_string(),
        ),
        None => (
            Some(1),
            "the labels have no end. Put a line --- below the last one.".to_string(),
        ),
        Some(malformed) => (
            malformed.line,
            format!(
                "the frontmatter cannot be read ({}). Repair the line, then run again.",
                malformed.reason
            ),
        ),
    };
    Failure::new(Cause::Labels, line, reason)
}

/// The name of the file at `path` without its ending.
fn name_of_file(path: &TreePath) -> String {
    let stem = strip_extension(file_name(path.as_bytes()));
    TreePath::from_bytes(stem.to_vec()).display().into_owned()
}

pub(crate) struct Doc<'a> {
    pub path: &'a TreePath,
    /// The native path the document was read from.
    pub full: &'a Path,
    /// Nothing if the file could not be read.
    pub body: Option<Body>,
    sha256: Option<String>,
    /// The labels, each with its line; empty when there are none or they
    /// cannot be read.
    pub labels: Fields,
    /// What the settings say about its type, if they know it.
    pub rule: Option<&'a TypeRule>,
    /// Whether another program writes and checks it.
    pub is_record: bool,
}

impl<'a> Doc<'a> {
    /// A document of which only the labels matter.
    pub fn with_labels(
        path: &'a TreePath,
        full: &'a Path,
        labels: Fields,
        config: &'a Config,
    ) -> Doc<'a> {
        let rule = type_of(path, &labels, config).and_then(|name| config.type_rule(name));
        Doc {
            path,
            full,
            body: None,
            sha256: None,
            labels,
            rule,
            is_record: is_record(path, config),
        }
    }
}

/// Whether another program writes and checks the document at `path`.
fn is_record(path: &TreePath, config: &Config) -> bool {
    let shown = path.display();
    config.owner_of(&shown).is_some() && !config.is_without_labels(&shown)
}

pub(crate) struct Analysis {
    pub report: Report,
    /// The documents that could be read, for `lore index` alone.
    pub indexed: Vec<IndexDoc>,
    pub files: Files,
    /// What `lore index` has to name: what could not be read, and the
    /// documents whose labels could not. [`read`] names the same.
    pub unread: Vec<Unread>,
}

/// Checks the collection at `root`, as of `as_of`, and searches it for private
/// data as `lore privacy` does.
pub fn check(root: &Path, config: &Config, as_of: Date) -> Result<Report, InputError> {
    let root = open(root)?;
    let mut report = analyze(&root, config, as_of, &HashSet::new(), false)?.report;
    let (private, seen) =
        privacy::scan_with_files(&root, Some(config), &PrivacyOptions::default())?;
    name_unsearched(&mut report, private.not_read, &seen);
    let faults = private.findings.into_iter().map(|found| {
        let sentence = found.sentence(Some(&config.shown));
        Finding::new(Check::Privacy, found.code, found.path)
            .at(found.line)
            .say(sentence)
    });
    report.findings.extend(faults);
    report.findings.sort();
    Ok(report)
}

/// Names in `report` what the search for private data could not read, and each
/// document that it did not come upon among the files `seen`. A document may
/// change after its labels and links were read, and one that was not searched
/// must not pass as clean.
fn name_unsearched(report: &mut Report, not_read: Vec<Unread>, seen: &HashSet<TreePath>) {
    let gone = report.documents.iter().filter(|path| !seen.contains(path));
    let gone = gone.map(|path| Unread {
        path: path.clone(),
        line: None,
        cause: Cause::File,
        reason: privacy::CHANGED.to_string(),
    });
    let mut named: HashSet<TreePath> = report.not_read.iter().map(|u| u.path.clone()).collect();
    let new: Vec<Unread> = not_read
        .into_iter()
        .chain(gone)
        .filter(|unread| named.insert(unread.path.clone()))
        .collect();
    report.not_read.extend(new);
    report.not_read.sort();
}

pub(crate) fn analyze(
    root: &Path,
    config: &Config,
    as_of: Date,
    outputs: &HashSet<TreePath>,
    collect_index: bool,
) -> Result<Analysis, InputError> {
    let root = open(root)?;
    let tree = walk::walk(&root);
    let mut not_read = unread_folders(&tree, config);
    let mut not_labelled = Vec::new();
    let mut findings = Vec::new();
    findings.extend(unfinished::finding(&root));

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
    let folders = tree
        .dirs
        .iter()
        .filter(|p| !config.is_excluded(&p.display()));
    check_names(
        candidates.iter().map(|f| &f.path).chain(folders),
        &mut findings,
    );

    let mut broken_labels = Vec::new();
    let mut records = Vec::new();
    let mut docs: Vec<Doc> = Vec::new();
    for file in &candidates {
        if outputs.contains(&file.path) || !is_markdown_path(&file.path) {
            continue;
        }
        let with_labels = |labels| Doc::with_labels(&file.path, &file.full, labels, config);
        let doc = match read_page(&tree, file, config, collect_index) {
            Ok(None) => continue,
            Ok(Some(mut page)) => {
                // The labels and the style of a record are for its own program
                // to check. Lore only needs to know its type.
                if is_record(&file.path, config) {
                    records.push(file.path.clone());
                    check_type(&file.path, &page.labels, config, &mut findings);
                } else {
                    if !check_page(&file.path, &page, config, as_of, &mut findings) {
                        not_labelled.push(file.path.clone());
                    }
                    check_page_style(&file.path, &page, config, &mut findings);
                }
                if !page.faults.is_empty() {
                    let fault = page.faults.swap_remove(0);
                    broken_labels.push(fault.of(file.path.clone()));
                }
                Doc {
                    body: Some(page.body),
                    sha256: page.sha256,
                    ..with_labels(page.labels)
                }
            }
            Err(failure) => {
                not_read.push(failure.of(file.path.clone()));
                with_labels(Fields::default())
            }
        };
        docs.push(doc);
    }
    not_read.sort();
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
        symlinks: &tree.symlinks,
    };
    let Between {
        inbound,
        cited_in_code,
        links_out,
        links_in,
        in_circle,
    } = check_links(
        config,
        &docs,
        &doc_index,
        &mut resolver,
        &candidate_paths,
        collect_index,
        &mut findings,
    );
    let pages: Vec<files::Page> = docs
        .iter()
        .map(|doc| files::Page {
            path: doc.path,
            folder: doc.full.parent().unwrap_or(&root),
            labels: &doc.labels,
            body: doc.body.as_ref(),
        })
        .collect();
    let sorted = files::sort(config, &tree, &candidates, &pages, &mut resolver);
    files::check(&sorted, config, as_of, &mut findings);

    let named = names_in_labels(&docs);
    for (index, (doc, inbound)) in docs.iter().zip(&inbound).enumerate() {
        let shown = doc.path.display();
        if *inbound || config.is_entry_point(&shown) || config.is_without_labels(&shown) {
            continue;
        }
        let id = id_of(&doc.labels);
        if id.is_some_and(|id| is_named_by_others(&named, id, index)) {
            continue;
        }
        let doc_type = type_of(doc.path, &doc.labels, config);
        let rule = doc_type.and_then(|name| config.type_rule(name));
        // The decisions of CodeFlow name each other by the id, not by a link.
        let is_decision_of_codeflow = config.set.as_deref() == Some("codeflow")
            && rule.is_some_and(|rule| {
                rule.name == "decision" && rule.successor.form == SuccessorForm::Id
            });
        if doc.is_record || is_decision_of_codeflow {
            continue;
        }
        let new = match config.checks.orphans {
            Switch::Off => break,
            Switch::List => Finding::hint,
            Switch::Stop => Finding::new,
        };
        let mut finding = new(Check::Orphans, "orphan", doc.path.clone())
            .say("no other document links to this one");
        let mentions = &cited_in_code[index];
        if let Some(first) = mentions.iter().next() {
            finding = finding
                .say(" (mentioned in code in ")
                .say_path(first.display());
            if mentions.len() > 1 {
                finding = finding.say(format!(" and {} more", mentions.len() - 1));
            }
            finding = finding.say(")");
        }
        let mut finding = finding
            .say(". Link to it, or name it under entry_points in lore.yaml.")
            .ruled_by(config.layer_of_check("orphans"));
        if let Some(name) = doc_type {
            finding = finding.with(Fact::DocType(name.to_string()));
        }
        findings.push(finding);
    }

    findings.sort();
    let mut unread = not_read.clone();
    unread.append(&mut broken_labels);
    unread.sort();
    let report = Report {
        as_of,
        enforce: config.enforce,
        documents: docs
            .iter()
            .filter(|doc| doc.body.is_some())
            .map(|doc| doc.path.clone())
            .collect(),
        records,
        findings,
        not_labelled,
        not_read,
        privacy_off: config.privacy.off.clone(),
        base: config.base.clone(),
    };

    let indexed = if collect_index {
        let without: HashSet<&TreePath> = unread.iter().map(|unread| &unread.path).collect();
        // The one document that each id belongs to, by its type and the id.
        let with_id: HashMap<(String, String), TreePath> = ids_of(&docs)
            .into_iter()
            .filter_map(|((doc_type, id), found)| match found.as_slice() {
                [one] => Some((
                    (doc_type.to_string(), id.to_string()),
                    docs[*one].path.clone(),
                )),
                _ => None,
            })
            .collect();
        docs.into_iter()
            .zip(links_out)
            .zip(links_in)
            .zip(in_circle)
            .filter(|(((doc, _), _), _)| !without.contains(doc.path))
            .map(|(((doc, out), incoming), cyclic)| {
                let headings = doc
                    .body
                    .as_ref()
                    .map(|b| b.anchors.iter().cloned().collect())
                    .unwrap_or_default();
                let doc_type = type_of(doc.path, &doc.labels, config);
                let rule = doc.rule;
                // On a page that carries no labels an unknown word is no type.
                let may_be_bare = config.is_without_labels(&doc.path.display());
                let doc_type = doc_type.filter(|_| rule.is_some() || !may_be_bare);
                let doc_type = doc_type.map(str::to_string);
                let label = rule.map_or("replaced_by", |rule| &rule.successor.label);
                let successor = if cyclic {
                    None
                } else {
                    values_of(&doc.labels, label).into_iter().next()
                };
                let by_id = rule.filter(|rule| label_with_id(rule).is_some());
                let mut follow = Follow {
                    config,
                    resolver: &mut resolver,
                    page: doc.path,
                    folder: doc.full.parent().unwrap_or(&root),
                };
                let replaced_by = successor.map(|text| match by_id {
                    // An id is never looked up as a path.
                    Some(rule) => {
                        let id = (rule.name.clone(), text);
                        let found = with_id.get(&id).filter(|path| *path != doc.path);
                        match found {
                            Some(path) => Successor::At(id.1, path.clone()),
                            None => Successor::Named(id.1),
                        }
                    }
                    None => follow.successor(text),
                });
                let tags = values_of(&doc.labels, "tags");
                let mut frontmatter = text_values(doc.labels);
                follow.hide_left_out(&mut frontmatter, label, by_id.is_some());
                let title = resolve_title(&frontmatter, doc.body.as_ref(), doc.path);
                IndexDoc {
                    path: doc.path.clone(),
                    needs_labels: doc_type.is_none() && !may_be_bare,
                    doc_type,
                    title,
                    entry_point: config.is_entry_point(&doc.path.display()),
                    sha256: doc.sha256.unwrap_or_default(),
                    frontmatter,
                    tags,
                    files: sorted.of_notes.get(doc.path).cloned().unwrap_or_default(),
                    files_left_out: sorted.left_out.get(doc.path).copied().unwrap_or_default(),
                    replaced_by,
                    headings,
                    links_out: out.into_iter().collect(),
                    links_in: incoming.into_iter().collect(),
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    Ok(Analysis {
        report,
        indexed,
        files: sorted,
        unread,
    })
}

/// What the label `name` holds: one value or the entries of a plain list,
/// without empty ones.
fn values_of(labels: &Fields, name: &str) -> Vec<String> {
    let Some(field) = labels.fields.iter().find(|field| field.key == name) else {
        return Vec::new();
    };
    let values = match (&field.value, &field.items) {
        (FieldValue::Scalar(value), _) => vec![value.trim()],
        (_, Some(items)) => items.iter().map(|item| item.text.trim()).collect(),
        _ => Vec::new(),
    };
    let values = values.into_iter().filter(|value| !value.is_empty());
    values.map(str::to_string).collect()
}

/// The labels that hold one value, without lists and empty ones.
fn text_values(labels: Fields) -> BTreeMap<String, String> {
    let one_value = |field: Field| match field.value {
        FieldValue::Scalar(value) => Some((field.key, value)),
        _ => None,
    };
    labels.fields.into_iter().filter_map(one_value).collect()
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
    name_of_file(path)
}

/// The type of the document at `path`: the word in `type`, which the settings
/// may not know, or else the type that its folder gives. For a record the folder
/// decides, whatever the label says.
fn type_of<'a>(path: &TreePath, labels: &'a Fields, settings: &'a Config) -> Option<&'a str> {
    let shown = path.display();
    let by_folder = settings
        .type_by_folder(&shown)
        .filter(|_| !settings.is_without_labels(&shown));
    let is_record = by_folder.is_some_and(|rule| rule.owner.is_some());
    if !is_record && has_value(labels.fields.iter().find(|field| field.key == "type")) {
        return one_value(labels, "type");
    }
    by_folder.map(|rule| rule.name.as_str())
}

/// The text of the label `name`, if it holds one value.
fn one_value<'a>(labels: &'a Fields, name: &str) -> Option<&'a str> {
    match labels.get(name) {
        Some(FieldValue::Scalar(text)) => Some(text.trim()).filter(|text| !text.is_empty()),
        _ => None,
    }
}

/// What other documents call this one in the label of their successor.
pub(crate) fn id_of(labels: &Fields) -> Option<&str> {
    one_value(labels, "id")
}

/// Every value of every label except `id`, alone or in a list. A document
/// whose id is among them is named by another one, as in `epic_id: EPC-001`
/// or `supersedes: [ADR-0007]`, and counts as linked.
fn names_in_labels<'a>(docs: &'a [Doc]) -> HashMap<&'a str, BTreeSet<usize>> {
    let mut names: HashMap<&str, BTreeSet<usize>> = HashMap::new();
    for (index, doc) in docs.iter().enumerate() {
        for field in doc.labels.fields.iter().filter(|field| field.key != "id") {
            let scalar = match &field.value {
                FieldValue::Scalar(text) => Some(text.as_str()),
                _ => None,
            };
            let items = field.items.iter().flatten();
            for name in items.map(|item| item.text.as_str()).chain(scalar) {
                names.entry(name.trim()).or_default().insert(index);
            }
        }
    }
    names
}

/// Whether a document other than the one at `index` names `id` in a label.
fn is_named_by_others(named: &HashMap<&str, BTreeSet<usize>>, id: &str, index: usize) -> bool {
    named
        .get(id)
        .is_some_and(|by| by.iter().any(|&other| other != index))
}

/// Checks the labels of one page. Returns false if it has none, or no `type`,
/// and the settings ask only for a list of such pages.
fn check_page(
    path: &TreePath,
    page: &Page,
    config: &Config,
    as_of: Date,
    findings: &mut Vec<Finding>,
) -> bool {
    if config.is_without_labels(&path.display()) {
        return true;
    }
    let mut doubles = page.labels.duplicates.iter();
    for fault in &page.faults {
        // Without readable labels there is no label that stands twice.
        let mut finding = match doubles.next() {
            Some(double) => Finding::new(Check::Frontmatter, "duplicate-field", path.clone())
                .with(Fact::Field(double.key.clone())),
            None => Finding::new(Check::Frontmatter, "malformed-frontmatter", path.clone()),
        };
        finding.line = fault.line;
        findings.push(finding.say(fault.reason.as_str()));
    }
    let unreadable = page.labels.fields.is_empty() && !page.faults.is_empty();
    let has_label = has_value(page.labels.fields.iter().find(|f| f.key == "type"));
    let has_type = has_label || config.type_by_folder(&path.display()).is_some();
    // Of labels that cannot be read nobody knows which are missing.
    if has_type && !unreadable {
        check_labels(path, &page.labels, config, as_of, findings);
        return true;
    }
    // A paper in the inbox gets its labels when it is filed.
    if files::is_in_inbox(path, config) {
        return true;
    }
    match config.checks.unlabelled {
        // The fault above says it already.
        _ if unreadable => {}
        Switch::Off => {}
        Switch::List => return false,
        Switch::Stop if page.first_line == 1 => findings.push(
            Finding::new(Check::Frontmatter, "missing-frontmatter", path.clone())
                .at(1)
                .say("no labels at the top")
                .ruled_by(config.layer_of_check("unlabelled")),
        ),
        Switch::Stop => findings.push(
            Finding::new(Check::Labels, "missing-label", path.clone())
                .with(Fact::Field("type".to_string()))
                .say("type is missing")
                .ruled_by(config.layer_of_check("unlabelled")),
        ),
    }
    true
}

/// Checks the style of one page. A page that needs no labels is left alone,
/// and so is one whose labels cannot be read, because it is not certain where
/// its text begins.
fn check_page_style(path: &TreePath, page: &Page, config: &Config, findings: &mut Vec<Finding>) {
    if !page.faults.is_empty() || config.is_without_labels(&path.display()) {
        return;
    }
    let one_value = |name| match page.labels.get(name) {
        Some(FieldValue::Scalar(value)) => Some(value.as_str()),
        _ => None,
    };
    let rule = type_of(path, &page.labels, config).and_then(|name| config.type_rule(name));
    let document = Styled {
        path,
        title: one_value("title"),
        id: one_value("id"),
        rule,
        body: &page.body,
        text: &page.text,
        first_line: page.first_line,
        switch_from: config.layer_of_check("style"),
        sections_from: rule.and_then(|rule| config.layer_of_rule(rule, "sections")),
    };
    check_style(&document, config.checks.style, findings);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_search_could_not_read_is_named_once_and_gives_2() {
        let unread = |path: &str, reason: &str| Unread {
            path: path.into(),
            line: None,
            cause: Cause::File,
            reason: reason.to_string(),
        };
        let mut report = Report {
            as_of: Date::parse_iso("2026-06-30").unwrap(),
            enforce: crate::config::Enforce::List,
            documents: ["a.md", "gone.md", "locked.md"].map(TreePath::from).into(),
            records: Vec::new(),
            findings: Vec::new(),
            not_labelled: Vec::new(),
            not_read: vec![unread("z.md", "first")],
            privacy_off: Vec::new(),
            base: None,
        };
        let seen = ["a.md", "locked.md", "z.md"].map(TreePath::from).into();
        let not_read = vec![unread("locked.md", "second"), unread("z.md", "second")];
        name_unsearched(&mut report, not_read, &seen);
        let named: Vec<_> = report
            .not_read
            .iter()
            .map(|u| (u.path.display(), u.reason.as_str()))
            .collect();
        let wanted = [
            ("gone.md".into(), privacy::CHANGED),
            ("locked.md".into(), "second"),
            ("z.md".into(), "first"),
        ];
        assert_eq!(named, wanted);
        assert_eq!(report.exit_code(), 2);
    }

    #[test]
    fn open_masks_home_path_on_missing_tree() {
        let err = open(Path::new("/Users/loretestuser/missing-tree")).unwrap_err();
        assert!(
            !err.0.contains("loretestuser"),
            "documents::open leaked home user: {}",
            err.0
        );
        assert!(
            err.0.contains("/Users/[hidden]/missing-tree"),
            "expected masked home path: {}",
            err.0
        );
    }
}
