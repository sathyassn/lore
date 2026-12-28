//! Files that are not Markdown, such as a PDF: which note describes each, which
//! has none, and which papers wait in the inbox. No such file is opened.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::addresses::{self, Mapped};
use crate::config::{Config, Form, Switch};
use crate::date::Date;
use crate::frontmatter::Fields;
use crate::links::{
    alike, file_name, files_in_labels, has_scheme, parent, strip_extension, wiki_parts, Names,
    Resolved, Resolver, ABOUT, REPLACED_BY, RESOURCE,
};
use crate::markdown::{Body, LinkKind};
use crate::report::{Check, Fact, Finding, TreePath};
use crate::walk;

/// Whether the keys `note_for` and `without_note` are read.
pub const BUILT: bool = true;

/// A paper may lie in the inbox for so many days before it is named.
pub(crate) const DAYS_IN_INBOX: i64 = 7;

/// What a collection knows about its files that are not Markdown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    /// The files of each note that has any: first those that its label
    /// `resource` names, in their order, then those that have its name.
    pub of_notes: BTreeMap<TreePath, Vec<TreePath>>,
    /// How many files the label `resource` of a note names that the settings
    /// exclude. Their names must not come back through the note.
    pub left_out: BTreeMap<TreePath, usize>,
    /// The files that need a note and have none, also those in the inbox and
    /// those in `fits_several`, sorted.
    pub without_note: Vec<TreePath>,
    /// The files whose name fits several notes equally well, each with these
    /// notes. They belong to none of them.
    pub fits_several: Vec<(TreePath, Vec<TreePath>)>,
    /// The files that several notes explicitly claim under `resource`. They
    /// belong to none of them, and `check_labels` already reports the fault.
    pub(crate) claimed_by_several: HashSet<TreePath>,
    /// The papers in the inbox, with or without labels, sorted.
    pub in_inbox: Vec<InInbox>,
    /// The files that need no note because a document shows them as a picture,
    /// each with the first such document.
    pub pictures: Vec<(TreePath, TreePath)>,
}

/// A paper in the inbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InInbox {
    pub path: TreePath,
    /// The day since which it has lain there, as far as the file system knows.
    pub since: Option<Date>,
}

impl InInbox {
    /// How many days it has lain there on the day `as_of`, if that is longer
    /// than a paper may.
    pub fn days_too_long(&self, as_of: Date) -> Option<i64> {
        let days = as_of.days_since_epoch() - self.since?.days_since_epoch();
        (days > DAYS_IN_INBOX).then_some(days)
    }
}

/// A document as this part needs it.
pub(crate) struct Page<'a> {
    pub path: &'a TreePath,
    /// The native folder it lies in.
    pub folder: &'a Path,
    pub labels: &'a Fields,
    pub body: Option<&'a Body>,
}

/// Whether the file at `path` is of a kind that needs a note.
fn needs_note(path: &TreePath, config: &Config) -> bool {
    let name = file_name(path.as_bytes());
    let ending = name[strip_extension(name).len()..].strip_prefix(b".");
    ending.is_some_and(|ending| {
        let mut kinds = config.note_for.iter();
        kinds.any(|kind| kind.as_bytes().eq_ignore_ascii_case(ending))
    })
}

/// Whether `path` lies in the inbox, where papers wait to be filed.
pub(crate) fn is_in_inbox(path: &TreePath, config: &Config) -> bool {
    path.as_bytes()
        .strip_prefix(config.inbox.as_bytes())
        .is_some_and(|rest| rest.starts_with(b"/"))
}

/// Sorts the `files` of the collection `tree`, without those that the settings
/// exclude. `pages` are its documents.
pub(crate) fn sort(
    config: &Config,
    tree: &walk::Tree,
    files: &[&walk::File],
    pages: &[Page],
    resolver: &mut Resolver,
) -> Files {
    let mut out = Files::default();
    // Of the Markdown files an index that Lore wrote is no document.
    let documents: HashSet<&TreePath> = pages.iter().map(|page| page.path).collect();
    for file in files.iter().filter(|file| is_in_inbox(&file.path, config)) {
        let is_document =
            documents.contains(&file.path) && !config.is_without_labels(&file.path.display());
        if is_document || needs_note(&file.path, config) {
            out.in_inbox.push(InInbox {
                path: file.path.clone(),
                since: arrival(tree, file),
            });
        }
    }

    let mut described: HashSet<Vec<u8>> = HashSet::new();
    let mut claimed: Vec<(&TreePath, Vec<TreePath>)> = Vec::new();
    let mut claimers: HashMap<Vec<u8>, usize> = HashMap::new();
    for page in pages {
        let mut follow = Follow {
            config,
            resolver: &mut *resolver,
            page: page.path,
            folder: page.folder,
        };
        let mut left_out = HashSet::new();
        let mut of_page: Vec<TreePath> = Vec::new();
        for named in files_in_labels(page.labels) {
            if named.label != RESOURCE {
                continue;
            }
            match follow.label(named.path) {
                Led::To(path) => {
                    described.insert(path.as_bytes().to_vec());
                    if !of_page.contains(&path) {
                        *claimers.entry(path.as_bytes().to_vec()).or_default() += 1;
                        of_page.push(path);
                    }
                }
                Led::LeftOut(path) => {
                    left_out.insert(path);
                }
                Led::Nowhere => {}
            }
        }
        if !of_page.is_empty() {
            claimed.push((page.path, of_page));
        }
        if !left_out.is_empty() {
            out.left_out.insert(page.path.clone(), left_out.len());
        }
    }
    for (page, paths) in claimed {
        for path in paths {
            if claimers.get(path.as_bytes()).copied().unwrap_or(0) > 1 {
                if out.claimed_by_several.insert(path.clone()) && needs_note(&path, config) {
                    out.without_note.push(path);
                }
            } else {
                out.of_notes.entry(page.clone()).or_default().push(path);
            }
        }
    }

    let waiting: Vec<&TreePath> = files
        .iter()
        .map(|file| &file.path)
        .filter(|path| needs_note(path, config) && !described.contains(path.as_bytes()))
        .collect();
    if waiting.is_empty() {
        out.without_note.sort();
        return out;
    }
    let notes = pages
        .iter()
        .map(|page| page.path)
        .filter(|path| !config.is_without_labels(&path.display()));
    let mut by_name: HashMap<String, Vec<&TreePath>> = HashMap::new();
    for note in notes {
        by_name.entry(bare_name(note)).or_default().push(note);
    }
    let shown = pictures(config, files, pages, resolver);
    for path in waiting {
        // Of two notes whose names differ in capitals the exact one counts.
        let mut fitting = by_name.get(&bare_name(path)).cloned().unwrap_or_default();
        let exact = |note: &&TreePath| without_ending(note) == without_ending(path);
        if fitting.iter().any(exact) {
            fitting.retain(exact);
        }
        match fitting.as_slice() {
            [note] => {
                let of_note = out.of_notes.entry((*note).clone()).or_default();
                of_note.push(path.clone());
            }
            [] if shown.contains_key(path.as_bytes()) => {
                let document = shown[path.as_bytes()].clone();
                out.pictures.push((path.clone(), document));
            }
            notes => {
                out.without_note.push(path.clone());
                if !notes.is_empty() {
                    let notes = notes.iter().map(|note| (*note).clone()).collect();
                    out.fits_several.push((path.clone(), notes));
                }
            }
        }
    }
    out.without_note.sort();
    out
}

/// The document that has taken the place of another, as its label names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Successor {
    /// The text of the label, and the document that it leads to.
    At(String, TreePath),
    /// The text of the label: an id that not exactly one document has, or a
    /// path that leads to nothing.
    Named(String),
    /// The settings exclude it, so its name must not be shown.
    LeftOut,
}

/// Follows the labels of the document `page` that name a file.
pub(crate) struct Follow<'a, 'b, 'c> {
    pub config: &'a Config,
    pub resolver: &'b mut Resolver<'c>,
    pub page: &'a TreePath,
    /// The native folder of the document.
    pub folder: &'a Path,
}

/// Where a label with a path leads.
enum Led {
    To(TreePath),
    /// The settings exclude the path as it is written, whether or not such a
    /// file exists, or the file that it leads to.
    LeftOut(TreePath),
    Nowhere,
}

impl Follow<'_, '_, '_> {
    fn label(&mut self, text: &str) -> Led {
        let dir = parent(self.page.as_bytes());
        let file = match self.resolver.label(dir, self.folder, None, text) {
            Resolved::File { path, .. } => Some(TreePath::from_bytes(path)),
            _ => None,
        };
        let is_excluded = |path: &TreePath| self.config.is_excluded(&path.display());
        // The address of a website is no path, unless a file has that name.
        let is_path = file.is_some() || !(text.starts_with("//") || has_scheme(text));
        let written = as_written(dir, text).filter(|path| is_path && is_excluded(path));
        match (file, written) {
            (Some(file), written) if written.is_some() || is_excluded(&file) => Led::LeftOut(file),
            (Some(file), _) => Led::To(file),
            (None, Some(written)) => Led::LeftOut(written),
            (None, None) => Led::Nowhere,
        }
    }

    /// Where a successor path label leads: the whole name first (so `#` in a
    /// file name works), then the part before `#` as a heading.
    fn successor_led(&mut self, text: &str) -> Led {
        match self.label(text) {
            Led::Nowhere => text
                .split_once('#')
                .map(|(before, _)| before)
                .filter(|before| !before.is_empty() && !before.ends_with('/'))
                .map_or(Led::Nowhere, |before| self.label(before)),
            other => other,
        }
    }

    /// The successor that `text` names by its path. The whole name comes first
    /// (so `#` in a file name works); only if no such file exists, `#` begins
    /// a heading.
    pub fn successor(&mut self, text: String) -> Successor {
        match self.successor_led(&text) {
            Led::To(path) => Successor::At(text, path),
            Led::LeftOut(_) => Successor::LeftOut,
            Led::Nowhere => Successor::Named(text),
        }
    }

    /// Takes away the labels that name a file which the settings exclude.
    /// `successor` is the label that names the successor, by an id if `is_id`
    /// says so.
    pub fn hide_left_out(
        &mut self,
        labels: &mut BTreeMap<String, String>,
        successor: &str,
        is_id: bool,
    ) {
        labels.retain(|name, text| {
            let trimmed = text.trim();
            if name == successor {
                return is_id || !matches!(self.successor_led(trimmed), Led::LeftOut(_));
            }
            let holds_path = [ABOUT, REPLACED_BY, RESOURCE].contains(&name.as_str())
                || (self.config.label(name)).is_some_and(|label| label.form == Form::Path);
            !(holds_path && matches!(self.label(trimmed), Led::LeftOut(_)))
        });
    }
}

/// The path that a label in the folder `dir` gives as `text`, without a look
/// at the disk. Nothing if it leaves the collection.
fn as_written(dir: &[u8], text: &str) -> Option<TreePath> {
    let from = if text.starts_with('/') { b"" } else { dir };
    let mut names: Vec<&[u8]> = Vec::new();
    for name in [from, text.as_bytes()]
        .into_iter()
        .flat_map(|part| part.split(|b| *b == b'/'))
    {
        match name {
            b"" | b"." => {}
            b".." => {
                names.pop()?;
            }
            name => names.push(name),
        }
    }
    Some(TreePath::from_bytes(names.join(&b'/')))
}

/// The files that a document shows as a picture, each with the first such
/// document. A plain link does not count.
fn pictures(
    config: &Config,
    files: &[&walk::File],
    pages: &[Page],
    resolver: &mut Resolver,
) -> HashMap<Vec<u8>, TreePath> {
    let mut shown = HashMap::new();
    let mut add = |file: Vec<u8>, page: &Page| {
        shown.entry(file).or_insert_with(|| page.path.clone());
    };
    let paths: Vec<&[u8]> = files.iter().map(|file| file.path.as_bytes()).collect();
    let mut names = None;
    for page in pages {
        let dir = parent(page.path.as_bytes());
        let Some(body) = page.body else { continue };
        let links = body.links.iter().chain(&body.html_links);
        for link in links.filter(|link| link.picture) {
            if link.kind == LinkKind::Wiki {
                let names = names.get_or_insert_with(|| Names::new(paths.iter().copied(), &paths));
                if let [one] = names.find(wiki_parts(&link.target).0).as_slice() {
                    add(one.to_vec(), page);
                }
                continue;
            }
            let resolved = match addresses::map(&config.addresses, &link.target) {
                Some(Mapped::To(place)) => resolver.mapped(&place, &link.target),
                Some(_) => continue,
                None => resolver.markdown(dir, page.folder, None, &link.target),
            };
            if let Resolved::File { path, .. } = resolved {
                add(path, page);
            }
        }
    }
    shown
}

/// The hints and faults about these files on the day `as_of`.
pub(crate) fn check(files: &Files, config: &Config, as_of: Date, findings: &mut Vec<Finding>) {
    for (path, notes) in &files.fits_several {
        // The same fault as for two notes that name one file.
        let mut finding = Finding::new(Check::Files, "file-with-two-notes", path.clone())
            .with(Fact::Matches(notes.len()))
            .say(if notes.len() == 2 {
                "fits two notes: ".to_string()
            } else {
                format!("fits {} notes: ", notes.len())
            });
        for (at, note) in notes.iter().enumerate() {
            if at > 0 {
                finding = finding.say(" and ");
            }
            finding = finding.say_path(note.display());
        }
        findings.push(finding.say(". Keep one, or name the file under resource in one of them."));
    }
    let several: HashSet<&TreePath> = files
        .fits_several
        .iter()
        .map(|(path, _)| path)
        .chain(&files.claimed_by_several)
        .collect();
    let to_name = files.without_note.iter();
    let to_name = to_name.filter(|path| !several.contains(path));
    for path in to_name.filter(|path| !is_in_inbox(path, config)) {
        let new = match config.checks.without_note {
            Switch::Off => break,
            Switch::List => Finding::hint,
            Switch::Stop => Finding::new,
        };
        let note = [without_ending(path), b".md"].concat();
        findings.push(
            new(Check::Files, "without-note", path.clone())
                .say("not labelled yet. Write a note beside it: ")
                .say_path(TreePath::from_bytes(note).display()),
        );
    }
    for paper in &files.in_inbox {
        if let Some(days) = paper.days_too_long(as_of) {
            findings.push(
                Finding::hint(Check::Files, "in-inbox", paper.path.clone())
                    .with(Fact::AgeDays(days))
                    .say(format!(
                        "in the inbox for {days} days. File it in the folder of its type."
                    )),
            );
        }
    }
}

/// `insurance/car` for `insurance/car.pdf`.
pub(crate) fn without_ending(path: &TreePath) -> &[u8] {
    let bytes = path.as_bytes();
    let name = file_name(bytes);
    &bytes[..bytes.len() - name.len() + strip_extension(name).len()]
}

/// [`without_ending`], without regard to capitals in the name of the file and
/// to how an accent is stored.
pub(crate) fn bare_name(path: &TreePath) -> String {
    let bare = TreePath::from_bytes(without_ending(path).to_vec());
    alike(&bare.display())
}

/// The day on which `file` came to its place, as far as the file system knows.
/// The day of its last change would be wrong: a scan from last year may arrive
/// today.
fn arrival(tree: &walk::Tree, file: &walk::File) -> Option<Date> {
    let days = tree.came(file)?.div_euclid(24 * 60 * 60);
    Some(Date::from_days_since_epoch(days))
}
