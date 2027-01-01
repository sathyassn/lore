//! Moves or renames one document, with the files that it is the note of, and
//! corrects every link to them and out of the document.
//!
//! The plan is worked out from two trees: the one before the move and the one
//! after it. A link changes only if it would lead elsewhere in the second one.
//! A record beside `lore.yaml` holds the checksum of every file that the run
//! writes or removes, so that the same call can finish a run that stopped.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use lore_core::folder::{
    cause, read_bounded, read_bounded_into, NotOpened, ReadBounded, MAX_OUTPUT_BYTES,
};
use lore_core::frontmatter::{self, FieldValue, Split};
use lore_core::index::is_generated;
use lore_core::labels::same_name;
use lore_core::privacy::hidden;
use lore_core::targets::{is_page, may_name, Kind, Lead, Page, Place, Reference, Targets, Tree};
use lore_core::unfinished::{breaks_a_line, show_call};
use lore_core::walk::{self, walk};
use lore_core::{Config, TreePath, CONFIG_FILE};

use crate::guard::{way_of_codeflow, UNFINISHED};
use crate::init::in_quotes;
use crate::lines;
use crate::outputs::file_id;
use crate::preview::{self, checksum, Preview};
use crate::record::{Record, Temporary, Write};
use crate::rewrite::Edits;
use crate::write::{
    self, is_same_name, is_temporary, look, spelling_except, Before, Log, Replacement, Seen,
    Source, Step, Stopped,
};

/// What the call asks for.
#[derive(Clone, Copy, Debug)]
pub struct Wish<'a> {
    pub old: &'a Path,
    pub new: &'a Path,
    /// Move even if links break that Lore may not change.
    pub leave_broken: bool,
    /// Whether this call is allowed to change files on disk.
    pub write: bool,
}

/// A move that is worked out, or what is left of one that stopped.
#[derive(Debug)]
pub struct Plan {
    root: PathBuf,
    /// The document, and then the files that go along.
    goes: Vec<Going>,
    /// The documents with links that change.
    changes: Vec<Replacement>,
    /// The links that change, each as `file:line: old -> new`.
    pub lines: Vec<String>,
    /// The documents that these lines stand in.
    documents: usize,
    /// What else the user should know.
    pub notes: Vec<String>,
    /// The links that no longer lead anywhere after the move.
    pub broken: Vec<String>,
    /// These links, and those that an earlier call was allowed to break, each
    /// as the record holds it.
    allowed: Vec<String>,
    /// The record that a stopped run has left.
    found: Option<Record>,
    /// Whether this run finishes that one. If not, it begins anew.
    pub is_rest: bool,
    /// Whether that run has written the new document.
    has_document: bool,
    /// Files that a stopped run may have left.
    leftovers: Vec<String>,
    call: String,
    /// What was read and what is written.
    pub preview: Preview,
}

/// One file that gets a new name.
#[derive(Debug)]
struct Going {
    old: String,
    new: String,
    /// The file under its old name, while it is there.
    seen: Option<Seen>,
    how: How,
}

/// How a file gets its new name.
#[derive(Debug, PartialEq, Eq)]
enum How {
    /// A new file with this content.
    Copy(Vec<u8>),
    /// The file itself.
    Link,
    /// The file itself in one step, because the disk takes both names for one.
    /// This content follows, if it changes.
    Respell(Option<Vec<u8>>),
    /// An earlier run has done it.
    Done,
}

/// Works out the move and changes nothing. A preview that is given back in
/// `saved` must fit, unless the run finishes one that has written already.
pub fn plan(
    root: &Path,
    settings: &Config,
    wish: &Wish,
    saved: Option<&Preview>,
) -> Result<Plan, String> {
    plan_with(root, settings, wish, saved, &|_, _| Ok(()))
}

fn plan_with(
    root: &Path,
    settings: &Config,
    wish: &Wish,
    saved: Option<&Preview>,
    before: Before,
) -> Result<Plan, String> {
    let unread = |e: std::io::Error| format!("The collection cannot be read: {}.", cause(e.kind()));
    let root = root.canonicalize().map_err(unread)?;
    let found = Record::read(&root)?;
    let names = names(&root, wish);
    if let Some(record) = &found {
        let is_same = |(old, new): &(String, String)| record.names == [&**old, &**new];
        if record.command != "move" || !names.as_ref().is_ok_and(is_same) {
            return Err(format!(
                "Finish the {} first: {}",
                record.command,
                show_call(&record.call)
            ));
        }
    }
    let (old, new) = names?;
    let mut now = Preview::new("move", &root);
    now.reads(CONFIG_FILE, settings.source());
    let walked = walk(&root);
    let planner = Planner {
        tree: Tree::new(&root, &walked),
        root,
        settings,
        walked,
        old,
        new,
        found,
        leave_broken: wish.leave_broken,
    };
    match planner.plan(wish, &mut now, before) {
        Ok(mut plan) => {
            if let Some(saved) = saved.filter(|_| !plan.is_rest) {
                saved.check(&now)?;
            }
            plan.preview = now;
            Ok(plan)
        }
        Err(cause) => {
            if let Some(saved) = saved {
                saved.check_read_so_far(&now)?;
            }
            Err(cause)
        }
    }
}

/// The two names as paths from the root of the collection.
fn names(root: &Path, wish: &Wish) -> Result<(String, String), String> {
    if wish.old.is_dir() {
        return Err(
            "move takes one document. For a folder, call it for each document. Nothing written."
                .to_string(),
        );
    }
    let old = name_in(root, wish.old)?;
    let new = name_in(root, wish.new)?;
    for (given, name) in [(wish.old, &old), (wish.new, &new)] {
        let whole = std::path::absolute(given).unwrap_or(root.join(name));
        if let Some(way) = way_of_codeflow(&whole, &root.join(name)) {
            return Err(format!(
                "{name} belongs to CodeFlow. Nothing written. {way}"
            ));
        }
    }
    Ok((old, new))
}

/// The path of `given` from `root`. The folders above it count as they are on
/// the disk, without links; those that are missing count as they are written.
fn name_in(root: &Path, given: &Path) -> Result<String, String> {
    let place = real_place(given)?;
    match place.strip_prefix(root) {
        Ok(inside) => as_name(given, inside),
        Err(_) => {
            let root = root.file_name().unwrap_or_default().to_string_lossy();
            let shown = given.display();
            Err(format!("{shown} lies outside {root}/. Nothing written."))
        }
    }
}

/// The whole path of `given`, with the folders above it as [`name_in`] says.
pub(crate) fn real_place(given: &Path) -> Result<PathBuf, String> {
    let refuse = |cause: &str| Err(format!("{} {cause}. Nothing written.", given.display()));
    let Ok(whole) = std::path::absolute(given) else {
        return refuse("is no path");
    };
    let mut missing = Vec::new();
    let mut folder = whole.as_path();
    let mut place = loop {
        let (Some(name), Some(above)) = (folder.file_name(), folder.parent()) else {
            return refuse("is not the name of a file");
        };
        missing.push(name);
        folder = above;
        if let Ok(real) = folder.canonicalize() {
            break real;
        }
    };
    place.extend(missing.iter().rev());
    Ok(place)
}

/// `path`, which was given as `given`, as a text that a record can hold.
pub(crate) fn as_name(given: &Path, path: &Path) -> Result<String, String> {
    let parts: Option<Vec<&str>> = path.iter().map(|part| part.to_str()).collect();
    let Some(parts) = parts else {
        return Err(format!(
            "{} is not UTF-8. Nothing written.",
            given.display()
        ));
    };
    // The first part of a whole path is a slash itself.
    let name = parts.join("/").replacen("//", "/", 1);
    if name.contains(breaks_a_line) {
        return Err(
            "A name holds a line break or another control sign. Nothing written.".to_string(),
        );
    }
    Ok(name)
}

/// The folder in a path of the collection, without `/` at its end.
pub(crate) fn folder_of(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

pub(crate) fn file_of(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, file)| file)
}

/// The name of a file before its ending, and the ending with its point.
pub(crate) fn split_ending(file: &str) -> (&str, &str) {
    let point = file.rfind('.').filter(|point| *point > 0);
    file.split_at(point.unwrap_or(file.len()))
}

fn joined(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

/// Whether two paths differ only in capitals or in how a letter is stored, in
/// the name of the file and nowhere else.
fn is_other_spelling(old: &str, new: &str) -> bool {
    folder_of(old) == folder_of(new)
        && same_name(&file_of(old).to_lowercase(), &file_of(new).to_lowercase())
}

/// A Markdown file as it was read.
#[derive(Clone)]
struct Text {
    shown: String,
    place: Place,
    full: PathBuf,
    content: String,
    page: Page,
    /// Lore may not write it: the settings exclude it, or it lies outside.
    is_locked: bool,
}

/// All Markdown files that may hold a link.
#[derive(Default)]
struct Texts {
    read: Vec<Text>,
    /// Those that are not UTF-8 and that Lore may not write.
    foreign: Vec<(String, String)>,
    notes: Vec<String>,
}

/// One Markdown file after the move.
#[derive(Default)]
struct Rewritten {
    /// The new content, if it differs.
    content: Option<String>,
    lines: Vec<String>,
    /// The lines of links that break, with what there is to say about each,
    /// and where the links in it lead by their text.
    broken: BTreeMap<(usize, String), Vec<String>>,
    notes: Vec<String>,
}

/// One place whose links break.
struct Broken {
    shown: String,
    /// The checksums of the file and the text of each link in it. The record
    /// of the run holds them, because the name of an excluded file and a
    /// private text do not belong there.
    links: Vec<String>,
}

/// What a move does to one link.
enum Fate {
    Stays,
    Becomes(String),
    /// It would break, and Lore cannot write it anew.
    Breaks,
    /// It stays, and the user reads this about it.
    Noted(String),
    /// The move must not happen, for this reason.
    Forbids(String),
}

/// Where links lead before and after the move.
struct View<'a> {
    before: Targets<'a>,
    after: Targets<'a>,
    /// The old and the new name of each file that goes.
    pairs: &'a [(String, String)],
    is_rest: bool,
}

impl View<'_> {
    /// Where a place of the first tree lies in the second one.
    fn moved(&self, place: &Place) -> Place {
        let pair = self
            .pairs
            .iter()
            .find(|(old, _)| *place == Place::inside(old));
        pair.map_or_else(|| place.clone(), |(_, new)| Place::inside(new))
    }

    fn fate(&self, text: &Text, link: &Reference) -> Fate {
        let from = self.moved(&text.place);
        let was = self.before.lead(&text.place, link);
        let is = self.after.lead(&from, link);
        let shown = shown(link.kind, &link.target);
        match &was {
            Lead::NoFile => Fate::Stays,
            Lead::Nowhere => match &is {
                Lead::To(Place::Inside(path)) if !self.is_rest => Fate::Noted(format!(
                    "{shown} led nowhere and will lead to {}",
                    path.display()
                )),
                _ => Fate::Stays,
            },
            // From another folder it leads elsewhere, and nobody knows to what.
            Lead::Missing(_) if is != was => Fate::Noted(format!(
                "{shown} led to no file before the move, not changed"
            )),
            Lead::Missing(_) => Fate::Stays,
            Lead::Several(files) if is != was => Fate::Noted(format!(
                "{shown} fits {} files, not changed",
                number(files.len())
            )),
            Lead::Several(_) => Fate::Stays,
            Lead::ByWebsite(place) if is == was && self.moved(place) == *place => Fate::Stays,
            Lead::ByWebsite(_) => Fate::Breaks,
            Lead::To(place) => {
                let to = self.moved(place);
                // A name whose letters are stored anew may still be found, but
                // not on every disk.
                let is_exact = || {
                    text.is_locked
                        || !is_same_text(place, &to)
                        || self.after.is_exact(&from, link, &text.content, &to)
                };
                if is == Lead::To(to.clone()) && is_exact() {
                    return Fate::Stays;
                }
                if link.kind == Kind::Name && to == *place {
                    return Fate::Forbids(would_fit(&shown, place, &is));
                }
                let new = self.after.written(&from, link, &text.content, &to);
                match new {
                    Some(new) if link.kind == Kind::Name => {
                        self.name_or_refusal(&from, link, new, &to)
                    }
                    Some(new) => Fate::Becomes(new),
                    None if link.kind == Kind::Name => Fate::Forbids(format!(
                        "{shown} cannot hold the new name. Nothing written. Give another name."
                    )),
                    None => Fate::Breaks,
                }
            }
        }
    }

    /// The new name in `[[..]]`, unless it needs more folders than the old one
    /// because another file would fit too.
    fn name_or_refusal(&self, from: &Place, link: &Reference, new: String, to: &Place) -> Fate {
        let bare = |name: &str| {
            let name = name.split('#').next().unwrap_or(name);
            name.trim().trim_start_matches('/').to_string()
        };
        let (old, long) = (bare(&link.target), bare(&new));
        let count = old.split('/').count();
        let parts: Vec<&str> = long.split('/').collect();
        if parts.len() <= count {
            return Fate::Becomes(new);
        }
        let short = Reference {
            target: parts[parts.len() - count..].join("/"),
            ..link.clone()
        };
        let other = self.after.lead(from, &short);
        Fate::Forbids(would_fit(&shown(link.kind, &short.target), to, &other))
    }

    /// The file with its links written anew. Fails if the move must not
    /// happen, or if the result does not lead where the links led before.
    fn rewrite(&self, text: &Text) -> Result<Rewritten, String> {
        let mut out = Rewritten::default();
        let mut edits = Edits::default();
        let mut leads = Vec::new();
        let from = self.moved(&text.place);
        let at = |line: usize| format!("{}:{line}", text.shown);
        for link in &text.page.references {
            let mut lead = self.after.lead(&from, link);
            match self.fate(text, link) {
                Fate::Stays => {}
                Fate::Noted(note) => out.notes.push(format!("listed  {}: {note}", at(link.line))),
                Fate::Forbids(_) | Fate::Becomes(_) if text.is_locked => {
                    let links = out.broken.entry((link.line, String::new()));
                    links.or_default().push(link.target.clone());
                }
                Fate::Forbids(cause) => return Err(format!("{}: {cause}", at(link.line))),
                Fate::Breaks => {
                    let is_website =
                        matches!(self.before.lead(&text.place, link), Lead::ByWebsite(_));
                    let what = match is_website {
                        true => format!(" ({})", hidden(link.target.trim())),
                        false => String::new(),
                    };
                    let links = out.broken.entry((link.line, what));
                    links.or_default().push(link.target.clone());
                }
                Fate::Becomes(new) => {
                    if let Lead::To(place) = self.before.lead(&text.place, link) {
                        lead = Lead::To(self.moved(&place));
                    }
                    if edits.add(link, &new) {
                        let old = link.bytes.clone().and_then(|b| text.content.get(b));
                        let old = shown(link.kind, old.unwrap_or(&link.target));
                        let new = shown(link.kind, &new);
                        out.lines.push(format!("{}: {old} -> {new}", at(link.line)));
                    }
                }
            }
            leads.push((link.line, lead));
        }
        if edits.is_empty() {
            return Ok(out);
        }
        let lead = |link: &Reference| self.after.lead(&from, link);
        out.content = Some(edits.apply(&text.shown, &text.content, &leads, &lead)?);
        Ok(out)
    }
}

/// Whether two different paths have the same letters.
fn is_same_text(a: &Place, b: &Place) -> bool {
    let text = |place: &Place| match place {
        Place::Inside(path) => path.as_str().map(str::to_string),
        Place::Outside(_) => None,
    };
    a != b && matches!((text(a), text(b)), (Some(a), Some(b)) if same_name(&a, &b))
}

/// How a link is shown. A private value in it is not.
pub(crate) fn shown(kind: Kind, target: &str) -> String {
    let target = hidden(target);
    match kind {
        Kind::Address(_) => target,
        Kind::Name => format!("[[{target}]]"),
        Kind::Label(label) => format!("{label}: {target}"),
    }
}

fn would_fit(name: &str, place: &Place, lead: &Lead) -> String {
    let mut files = BTreeSet::new();
    let mut add = |place: &Place| {
        if let Place::Inside(path) = place {
            files.insert(path.display().into_owned());
        }
    };
    add(place);
    match lead {
        Lead::Several(all) => all.iter().for_each(|p| add(&Place::Inside(p.clone()))),
        Lead::To(other) => add(other),
        _ => {}
    }
    let files: Vec<String> = files.into_iter().collect();
    format!(
        "{name} would fit {}. Nothing written. Give another name.",
        files.join(" and ")
    )
}

fn number(n: usize) -> String {
    match n {
        2 => "two".to_string(),
        3 => "three".to_string(),
        n => n.to_string(),
    }
}

/// How a move begins.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    /// Nothing is written yet.
    Fresh,
    /// A stopped run has written files that go along, but not the document.
    Begun,
    /// A stopped run has written the new document, and the old one is there.
    Both,
    /// A stopped run has written the new document, and the old one is gone.
    Moved,
}

impl Start {
    fn has_document(self) -> bool {
        matches!(self, Start::Both | Start::Moved)
    }
}

struct Planner<'a> {
    root: PathBuf,
    settings: &'a Config,
    walked: walk::Tree,
    tree: Tree,
    old: String,
    new: String,
    found: Option<Record>,
    leave_broken: bool,
}

impl Planner<'_> {
    fn plan(self, wish: &Wish, now: &mut Preview, hook: Before) -> Result<Plan, String> {
        let start = self.start()?;
        let is_rest = start != Start::Fresh;
        if !is_rest {
            self.check_old(wish.old)?;
        }
        let texts = self.texts(start, now)?;
        if start == Start::Begun {
            self.document(&texts)?;
        }
        let pairs = match &self.found {
            Some(record) if is_rest => {
                // The settings and the notes may have changed since the stop.
                let pairs = self.pairs_of(record)?;
                self.is_shared(&pairs, &texts)?;
                for (_, new) in pairs.iter().filter(|(_, new)| !self.tree.has_file(new)) {
                    self.check_is_read(new)?;
                }
                pairs
            }
            _ => {
                let document = self.document(&texts)?;
                self.check_new(document)?;
                self.pairs(document, &texts)?
            }
        };
        let (mut before, mut after) = (self.tree.clone(), self.tree.clone());
        for (old, new) in &pairs {
            before.rename(new, old);
            after.rename(old, new);
        }
        let view = View {
            before: Targets::new(&before, self.settings),
            after: Targets::new(&after, self.settings),
            pairs: &pairs,
            is_rest,
        };
        let olds: Vec<&str> = pairs.iter().map(|(old, _)| &**old).collect();

        let mut notes = Vec::new();
        if is_rest {
            notes.push(self.rest_of(&pairs));
        }
        let mut document = None;
        let mut changes = Vec::new();
        let mut lines = Vec::new();
        let mut documents = 0;
        let mut broken: Vec<Broken> = Vec::new();
        let mut mentions = Vec::new();
        let mut old_indexes = Vec::new();
        for text in &texts.read {
            let is_old = text.place == Place::inside(&self.old);
            let is_document = is_old && !start.has_document();
            if let Some(line) = self.unclear_line(text, &olds, is_document) {
                let place = format!("{}:{line}", text.shown);
                if !text.is_locked {
                    return Err(format!(
                        "Cannot verify links in {place}: its labels cannot be read and may name \
                         {}. Nothing moved. Repair the labels, then run again.",
                        self.old
                    ));
                }
                let shown = format!("{place} (labels that cannot be read)");
                broken.push(self.broken(shown, &text.shown, [&text.content]));
            }
            let mut new = view.rewrite(text)?;
            let is_inside = matches!(text.place, Place::Inside(_));
            if text.page.is_index && is_inside {
                if new.content.is_some() || !new.broken.is_empty() || !new.notes.is_empty() {
                    old_indexes.push(text.shown.clone());
                }
                continue;
            }
            let is_record = || {
                self.settings.owner_of(&text.shown).is_some()
                    || way_of_codeflow(&text.full, &text.full).is_some()
            };
            let has_broken_labels = !is_document
                && text.page.broken.is_some()
                && !self.settings.is_without_labels(&text.shown);
            if new.content.is_some() && (is_record() || has_broken_labels) {
                // Found out only here, because it asks the disk for every one.
                let locked = Text {
                    is_locked: true,
                    ..text.clone()
                };
                new = view.rewrite(&locked)?;
            }
            let limit = self.settings.max_file_bytes;
            let length = new.content.as_ref().map_or(0, String::len);
            if length as u64 > limit {
                return Err(format!(
                    "{} would be larger than {limit} bytes. Nothing written. Raise \
                     max_file_bytes in lore.yaml.",
                    text.shown
                ));
            }
            if !is_inside && !new.broken.is_empty() {
                now.reads(&text.shown, text.content.as_bytes());
            }
            broken.extend(new.broken.iter().map(|((line, what), links)| {
                let what = if what.is_empty() && has_broken_labels {
                    " (labels that cannot be read)"
                } else {
                    what.as_str()
                };
                let shown = format!("{}:{line}{what}", text.shown);
                let links = links.iter().map(|link| format!("to {link}"));
                self.broken(shown, &text.shown, links)
            }));
            notes.append(&mut new.notes);
            documents += usize::from(!new.lines.is_empty());
            lines.append(&mut new.lines);
            if is_inside {
                mentions.extend(mentioned(&view.before, text, &olds));
            }
            if is_document {
                document = Some((text, new.content));
            } else if let Some(content) = new.content {
                if let Some(note) = self.edited_since(text) {
                    notes.push(note);
                }
                changes.push(Replacement {
                    seen: self.see(&text.full, Some(&text.content))?,
                    content: content.into_bytes(),
                });
            }
        }
        for (name, content) in &texts.foreign {
            if may_name(content, &olds).is_some() {
                broken.push(self.broken(format!("{name} (not UTF-8)"), name, [content]));
            }
        }
        for link in self.links_on_the_disk(&olds) {
            let shown = format!("{link} (a symbolic link)");
            broken.push(self.broken(shown, &link, ["link"]));
        }
        let allowed = self.allowed(&broken, is_rest)?;
        let broken = broken.into_iter().map(|place| place.shown).collect();
        self.mentions_elsewhere(&view.before, &olds, &mut mentions, &mut old_indexes);
        if !mentions.is_empty() {
            let (count, is) = match mentions.len() {
                1 => ("1 place".to_string(), "is"),
                n => (format!("{n} places"), "are"),
            };
            notes.push(format!(
                "Not changed: {count} that {is} no link ({}).",
                mentions.join(", ")
            ));
        }
        for index in old_indexes {
            notes.push(format!("{index} is out of date. Run lore index."));
        }
        notes.extend(texts.notes);

        // The record of a run holds no such name, so a stop could not be finished.
        let changed = changes.iter().map(|change| &*change.seen.name);
        let mut names = olds.iter().copied().chain(changed);
        if let Some(name) = names.find(|name| name.contains(breaks_a_line)) {
            return Err(format!(
                "{} has a line break or another control sign in its name. Nothing written. Give \
                 it another name first.",
                name.escape_debug()
            ));
        }
        let goes = self.goes(&pairs, document, wish.write, hook)?;
        for going in &goes {
            if let (How::Link | How::Respell(None), Some(seen)) = (&going.how, &going.seen) {
                if is_rest && !self.is_recorded(seen) {
                    let name = &seen.name;
                    notes.push(format!(
                        "{name} was edited since the stop. The edit is kept."
                    ));
                }
            }
            let old = going.seen.as_ref().map(|seen| &*seen.content);
            let new = match &going.how {
                How::Copy(content) | How::Respell(Some(content)) => Some(&**content),
                How::Link | How::Respell(None) => old,
                How::Done => None,
            };
            if let Some(new) = new {
                now.writes(&going.new, Some(new));
            }
            if old.is_some() {
                now.writes(&going.old, None);
            }
        }
        for change in &changes {
            now.writes(&change.seen.name, Some(&change.content));
        }
        Ok(Plan {
            leftovers: self.leftovers(&pairs),
            call: self.call(),
            root: self.root,
            goes,
            changes,
            lines,
            documents,
            notes,
            broken,
            allowed,
            found: self.found,
            is_rest,
            has_document: start.has_document(),
            preview: now.clone(),
        })
    }

    /// The place `shown` with its broken `links` in the file `name`. Where
    /// nobody can tell the links apart, the whole content stands for them, so
    /// that a permission ends with the next change of the file. The new name of
    /// the document counts as the old one, so that a stop between the two
    /// changes nothing.
    fn broken<T: AsRef<str>>(
        &self,
        shown: String,
        name: &str,
        links: impl IntoIterator<Item = T>,
    ) -> Broken {
        let name = if name == self.new { &self.old } else { name };
        let sum = |link: T| checksum(format!("{name}\n{}", link.as_ref()).as_bytes());
        Broken {
            shown,
            links: links.into_iter().map(sum).collect(),
        }
    }

    /// Fails if a link would break that neither this call nor the one that
    /// stopped was allowed to break. Returns the links that the two may break.
    fn allowed(&self, broken: &[Broken], is_rest: bool) -> Result<Vec<String>, String> {
        let mut all = self.found.as_ref().map_or(&[][..], |r| &r.allowed).to_vec();
        let mut open = all.clone();
        let mut new = Vec::new();
        for place in broken {
            let count = all.len();
            for link in &place.links {
                match open.iter().position(|known| known == link) {
                    Some(at) => drop(open.swap_remove(at)),
                    None => all.push(link.clone()),
                }
            }
            if all.len() > count {
                new.push(&*place.shown);
            }
        }
        if new.is_empty() || self.leave_broken {
            return Ok(all);
        }
        let (count, it, is) = match new.len() {
            1 => ("1 link".to_string(), "it", "It is"),
            n => (format!("{n} links"), "them", "They are"),
        };
        let next = match is_rest {
            true => format!("{is} new since the run stopped. Nothing written. To finish"),
            false => "Nothing moved. To move".to_string(),
        };
        Err(format!(
            "{count} would break and Lore may not change {it}: {}. {next} all the same, add \
             --leave-broken.",
            new.join(", ")
        ))
    }

    /// Finds out how far a stopped run came with the document.
    fn start(&self) -> Result<Start, String> {
        let Some(record) = &self.found else {
            return Ok(Start::Fresh);
        };
        let pairs = self.pairs_of(record)?;
        let (old, new) = (&self.old, &self.new);
        match (self.tree.has_file(old), self.tree.has_file(new)) {
            // The new document comes behind the files that go with it.
            (true, false) if pairs.iter().any(|(_, new)| self.tree.has_file(new)) => {
                Ok(Start::Begun)
            }
            (true, false) => Ok(Start::Fresh),
            (true, true) => Ok(Start::Both),
            (false, true) => Ok(Start::Moved),
            (false, false) => Err(self.both_gone(&pairs, old, new)),
        }
    }

    /// Both `old` and `new` are gone. Names any file of Lore's own with text
    /// in their folders that a stopped run may have left.
    fn both_gone(&self, pairs: &[(String, String)], old: &str, new: &str) -> String {
        let in_place = |name: &String| {
            let folder = folder_of(name);
            folder == folder_of(old) || folder == folder_of(new)
        };
        let holds_text = |name: &String| {
            let meta = self.root.join(name).symlink_metadata();
            meta.is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        };
        let leftovers = self.leftovers(pairs).into_iter();
        let kept: Vec<String> = leftovers.filter(in_place).filter(holds_text).collect();
        let next = match kept.is_empty() {
            true => String::new(),
            false => format!(" {} may hold the text.", kept.join(", ")),
        };
        format!(
            "{old} and {new} are both gone.{next} Nothing further written. Put one of them back, \
             then run the same command again."
        )
    }

    /// The files that a stopped run moves. A person may have edited its record,
    /// so no path in it is trusted: each must be one that such a run writes.
    fn pairs_of(&self, record: &Record) -> Result<Vec<(String, String)>, String> {
        const ASIDE: &str = ".lore-aside";
        let names: BTreeSet<&str> = record.writes.iter().map(|w| &*w.path).collect();
        let mut pairs = vec![(self.old.clone(), self.new.clone())];
        for name in &names {
            if name.ends_with(ASIDE) || is_page(&TreePath::from(*name)) {
                continue;
            }
            let new = self.new_name(name).filter(|new| new != name);
            if let Some(new) = new.filter(|new| names.contains(&**new)) {
                pairs.push((name.to_string(), new));
            }
        }
        let is_normal = |part: Component| matches!(part, Component::Normal(_));
        let is_inside =
            |name: &str| !name.is_empty() && Path::new(name).components().all(is_normal);
        let is_own = |name: &str| {
            let page = name.strip_suffix(ASIDE).unwrap_or(name);
            is_inside(name) && is_page(&TreePath::from(page))
                || pairs.iter().any(|(old, new)| name == old || name == new)
        };
        let is_own_temp = |name: &str| {
            is_inside(name)
                && (is_temporary(file_of(name)) || name.ends_with(ASIDE) && names.contains(name))
        };
        if names.iter().all(|name| is_own(name))
            && record.temporary.iter().all(|file| is_own_temp(&file.path))
        {
            Ok(pairs)
        } else {
            Err(format!(
                "{UNFINISHED} holds a path that this move does not write. Nothing written. Look \
                 at it. To begin anew, remove it and run again."
            ))
        }
    }

    /// The name that a file of the note gets, if it lies with the document.
    fn new_name(&self, name: &str) -> Option<String> {
        let inside = match folder_of(&self.old) {
            // Below the root lies everything.
            "" => Some(name).filter(|name| !name.contains('/'))?,
            folder => name.strip_prefix(folder)?.strip_prefix('/')?,
        };
        let (stem, ending) = split_ending(file_of(inside));
        let file = if stem == split_ending(file_of(&self.old)).0 {
            format!("{}{ending}", split_ending(file_of(&self.new)).0)
        } else {
            file_of(inside).to_string()
        };
        let folder = joined(folder_of(&self.new), folder_of(inside));
        Some(joined(folder.trim_end_matches('/'), &file))
    }

    fn check_old(&self, given: &Path) -> Result<(), String> {
        let old = &self.old;
        if self.tree.has_link(old) {
            let real = self.root.join(old).canonicalize();
            let place = real.map(|real| self.tree.place_of(&real));
            return Err(match place {
                Ok(Place::Inside(to)) => format!(
                    "{old} is a link to {}. Nothing written. Move that file.",
                    to.display()
                ),
                Ok(Place::Outside(_)) => {
                    format!("{old} is a link that leaves the collection. Nothing written.")
                }
                Err(_) => format!("{old} is a link that leads nowhere. Nothing written."),
            });
        }
        if !self.tree.has_file(old) {
            let folder = self.root.join(folder_of(old));
            let other = spelling_except(&folder, file_of(old).as_ref(), None);
            return Err(match other {
                Some((other, differ)) => {
                    format!(
                        "{old}: no such file or folder. {other} is there {differ}. Nothing written."
                    )
                }
                None => format!(
                    "{}: no such file or folder. Nothing written.",
                    given.display()
                ),
            });
        }
        if self.settings.is_excluded(old) {
            return Err(format!(
                "{old} is excluded in lore.yaml. Nothing written. Take it off exclude, or move it \
                 by hand."
            ));
        }
        self.check_owner(old)
    }

    /// A record of another program is made, changed and moved only there.
    fn check_owner(&self, name: &str) -> Result<(), String> {
        match self.settings.owner_of(name) {
            Some(owner) => Err(format!(
                "{name} belongs to {owner}. Nothing written. Change it there."
            )),
            None => Ok(()),
        }
    }

    /// Reads every Markdown file of the collection, and those around it in the
    /// repository. One that Lore would have to write must be readable.
    fn texts(&self, start: Start, now: &mut Preview) -> Result<Texts, String> {
        let mut texts = Texts::default();
        for (folder, cause) in &self.walked.unreadable {
            let shown = format!("{}/", folder.display());
            if !self.settings.is_excluded(&folder.display()) {
                return Err(cannot_verify(&shown, cause, "Make it readable"));
            }
            texts.notes.push(not_searched(&shown, cause));
        }
        // A document that is written already leads where it should.
        let is_done = |name: &str| {
            let is_new = name == self.new && !is_other_spelling(&self.old, &self.new);
            start.has_document() && (name == self.old || is_new)
        };
        for file in &self.walked.files {
            let shown = file.path.display().into_owned();
            if is_page(&file.path) && !is_done(&shown) {
                let is_locked = self.settings.is_excluded(&shown);
                let place = Place::Inside(file.path.clone());
                let found = (&self.walked, file);
                self.read_text(found, shown, place, is_locked, &mut texts, Some(now))?;
            }
        }
        let Some(top) = self.tree.repository().filter(|top| *top != self.root) else {
            return Ok(texts);
        };
        let around = walk(top);
        for (folder, cause) in &around.unreadable {
            if let Some(folder) = folder.as_str().map(|folder| top.join(folder)) {
                if !folder.starts_with(&self.root) {
                    let shown = format!("{}/", self.way_from_root(&folder));
                    texts.notes.push(not_searched(&shown, cause));
                }
            }
        }
        for file in &around.files {
            if is_page(&file.path) && !file.full.starts_with(&self.root) {
                let shown = self.way_from_root(&file.full);
                let place = Place::Outside(file.full.clone());
                self.read_text((&around, file), shown, place, true, &mut texts, None)?;
            }
        }
        Ok(texts)
    }

    /// Reads a Markdown file that the walk has found, from the folder that it
    /// walked.
    fn read_text(
        &self,
        (walked, file): (&walk::Tree, &walk::File),
        shown: String,
        place: Place,
        is_locked: bool,
        texts: &mut Texts,
        now: Option<&mut Preview>,
    ) -> Result<(), String> {
        let limit = self.settings.max_file_bytes;
        let unread = |e: std::io::Error| (cause(e.kind()), "Make it readable");
        let read = || {
            let open = walked.open(file).map_err(|e| match e {
                NotOpened::Unreadable(e) => unread(e),
                NotOpened::NoFile | NotOpened::Exchanged => (
                    "it changed meanwhile".to_string(),
                    "Look at what has its name now",
                ),
            })?;
            read_bounded(&open, limit).map_err(|e| match e {
                ReadBounded::NotRegular => (
                    "it changed meanwhile".to_string(),
                    "Look at what has its name now",
                ),
                ReadBounded::TooLarge { limit, .. } => (
                    format!("larger than {limit} bytes"),
                    "Raise max_file_bytes in lore.yaml",
                ),
                ReadBounded::Io(e) => unread(e),
            })
        };
        let content = read();
        let content = match content {
            Ok(content) => content,
            Err((cause, _)) if is_locked => {
                texts.notes.push(not_searched(&shown, &cause));
                return Ok(());
            }
            Err((cause, next)) => return Err(cannot_verify(&shown, &cause, next)),
        };
        if let Some(now) = now {
            now.reads(&shown, &content);
        }
        match String::from_utf8(content) {
            Ok(content) => texts.read.push(Text {
                page: Page::read(&content),
                full: file.full.clone(),
                shown,
                place,
                content,
                is_locked,
            }),
            Err(e) if is_locked => {
                let content = String::from_utf8_lossy(e.as_bytes()).into_owned();
                texts.foreign.push((shown, content));
            }
            Err(_) => return Err(cannot_verify(&shown, "not UTF-8", "Save it as UTF-8")),
        }
        Ok(())
    }

    /// The path from the root of the collection to a file around it.
    fn way_from_root(&self, full: &Path) -> String {
        let (mut root, mut rest) = (self.root.components(), full.components());
        while root.clone().next() == rest.clone().next() && root.next().is_some() {
            rest.next();
        }
        let up = "../".repeat(root.count());
        let parts: Vec<_> = rest
            .map(|part| part.as_os_str().to_string_lossy())
            .collect();
        format!("{up}{}", parts.join("/"))
    }

    /// The document as it was read, if it is one that Lore can move.
    fn document<'t>(&self, texts: &'t Texts) -> Result<&'t Text, String> {
        let old = &self.old;
        let place = Place::inside(old);
        let found = texts.read.iter().find(|text| text.place == place);
        let Some(document) = found else {
            let targets = Targets::new(&self.tree, self.settings);
            let note = texts.read.iter().find(|text| {
                let mut files = text.page.references.iter().filter(|r| is_resource(r));
                files.any(|r| targets.lead(&text.place, r) == Lead::To(place.clone()))
            });
            return Err(match note {
                Some(note) => format!(
                    "{old} belongs to a note. Nothing moved. Move the note {}.",
                    note.shown
                ),
                None => format!(
                    "{old} is no Markdown file. Nothing moved. Move it by hand; lore check then \
                     names the links to correct."
                ),
            });
        };
        if document.page.is_index {
            return Err(format!("{old} is written by lore index. Nothing written."));
        }
        if document.page.broken.is_some() && !self.settings.is_without_labels(old) {
            let refused = lines::change(&document.content, &[]).err();
            let (line, cause) = refused.map_or((None, String::new()), |r| (r.line, r.message));
            let line = line.map_or(String::new(), |line| format!(":{line}"));
            return Err(format!("{old}{line}: {cause} Nothing written."));
        }
        Ok(document)
    }

    fn check_new(&self, document: &Text) -> Result<(), String> {
        let (old, new) = (&self.old, &self.new);
        if old == new {
            return Err(format!("{old} has this name already. Nothing written."));
        }
        if self.tree.has_folder(new) {
            return Err(format!(
                "{new}/ is a folder. Nothing written. Give the whole new name, such as {new}/{}.",
                file_of(old)
            ));
        }
        if !is_page(&TreePath::from(&**new)) {
            return Err(format!(
                "{new} is no name for a document. Nothing written. Let it end in .md."
            ));
        }
        self.check_is_read(new)?;
        self.check_owner(new)?;
        self.check_folder(document)
    }

    /// Whether Lore will read the file under its new name. It skips `.git`, and
    /// many disks take `.GIT` for the same folder. A stopped run can only be
    /// finished under the name that it began with.
    fn check_is_read(&self, new: &str) -> Result<(), String> {
        let is_git = |folder: &str| folder.eq_ignore_ascii_case(".git");
        let is_begun = self.found.is_some();
        let (cause, next) = if folder_of(new).split('/').any(is_git) {
            let next = match is_begun {
                // The walk sees nothing in `.git`, and the old document goes
                // before the files with it.
                true => format!(
                    "Every file is still in its old place. Remove {UNFINISHED}, then give another \
                     name."
                ),
                false => "Give another name.".to_string(),
            };
            ("would lie in a folder .git, which Lore never reads", next)
        } else if self.settings.is_excluded(new) {
            let next = match is_begun {
                true => {
                    "The move stopped before this file had its new place. Take it off exclude \
                     until the move is finished, then run the same command again."
                }
                false => "Give another name.",
            };
            ("is excluded in lore.yaml", next.to_string())
        } else {
            return Ok(());
        };
        Err(format!("{new} {cause}. Nothing written. {next}"))
    }

    /// Whether the settings name the new folder: for the type of the document,
    /// as a matter or as the inbox. One folder below such a one is allowed.
    fn check_folder(&self, document: &Text) -> Result<(), String> {
        let folder = folder_of(&self.new);
        let settings = self.settings;
        if folder == folder_of(&self.old) || settings.is_without_labels(&self.new) {
            return Ok(());
        }
        let name = match document.page.labels.get("type") {
            Some(FieldValue::Scalar(name)) => name.trim(),
            _ => "",
        };
        // Without the label its folder may say the type, and another folder
        // would say another one.
        let by_folder = match name {
            "" => settings.type_by_folder(&self.old),
            _ => None,
        };
        let rule = by_folder.or_else(|| settings.type_rule(name));
        let name = rule.map_or(name, |rule| rule.name.as_str());
        if rule.is_some_and(|rule| rule.folder.is_none()) {
            return Ok(());
        }
        // A document without a type may lie where any other one may.
        let types: Vec<_> = match rule {
            Some(rule) => vec![rule],
            None => settings.types.iter().collect(),
        };
        let own = types.iter().filter_map(|rule| rule.folder.as_ref());
        let older = types.iter().flat_map(|rule| &rule.also_in);
        let named = own.chain(older).chain(&settings.matters);
        let mut above = None;
        for named in named.chain([&settings.inbox]) {
            let below = match folder.strip_prefix(&**named) {
                Some("") => return Ok(()),
                Some(rest) if named.is_empty() => Some(rest),
                Some(rest) => rest.strip_prefix('/'),
                None => None,
            };
            match below.map(|below| below.split('/').count()) {
                Some(1) => return Ok(()),
                Some(levels) => above = Some((named, levels)),
                None => {}
            }
        }
        let shown = match folder {
            "" => "The top of the collection".to_string(),
            folder => format!("{folder}/"),
        };
        if let Some((named, levels)) = above {
            return Err(format!(
                "{shown} is {} levels below {named}/. Nothing written. One level is allowed.",
                number(levels)
            ));
        }
        let own = rule.and_then(|rule| rule.folder.as_ref());
        let next = own.map_or(String::new(), |own| {
            format!(", or move the document to {own}/")
        });
        let is_of_other = settings.types.iter().any(|rule| {
            let folders = rule.folder.iter().chain(&rule.also_in);
            folders.into_iter().any(|named| named == folder)
        });
        let cause = if is_of_other {
            format!("is not a folder for the type {name}")
        } else {
            "is not in lore.yaml".to_string()
        };
        Err(format!(
            "{shown} {cause}. Nothing written. Name it under matters in lore.yaml{next}."
        ))
    }

    /// The document and the files that it is the note of, each with its new
    /// name, which must be free.
    fn pairs(&self, document: &Text, texts: &Texts) -> Result<Vec<(String, String)>, String> {
        let targets = Targets::new(&self.tree, self.settings);
        let mut pairs = vec![(self.old.clone(), self.new.clone())];
        for link in document.page.references.iter().filter(|r| is_resource(r)) {
            let Lead::To(Place::Inside(path)) = targets.lead(&document.place, link) else {
                continue;
            };
            let Some(name) = path.as_str().map(str::to_string) else {
                continue;
            };
            let stays = is_page(&TreePath::from(&*name)) || self.settings.is_excluded(&name);
            let new = self.new_name(&name).filter(|new| *new != name);
            if let Some(new) = new.filter(|_| !stays) {
                if !pairs.iter().any(|(old, _)| *old == name) {
                    pairs.push((name, new));
                }
            }
        }
        self.is_shared(&pairs, texts)?;
        for (n, (old, new)) in pairs.iter().enumerate() {
            if pairs[..n].iter().any(|(_, other)| other == new) {
                return Err(format!(
                    "Two files would get the name {new}. Nothing written. Give another name."
                ));
            }
            self.check_is_read(new)?;
            self.is_free(old, new)?;
        }
        Ok(pairs)
    }

    /// Fails if another note needs one of the files in `pairs` that is still in
    /// its old place, also a note that Lore may not write. An excluded one is
    /// not named.
    fn is_shared(&self, pairs: &[(String, String)], texts: &Texts) -> Result<(), String> {
        let refuse = |name: &str, how: &str, text: &Text, why: &str, way: &str| {
            let is_excluded = text.is_locked && matches!(text.place, Place::Inside(_));
            let other = match is_excluded {
                true => "an excluded note",
                false => &*text.shown,
            };
            let next = match self.found.is_some() {
                true => format!("{way}, then run the same command again to finish the move."),
                false => "Resolve that before moving it.".to_string(),
            };
            Err(format!(
                "{name} {how} shared by {} and {other}{why}. Nothing written. {next}",
                self.old
            ))
        };
        let targets = Targets::new(&self.tree, self.settings);
        let olds = pairs.iter().map(|(old, _)| &**old);
        let olds: Vec<&str> = olds.filter(|old| self.tree.has_file(old)).collect();
        // What cannot be read as UTF-8 may still have labels that can.
        let foreign = texts.foreign.iter().map(|(shown, content)| Text {
            page: Page::read(content),
            full: self.root.join(shown),
            shown: shown.clone(),
            place: match self.tree.has_file(shown) {
                true => Place::inside(shown),
                false => Place::Outside(self.root.join(shown)),
            },
            content: content.clone(),
            is_locked: true,
        });
        let foreign: Vec<Text> = foreign.collect();
        for text in texts.read.iter().chain(&foreign) {
            if [&self.old, &self.new].contains(&&text.shown) {
                continue;
            }
            for link in text.page.references.iter().filter(|r| is_resource(r)) {
                let lead = targets.lead(&text.place, link);
                let is_it = |old: &&&str| lead == Lead::To(Place::inside(old));
                if let Some(name) = olds.iter().find(is_it) {
                    let way = "Take the label resource out of that note";
                    return refuse(name, "is", text, "", way);
                }
            }
            // A mere mention of the document counts as a link that breaks.
            let is_file = |old: &&&str| text.is_locked && **old != self.old;
            for name in olds.iter().filter(is_file) {
                if self.unclear_line(text, &[name], false).is_some() {
                    let why = ", whose labels cannot be read";
                    return refuse(name, "may be", text, why, "Repair the labels of that note");
                }
            }
        }
        Ok(())
    }

    /// Checks that nothing has the name `new` yet, in any spelling. The file
    /// `old` does not count, because it goes.
    fn is_free(&self, old: &str, new: &str) -> Result<(), String> {
        let taken = |cause: String| Err(format!("{cause}. Nothing written. Give another name."));
        let mut folder = self.root.clone();
        let mut inside = String::new();
        for part in new.split('/') {
            let is_last = joined(&inside, part) == new;
            let goes = (is_last && folder_of(old) == inside).then(|| file_of(old).as_ref());
            if let Some((other, differ)) = spelling_except(&folder, part.as_ref(), goes) {
                return taken(format!("{new}: {other} exists {differ}"));
            }
            folder.push(part);
            inside = joined(&inside, part);
            if !is_last && folder.exists() && !folder.is_dir() {
                return taken(format!("{inside} is not a folder"));
            }
        }
        // A disk may take the old name for the new one.
        let is_listed = [self.tree.has_file(new), self.tree.has_link(new)];
        let is_there = folder.symlink_metadata().is_ok() && !is_other_spelling(old, new);
        if is_there || is_listed.contains(&true) {
            return taken(format!("{new} exists"));
        }
        Ok(())
    }

    /// The line of labels that nobody can read and that may name a file which
    /// goes.
    fn unclear_line(&self, text: &Text, olds: &[&str], is_document: bool) -> Option<usize> {
        let block = text.page.broken.clone().filter(|_| !is_document)?;
        // A page elsewhere may begin with a line `---` that opens no labels.
        let labels = frontmatter::split(text.content.get(block.start..)?);
        if text.is_locked && matches!(labels, Split::Unterminated) {
            return None;
        }
        let at = may_name(text.content.get(block.clone())?, olds)?;
        Some(line_at(&text.content, block.start + at))
    }

    /// The file as it is now. It must still hold what the plan was made from.
    fn see(&self, full: &Path, content: Option<&str>) -> Result<Seen, String> {
        let seen = look(&self.root, full).map_err(|stopped| stopped.message())?;
        if content.is_some_and(|content| content.as_bytes() != seen.content) {
            return Err(format!(
                "{} changed while Lore was reading. Nothing written. Run the same command again.",
                seen.name
            ));
        }
        Ok(seen)
    }

    /// What there is to say about a file that a person edited since the stop.
    fn edited_since(&self, text: &Text) -> Option<String> {
        let record = self.found.as_ref()?;
        let old = record.checksum(&format!("{}.lore-aside", text.shown))?;
        (checksum(text.content.as_bytes()) != old).then(|| {
            format!(
                "{} was edited since the stop. The edit is kept.",
                text.shown
            )
        })
    }

    /// The symbolic links that lead to a file which goes.
    fn links_on_the_disk(&self, olds: &[&str]) -> Vec<String> {
        let mut links: Vec<String> = Vec::new();
        for old in olds {
            links.extend(self.tree.links_to(old).map(|l| l.display().into_owned()));
        }
        if let Some(top) = self.tree.repository().filter(|top| *top != self.root) {
            for link in walk(top).symlinks {
                let Some(full) = link.as_str().map(|link| top.join(link)) else {
                    continue;
                };
                let to = full.canonicalize().map(|real| self.tree.place_of(&real));
                let is_ours = |place| olds.iter().any(|old| place == Place::inside(old));
                if !full.starts_with(&self.root) && to.is_ok_and(is_ours) {
                    links.push(self.way_from_root(&full));
                }
            }
        }
        links
    }

    /// The places in files that are no Markdown, and whether one of them is
    /// what `lore index` wrote.
    fn mentions_elsewhere(
        &self,
        before: &Targets,
        olds: &[&str],
        mentions: &mut Vec<String>,
        indexes: &mut Vec<String>,
    ) {
        for file in &self.walked.files {
            let shown = file.path.display().into_owned();
            let name = file_of(&shown);
            let is_own = name == UNFINISHED || is_temporary(name) || name.contains(".lore-aside");
            if is_page(&file.path) || is_own || olds.contains(&&*shown) {
                continue;
            }
            let open = self.walked.open(file).ok();
            let content = open.and_then(|open| text_in(open, self.settings.max_file_bytes));
            let Some(content) = content else { continue };
            if content.contains(preview::SCHEMA) {
                continue;
            }
            let place = Place::Inside(file.path.clone());
            let found = before.mentions(&place, &content, olds);
            if !found.is_empty() && is_generated(content.as_bytes()) {
                indexes.push(shown);
                continue;
            }
            let lines: BTreeSet<usize> = found.iter().map(|at| line_at(&content, *at)).collect();
            mentions.extend(lines.iter().map(|line| format!("{shown}:{line}")));
        }
    }

    /// How each file gets its new name. `document` is the document with its new
    /// content, if that differs.
    fn goes(
        &self,
        pairs: &[(String, String)],
        document: Option<(&Text, Option<String>)>,
        may_write: bool,
        before: Before,
    ) -> Result<Vec<Going>, String> {
        let mut goes = Vec::new();
        for (n, (old, new)) in pairs.iter().enumerate() {
            let place = self.root.join(old);
            let is_there = [old, new].map(|name| self.tree.has_file(name));
            let is_one_step =
                |seen: &Seen| is_other_spelling(old, new) && is_same_name(seen, file_of(new));
            let (seen, how) = match (&document, is_there) {
                (Some((text, content)), _) if n == 0 => {
                    let seen = self.see(&place, Some(&text.content))?;
                    let content = content.clone().map(String::into_bytes);
                    let how = match is_one_step(&seen) {
                        true => How::Respell(content),
                        false => How::Copy(content.unwrap_or(seen.content.clone())),
                    };
                    (Some(seen), how)
                }
                (_, [true, false]) => {
                    let seen = self.see(&place, None)?;
                    let how = match is_one_step(&seen) {
                        true => How::Respell(None),
                        false => How::Link,
                    };
                    (Some(seen), how)
                }
                (_, [true, true]) => {
                    let seen = match self.see(&place, None) {
                        Ok(seen) => seen,
                        Err(mut message) => {
                            let same = || file_id(&place) == file_id(&self.root.join(new));
                            let note = self
                                .found
                                .as_ref()
                                .filter(|_| may_write && !same())
                                .and_then(|record| {
                                    write::make_private_own(
                                        &self.root,
                                        Path::new(new),
                                        record.id_of(new),
                                        record.checksum(new),
                                        before,
                                    )
                                });
                            if let Some(note) = note {
                                message.push(' ');
                                message.push_str(&note);
                            }
                            return Err(message);
                        }
                    };
                    let copy = self.see(&self.root.join(new), None)?;
                    if !self.is_recorded(&seen) || !self.is_recorded(&copy) {
                        return Err(self.differ(old, new));
                    }
                    (Some(seen), How::Done)
                }
                (_, [false, true]) => {
                    if !self.is_moved(old, &self.see(&self.root.join(new), None)?) {
                        return Err(format!(
                            "{old} is gone, and {new} is not what the stopped run has written \
                             there. Nothing written. If it is the right file all the same, give \
                             it the name {old}, then run the same command again."
                        ));
                    }
                    (None, How::Done)
                }
                (_, [false, false]) => return Err(self.both_gone(pairs, old, new)),
            };
            goes.push(Going {
                old: old.clone(),
                new: new.clone(),
                seen,
                how,
            });
        }
        Ok(goes)
    }

    /// Whether a file holds what the stopped run wrote or found there.
    fn is_recorded(&self, seen: &Seen) -> bool {
        let sum = self.found.as_ref().and_then(|r| r.checksum(&seen.name));
        sum == Some(&*checksum(&seen.content))
    }

    /// Whether `new` is the file that the stopped run moved from `old`. One
    /// that only got another spelling may still have its old content.
    fn is_moved(&self, old: &str, new: &Seen) -> bool {
        let sum = self.found.as_ref().and_then(|r| r.checksum(old));
        let is_as_before = sum == Some(&*checksum(&new.content));
        self.is_recorded(new) || is_as_before && is_other_spelling(old, &new.name)
    }

    /// The files that the stopped run has written, and those that are not as it
    /// would leave them.
    fn progress(&self) -> (Vec<String>, Vec<String>) {
        let writes = self.found.iter().flat_map(|record| &record.writes);
        let writes = writes.filter(|write| !write.path.ends_with(".lore-aside"));
        let (mut done, mut open) = (Vec::new(), Vec::new());
        for Write { path, checksum, .. } in writes {
            let goes = *path == self.old || self.goes_along(path);
            let is_done = if goes {
                !self.tree.has_file(path)
            } else {
                // Only files that the walk has found are looked at.
                let wanted = TreePath::from(&**path);
                let mut files = self.walked.files.iter();
                let file = files.find(|file| file.path == wanted);
                let limit = self.settings.max_file_bytes.max(MAX_OUTPUT_BYTES);
                let content = file.and_then(|file| {
                    let open = self.walked.open(file).ok()?;
                    read_bounded(&open, limit).ok()
                });
                let sum = content.map(|content| preview::checksum(&content));
                sum.is_some() && sum == *checksum
            };
            let name = match goes {
                true => format!("{path} (removed)"),
                false => path.clone(),
            };
            if is_done { &mut done } else { &mut open }.push(name);
        }
        (done, open)
    }

    fn goes_along(&self, path: &str) -> bool {
        let record = self.found.as_ref();
        let pairs = record.and_then(|record| self.pairs_of(record).ok());
        pairs.is_some_and(|pairs| pairs.iter().any(|(old, _)| old == path))
    }

    fn rest_of(&self, pairs: &[(String, String)]) -> String {
        let (done, open) = self.progress();
        let (old, new) = &pairs[0];
        format!(
            "Finishing the move {old} -> {new} that stopped earlier. Done before: {} of {} files.",
            done.len(),
            done.len() + open.len()
        )
    }

    /// Both files are there and at least one of them is not what the run left.
    fn differ(&self, old: &str, new: &str) -> String {
        let (done, open) = self.progress();
        let list = |names: Vec<String>| match names.is_empty() {
            true => "nothing".to_string(),
            false => names.join(", "),
        };
        format!(
            "{old} and {new} differ now. Nothing removed. Join them by hand into one file, {old}, \
             and remove the other one. Then run the same command again.\nDone: {}\nOpen: {}",
            list(done),
            list(open)
        )
    }

    /// Files in the folders of this run, and in those of the stopped one, that
    /// have a name of Lore's own.
    fn leftovers(&self, pairs: &[(String, String)]) -> Vec<String> {
        let mut folders = BTreeSet::from([""]);
        for (old, new) in pairs {
            folders.insert(folder_of(old));
            // The nearest folder that was there counts for a trial.
            let mut folder = folder_of(new);
            while !folder.is_empty() {
                folders.insert(folder);
                folder = folder_of(folder);
            }
        }
        if let Some(record) = &self.found {
            folders.extend(record.writes.iter().map(|write| folder_of(&write.path)));
        }
        let names = self.walked.files.iter().filter_map(|f| f.path.as_str());
        names
            .filter(|name| folders.contains(folder_of(name)))
            .filter(|name| {
                let is_aside = self.found.is_some() && name.contains(".lore-aside");
                is_temporary(file_of(name)) || is_aside
            })
            .map(str::to_string)
            .collect()
    }

    /// The call that finishes this run if it stops.
    fn call(&self) -> String {
        let here = std::env::current_dir().and_then(|here| here.canonicalize());
        let is_here = here.is_ok_and(|here| here == self.root);
        let name = |name: &str| {
            in_quotes(&match is_here {
                true if name.starts_with('-') || name.starts_with('~') => format!("./{name}"),
                true => name.to_string(),
                false => self.root.join(name).to_string_lossy().into_owned(),
            })
        };
        let leave = if self.leave_broken {
            " --leave-broken"
        } else {
            ""
        };
        let (old, new) = (name(&self.old), name(&self.new));
        format!("lore move {old} {new}{leave} --write")
    }
}

fn is_resource(link: &Reference) -> bool {
    link.kind == Kind::Label("resource")
}

fn cannot_verify(name: &str, cause: &str, next: &str) -> String {
    format!("Cannot verify links in {name}: {cause}. Nothing moved. {next}, then run again.")
}

fn not_searched(name: &str, cause: &str) -> String {
    format!("Not searched for links: {name} ({cause}).")
}

fn line_at(content: &str, at: usize) -> usize {
    content.as_bytes()[..at]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

/// The places in a page that name one of `olds` without being a link.
fn mentioned(before: &Targets, text: &Text, olds: &[&str]) -> Vec<String> {
    let links = &text.page.references;
    let is_label = |r: &&Reference| matches!(r.kind, Kind::Label(_));
    let labels: BTreeSet<usize> = links.iter().filter(is_label).map(|r| r.line).collect();
    let is_in_link = |at: &usize| {
        let mut places = links.iter().filter_map(|link| link.bytes.as_ref());
        places.any(|bytes| bytes.contains(at))
    };
    let found = before.mentions(&text.place, &text.content, olds);
    let lines: BTreeSet<usize> = found
        .into_iter()
        .filter(|at| !is_in_link(at))
        .map(|at| line_at(&text.content, at))
        .filter(|line| !labels.contains(line))
        .collect();
    let place = |line: &usize| format!("{}:{line}", text.shown);
    lines.iter().map(place).collect()
}

/// The content of a file if it is a text. A photo or a scan shows in its first
/// bytes that it is none, and the rest is not read.
fn text_in(mut file: File, limit: u64) -> Option<String> {
    if file.metadata().ok()?.len() > limit {
        return None;
    }
    let mut content = Vec::new();
    file.by_ref()
        .take(1024.min(limit))
        .read_to_end(&mut content)
        .ok()?;
    let is_text = match std::str::from_utf8(&content) {
        Ok(_) => true,
        // The first bytes may end inside a letter.
        Err(e) => e.error_len().is_none(),
    };
    if !is_text || content.contains(&0) {
        return None;
    }
    read_bounded_into(&file, &mut content, limit).ok()?;
    String::from_utf8(content).ok()
}

impl Plan {
    /// The files with their old and new names, and what changes.
    pub fn head(&self, is_done: bool) -> String {
        let old = short(self.goes.iter().map(|going| &*going.old));
        let new = short(self.goes.iter().map(|going| &*going.new));
        let is_one_step = matches!(self.goes[0].how, How::Respell(_));
        let how = if is_one_step { " (one rename)" } else { "" };
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let (links, documents) = (self.lines.len(), self.documents);
        let change = match (is_done, links) {
            (true, _) => "changed",
            (false, 1) => "changes",
            (false, _) => "change",
        };
        let verb = if is_done { "moved" } else { "move" };
        format!(
            "{verb} {old} -> {new}{how}; {links} link{} in {documents} document{} {change}",
            s(links),
            s(documents)
        )
    }

    /// Files with a name of Lore's own that the run did not clear, because
    /// nothing shows that Lore made them.
    pub fn left_over(&self) -> impl Iterator<Item = &String> {
        let is_there = |name: &&String| self.root.join(name).symlink_metadata().is_ok();
        self.leftovers.iter().filter(is_there)
    }

    /// Makes the move, or the rest of it.
    pub fn write(&self) -> Result<(), Stopped> {
        self.write_with(&|_, _| Ok(()))
    }

    fn write_with(&self, before: Before) -> Result<(), Stopped> {
        write::check_write_support(write::Platform::current(), write::WriteKind::MoveOrRemove)?;
        self.may_be_written(before)?;
        let mut record = match &self.found {
            Some(record) if self.has_document => self.go_on(record),
            _ => self.record(),
        };
        // Also the text that names the files made for a moment must hold it.
        record.bind(&self.root);
        self.clear(&record);
        match &self.found {
            None => record.begin_with(&self.root, before)?,
            Some(found) if *found == record => {}
            // A file may have been edited since, so its checksum is noted anew.
            Some(_) => record.renew(&self.root)?,
        }
        let mut done = 0;
        let all = self.steps();
        self.write_all(record, before, &mut done)
            .map_err(|stopped| {
                if done == 0 && !self.is_rest {
                    let _ = Record::end(&self.root);
                    return Stopped {
                        left: Vec::new(),
                        ..stopped
                    };
                }
                let again = "Run the same command again to finish.";
                let next = stopped.next.replace(again, "");
                Stopped {
                    cause: stopped.cause,
                    next: format!("{} {again}", next.trim()).trim().to_string(),
                    done: all[..done].to_vec(),
                    left: all[done..].to_vec(),
                }
            })
    }

    /// The steps of [`Plan::write_all`] by the files that they write.
    fn steps(&self) -> Vec<String> {
        let mut steps = Vec::new();
        for going in self
            .goes
            .iter()
            .rev()
            .filter(|going| going.how != How::Done)
        {
            steps.push(going.new.clone());
        }
        steps.extend(self.changes.iter().map(|change| change.seen.name.clone()));
        if self.has_own_change() {
            steps.push(format!("{} (its own links)", self.goes[0].new));
        }
        for going in self.goes.iter().filter(|going| going.is_removed()) {
            steps.push(format!("{} (removed)", going.old));
        }
        steps
    }

    fn has_own_change(&self) -> bool {
        matches!(self.goes[0].how, How::Respell(Some(_)))
    }

    /// First the new files, the document as the last one, then the links, and
    /// at last the old files go, the document as the first one. So a link leads
    /// to a file at every moment, also one in the old document.
    fn write_all(&self, record: Record, before: Before, done: &mut usize) -> Result<(), Stopped> {
        let record = RefCell::new(record);
        let text = |files: &[Temporary]| {
            let mut record = record.borrow().clone();
            record.temporary = files.to_vec();
            record.to_json()
        };
        let log = Some(&Log {
            root: &self.root,
            name: UNFINISHED,
            text: &text,
        });
        let mut made_files: Vec<_> = (0..self.goes.len()).map(|_| None).collect();
        for (i, going) in self.goes.iter().enumerate().rev() {
            let new = Path::new(&going.new);
            let Some(seen) = &going.seen else { continue };
            match &going.how {
                How::Copy(content) => {
                    let made =
                        write::put(&self.root, new, Source::Like(content, seen), log, before)?;
                    record
                        .borrow_mut()
                        .set_id(&self.root, &going.new, made.id)?;
                    made_files[i] = Some(made);
                }
                How::Link => {
                    let _ = write::put(&self.root, new, Source::Same(seen), log, before)?;
                }
                How::Respell(_) => write::respell(seen, file_of(&going.new), before)?,
                How::Done => continue,
            }
            *done += 1;
        }
        let mut changes = self.changes.clone();
        if let How::Respell(Some(content)) = &self.goes[0].how {
            // Its name is another one by now.
            let seen = look(&self.root, &self.root.join(&self.goes[0].new))?;
            let old = self.goes[0].seen.as_ref().map(|seen| &seen.content);
            if old != Some(&seen.content) {
                return Err(stopped(format!(
                    "{} changed while Lore was writing.",
                    seen.name
                )));
            }
            let content = content.clone();
            changes.push(Replacement { seen, content });
        }
        let replaced = write::replace_noted(&changes, log, before);
        *done += match &replaced {
            Ok(()) => changes.len(),
            Err(stopped) => stopped.done.len(),
        };
        replaced?;
        for (i, going) in self.goes.iter().enumerate() {
            if !going.is_removed() {
                continue;
            }
            if let Some(seen) = &going.seen {
                let confirmed = match &going.how {
                    How::Link => Some(write::confirm_linked(
                        &self.root,
                        Path::new(&going.new),
                        seen,
                        true,
                        before,
                    )?),
                    How::Done if i > 0 => Some(write::confirm_linked(
                        &self.root,
                        Path::new(&going.new),
                        seen,
                        false,
                        before,
                    )?),
                    _ => None,
                };
                write::take_away(seen, confirmed.as_ref(), None, log, before)?;
                *done += 1;
                if let (Some(made), How::Copy(content)) = (&made_files[i], &going.how) {
                    write::give_rights(
                        &self.root,
                        Path::new(&going.new),
                        made,
                        content,
                        seen,
                        before,
                    )?;
                }
            }
        }
        before(Step::End, UNFINISHED)
            .map_err(|e| stopped(format!("Could not remove {UNFINISHED}: {}.", e.kind())))?;
        Record::end(&self.root)
    }

    /// Finds out, before the first write, whether every step will work.
    fn may_be_written(&self, before: Before) -> Result<(), Stopped> {
        let going = self.goes.iter().filter_map(|going| going.seen.as_ref());
        let changed = self.changes.iter().map(|change| &change.seen);
        let mut folders = BTreeSet::from([PathBuf::new()]);
        let going = going.map(|seen| (seen, write::may_move(seen)));
        let changed = changed.map(|seen| (seen, write::may_replace(seen)));
        for (seen, may) in going.chain(changed) {
            may?;
            write::compare(seen)?;
            folders.insert(PathBuf::from(folder_of(&seen.name)));
        }
        let mut places = Vec::new();
        for going in &self.goes {
            let mut folder = Path::new(folder_of(&going.new));
            while !self.root.join(folder).is_dir() {
                folder = folder.parent().unwrap_or(Path::new(""));
            }
            folders.insert(folder.to_path_buf());
            places.push((going, folder));
        }
        for folder in &folders {
            write::may_write_into(&self.root, folder)?;
        }
        for (going, folder) in places {
            let seen = match (&going.how, &going.seen) {
                (How::Copy(_), _) => None,
                (How::Link, Some(seen)) => Some(seen),
                _ => continue,
            };
            write::may_link(&self.root, folder, seen, &going.new, before)?;
        }
        Ok(())
    }

    /// What this run means to do.
    fn record(&self) -> Record {
        // What an earlier run has moved already stays in the record. Without
        // the old name nobody would know that the links to it are to change.
        let found = self.found.iter().flat_map(|record| &record.writes);
        let is_moved = |path: &str| {
            let mut goes = self.goes.iter().filter(|going| going.seen.is_none());
            goes.any(|going| [&going.old, &going.new].iter().any(|name| *name == path))
        };
        let mut writes: Vec<Write> = found.filter(|w| is_moved(&w.path)).cloned().collect();
        let mut note = |path: &str, content: &[u8]| {
            writes.push(Write {
                path: path.to_string(),
                is_written: false,
                checksum: Some(checksum(content)),
                id: self.found.as_ref().and_then(|found| found.id_of(path)),
            })
        };
        for going in self.goes.iter().filter(|going| going.seen.is_some()) {
            let old = going.seen.as_ref().map_or(&[][..], |seen| &seen.content);
            match &going.how {
                How::Copy(content) | How::Respell(Some(content)) => note(&going.new, content),
                _ => note(&going.new, old),
            }
        }
        for Replacement { seen, content } in &self.changes {
            note(&seen.name, content);
            note(&format!("{}.lore-aside", seen.name), &seen.content);
        }
        for going in &self.goes {
            if let Some(seen) = &going.seen {
                note(&going.old, &seen.content);
            }
        }
        if let (true, Some(seen)) = (self.has_own_change(), &self.goes[0].seen) {
            note(&format!("{}.lore-aside", self.goes[0].new), &seen.content);
        }
        let names = [&*self.goes[0].old, &*self.goes[0].new];
        let mut record = Record::new("move", &names, self.call.clone(), Vec::new());
        record.writes = writes;
        record.allowed = self.allowed.clone();
        record
    }

    /// The record of the stopped run, with what is new since: the files that
    /// go along only now, and the links that this call may break.
    fn go_on(&self, found: &Record) -> Record {
        let mut record = found.clone();
        record.allowed = self.allowed.clone();
        record.temporary = Vec::new(); // They are cleared.
        for going in self.goes.iter().filter(|going| going.how == How::Link) {
            let Some(seen) = &going.seen else { continue };
            for write in &mut record.writes {
                if write.path == going.old || write.path == going.new {
                    write.checksum = Some(checksum(&seen.content));
                }
            }
        }
        record
    }

    /// Removes what a stopped run has left.
    fn clear(&self, record: &Record) {
        let mut known: Vec<&[u8]> = Vec::new();
        for change in &self.changes {
            known.extend([&*change.content, &*change.seen.content]);
        }
        for going in &self.goes {
            known.extend(going.seen.as_ref().map(|seen| &*seen.content));
            if let How::Copy(content) | How::Respell(Some(content)) = &going.how {
                known.push(content);
            }
        }
        let found = self.found.as_ref();
        let may_go = |name: &str, content: &[u8]| {
            let folder = folder_of(name);
            let sum = checksum(content);
            let in_folder = |path: &str| folder_of(path) == folder;
            let is_going = self.goes.iter().any(|going| {
                in_folder(&going.old)
                    && (going.seen.as_ref().is_some_and(|s| s.content == content)
                        || found.and_then(|f| f.checksum(&going.old)) == Some(&*sum))
            });
            let is_change = self.changes.iter().any(|c| {
                in_folder(&c.seen.name) && (c.seen.content == content || c.content == content)
            });
            let is_written = found.is_some_and(|f| {
                f.writes
                    .iter()
                    .any(|w| in_folder(&w.path) && w.checksum.as_deref() == Some(&*sum))
            });
            is_going || is_change || is_written
        };
        record.clear(&self.root, &self.leftovers, found, &known, &may_go);
    }
}

impl Going {
    /// Whether the old name still has to go.
    fn is_removed(&self) -> bool {
        self.seen.is_some() && !matches!(self.how, How::Respell(_))
    }
}

fn stopped(cause: String) -> Stopped {
    Stopped {
        cause,
        next: "Run the same command again to finish.".to_string(),
        done: Vec::new(),
        left: Vec::new(),
    }
}

/// The names of the document and of the files with it. One in the folder of the
/// document is given without it.
fn short<'a>(mut names: impl Iterator<Item = &'a str>) -> String {
    let first = names.next().unwrap_or_default();
    let mut all = vec![first];
    for name in names {
        let is_beside = folder_of(name) == folder_of(first);
        all.push(if is_beside { file_of(name) } else { name });
    }
    all.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outputs::FileId;
    use std::cell::Cell;
    use std::fs;
    use std::io::{self, ErrorKind};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::OnceLock;

    const SETTINGS: &str = "exclude: [\"shut/**\"]\ntypes:\n  note: {folder: notes}\n";
    const OLD: &str = "notes/Plan.md";
    const NEW: &str = "notes/idea.md";
    /// The same letters. Many disks take this name for the old one.
    const SMALL: &str = "notes/plan.md";
    const NOTE: &str = "---\ntype: note\nresource: [Plan.pdf, back.jpg]\n---\n[a](Plan.md#x)\n";
    const FILES: [(&str, &str); 7] = [
        ("lore.yaml", SETTINGS),
        (OLD, NOTE),
        ("notes/Plan.pdf", "paper"),
        ("notes/back.jpg", "photo"),
        ("a.md", "[a](notes/Plan.md) and [b](notes/Plan.pdf)\n"),
        (
            "b.md",
            "---\nabout: notes/Plan.md\n---\n[a](/notes/Plan.md)\n",
        ),
        ("other.md", "[a](a.md)\n"),
    ];

    type Files = BTreeMap<String, String>;

    /// See [`Scratch::stop`].
    const OWN: FileId = Some((0, 0));

    /// A folder for one test, removed at its end.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Scratch {
        fn with<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Scratch {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let time = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
            let name = format!("lore-move-{}-{time}-{n}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir(&folder).unwrap(); // fails if the folder exists
            let scratch = Scratch(folder.canonicalize().unwrap());
            for (name, text) in files {
                scratch.put(name, text);
            }
            scratch
        }

        fn new() -> Scratch {
            Scratch::with(FILES)
        }

        /// The files of a [`Scratch::stop`], each a new one on the disk.
        fn of(files: &Files) -> Scratch {
            let scratch = Scratch::with(files.iter().map(|(name, text)| (&**name, &**text)));
            // A record counts only in the folder that it names.
            for (name, text) in files {
                if let Some(mut record) = Record::from_json(text.as_bytes()) {
                    record.call = scratch.call(&record.names);
                    record.bind(&scratch.0);
                    scratch.put(name, &record.to_json());
                }
            }
            scratch.note_anew(|now, noted| match noted == OWN {
                true => now,
                false => noted,
            });
            scratch
        }

        /// The call that moves the first of these names to the second one.
        fn call<T: AsRef<str>>(&self, names: &[T]) -> String {
            let whole = |name: &T| in_quotes(&self.0.join(name.as_ref()).to_string_lossy());
            format!(
                "lore move {} {} --write",
                whole(&names[0]),
                whole(&names[1])
            )
        }

        /// Changes the identities in the record, each with the one that the
        /// file has now.
        fn note_anew(&self, id: impl Fn(FileId, FileId) -> FileId) {
            let Ok(text) = fs::read(self.0.join(UNFINISHED)) else {
                return;
            };
            let mut record = Record::from_json(&text).unwrap();
            for file in &mut record.temporary {
                file.id = id(file_id(&self.0.join(&file.path)), file.id);
            }
            for write in &mut record.writes {
                if write.id.is_some() {
                    write.id = id(file_id(&self.0.join(&write.path)), write.id);
                }
            }
            self.put(UNFINISHED, &record.to_json());
        }

        /// What a stop at this moment leaves. In the record stands [`OWN`] for
        /// the identity of a file that it names and that is still that file.
        fn stop(&self) -> Files {
            let mut files = self.files();
            if let Some(text) = files.get_mut(UNFINISHED) {
                let mut record = Record::from_json(text.as_bytes()).unwrap();
                for file in &mut record.temporary {
                    let is_own = file_id(&self.0.join(&file.path)) == file.id;
                    file.id = if is_own { OWN } else { Some((0, 1)) };
                }
                for write in &mut record.writes {
                    if write.id.is_some() {
                        let is_own = file_id(&self.0.join(&write.path)) == write.id;
                        write.id = if is_own { OWN } else { Some((0, 1)) };
                    }
                }
                *text = record.to_json();
            }
            files
        }

        fn put(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// All files with their texts, also those of Lore's own.
        fn files(&self) -> Files {
            let files = walk(&self.0).files.into_iter();
            files
                .map(|file| {
                    let text = fs::read_to_string(&file.full).unwrap();
                    (file.path.as_str().unwrap().to_string(), text)
                })
                .collect()
        }

        fn plan(&self, new: &str) -> Result<Plan, String> {
            self.plan_with(new, false)
        }

        fn plan_with(&self, new: &str, leave_broken: bool) -> Result<Plan, String> {
            self.plan_by(SETTINGS, new, leave_broken)
        }

        fn plan_by(&self, rules: &str, new: &str, leave_broken: bool) -> Result<Plan, String> {
            self.plan_by_with(rules, new, leave_broken, &|_, _| Ok(()))
        }

        fn plan_by_with(
            &self,
            rules: &str,
            new: &str,
            leave_broken: bool,
            before: Before,
        ) -> Result<Plan, String> {
            let wish = Wish {
                old: &self.0.join(OLD),
                new: &self.0.join(new),
                leave_broken,
                write: true,
            };
            let settings = Config::parse(rules).unwrap();
            plan_with(&self.0, &settings, &wish, None, before)
        }

        fn write(&self, new: &str) -> Result<(), String> {
            self.plan(new)?.write().map_err(|stopped| stopped.message())
        }
    }

    /// The files after the whole move to `new`.
    fn moved(new: &str) -> Files {
        let file = file_of(new);
        let stem = file.trim_end_matches(".md");
        let in_text = |text: &str| {
            text.replace("Plan.md", file)
                .replace("Plan.pdf", &format!("{stem}.pdf"))
        };
        let all = FILES.iter();
        all.map(|(name, text)| (in_text(name), in_text(text)))
            .collect()
    }

    type Stops = Vec<(Step, String, Files)>;

    /// The files before each step of a move to `new`, so what a stop there
    /// leaves behind. One run for all tests, because each write waits for the
    /// disk.
    fn before_each_step(new: &str) -> &'static Stops {
        static STOPS: [OnceLock<Stops>; 2] = [OnceLock::new(), OnceLock::new()];
        STOPS[usize::from(new == NEW)].get_or_init(|| run_and_look(new))
    }

    fn run_and_look(new: &str) -> Stops {
        let scratch = Scratch::new();
        let stops = RefCell::new(Vec::new());
        let look = |step: Step, name: &str| {
            let mut stops = stops.borrow_mut();
            stops.push((step, name.to_string(), scratch.stop()));
            Ok(())
        };
        scratch.plan(new).unwrap().write_with(&look).unwrap();
        assert_eq!(scratch.files(), moved(new));
        stops.into_inner()
    }

    /// Whether each link in the files that Lore writes leads to its exact old
    /// or new target, never to `Lead::NoFile` or an unrelated existing file.
    fn all_links_lead(scratch: &Scratch, new: &str) -> bool {
        let settings = Config::parse(SETTINGS).unwrap();
        let leads_of = |files: &Files| -> BTreeMap<String, Vec<Lead>> {
            let view = Scratch::with(files.iter().map(|(k, v)| (&**k, &**v)));
            let walked = walk(&view.0);
            let tree = Tree::new(&view.0, &walked);
            let targets = Targets::new(&tree, &settings);
            files
                .iter()
                .filter(|(name, _)| is_page(&TreePath::from(name.as_str())))
                .map(|(name, text)| {
                    let from = Place::inside(name);
                    let leads = Page::read(text)
                        .references
                        .iter()
                        .map(|link| targets.lead(&from, link))
                        .collect();
                    (name.clone(), leads)
                })
                .collect()
        };
        let initial: Files = FILES
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let before = leads_of(&initial);
        let after = leads_of(&moved(new));

        let walked = walk(&scratch.0);
        let tree = Tree::new(&scratch.0, &walked);
        let targets = Targets::new(&tree, &settings);
        scratch.files().iter().all(|(name, text)| {
            let from = Place::inside(name);
            if !is_page(&TreePath::from(&**name)) {
                return true;
            }
            let old_name = if name == new { OLD } else { name.as_str() };
            let new_name = if name == OLD { new } else { name.as_str() };
            let (Some(old_leads), Some(new_leads)) = (before.get(old_name), after.get(new_name))
            else {
                return false;
            };
            let refs = Page::read(text).references;
            if refs.len() != old_leads.len() || refs.len() != new_leads.len() {
                return false;
            }
            refs.iter().enumerate().all(|(i, link)| {
                let lead = targets.lead(&from, link);
                matches!(lead, Lead::To(_)) && (lead == old_leads[i] || lead == new_leads[i])
            })
        })
    }

    fn a_stop_at_every_step_is_finished(new: &str, at_least: usize) {
        let whole = moved(new);
        let stops = before_each_step(new);
        assert!(stops.len() >= at_least, "only {} steps", stops.len());
        for (step, name, files) in stops {
            let at = format!("{step:?} of {name}");
            // Every text is there, whole, in its old or its new form.
            for (old, text) in FILES {
                let is_old = files.get(old).is_some_and(|now| now == text);
                let is_new = whole.iter().any(|(new, text)| files.get(new) == Some(text));
                assert!(is_old || is_new, "{at}: {old}");
            }
            let scratch = Scratch::of(files);
            // A new document in one step still has its own links to the old
            // name, which the same disk opens.
            assert!(new == SMALL || all_links_lead(&scratch, new), "{at}");
            let plan = scratch.plan(new).unwrap_or_else(|e| panic!("{at}: {e}"));
            let written = plan.write().map_err(|stopped| stopped.message());
            written.unwrap_or_else(|e| panic!("{at}: {e}"));
            // Before the record is there, an empty file could be anybody's.
            let is_empty = |(name, text): &(&String, &String)| {
                is_temporary(file_of(name)) && text.is_empty() && !files.contains_key(UNFINISHED)
            };
            let empty: Vec<_> = files.iter().filter(is_empty).collect();
            assert!(plan.left_over().eq(empty.iter().map(|(name, _)| *name)));
            let mut expected = whole.clone();
            expected.extend(empty.iter().map(|(a, b)| (a.to_string(), b.to_string())));
            assert_eq!(scratch.files(), expected, "{at}");
        }
    }

    #[test]
    fn move_8_and_g25_a_stop_at_every_step_is_finished() {
        a_stop_at_every_step_is_finished(NEW, 20);
    }

    #[test]
    fn move_26_a_stop_while_the_capitals_change_is_finished() {
        a_stop_at_every_step_is_finished(SMALL, 14);
    }

    #[test]
    fn move_8_a_step_that_fails_stops_the_run_and_the_same_call_finishes() {
        for new in [NEW, SMALL] {
            let whole = moved(new);
            for n in 0..before_each_step(new).len() {
                let scratch = Scratch::new();
                let count = Cell::new(0);
                let fails = |_: Step, _: &str| {
                    count.set(count.get() + 1);
                    match count.get() == n + 1 {
                        true => Err(io::Error::from(ErrorKind::StorageFull)),
                        false => Ok(()),
                    }
                };
                let written = scratch.plan(new).unwrap().write_with(&fails);
                if let Err(stopped) = written {
                    let is_untouched = scratch.files() == Scratch::new().files();
                    let message = stopped.message();
                    assert_eq!(
                        message.contains("Nothing written."),
                        is_untouched,
                        "{message}"
                    );
                    scratch.write(new).unwrap_or_else(|e| panic!("{n}: {e}"));
                }
                assert_eq!(scratch.files(), whole, "{new}, step {n}");
            }
        }
    }

    /// A run that stops before this step.
    fn stops_before(step: Step, name: &str) -> impl Fn(Step, &str) -> io::Result<()> + '_ {
        move |now, file| match now == step && file == name {
            true => Err(io::Error::from(ErrorKind::StorageFull)),
            false => Ok(()),
        }
    }

    #[test]
    fn move_8_and_26_a_run_that_stops_twice_is_finished() {
        for new in [NEW, SMALL] {
            let whole = moved(new);
            for (step, name, files) in before_each_step(new) {
                let first = format!("{new}: {step:?} of {name}");
                // Until the document is written, a second run notes anew what
                // it means to do. Later ones differ in nothing.
                if files.contains_key(new) || !files.contains_key(UNFINISHED) {
                    continue;
                }
                for n in 0.. {
                    let scratch = Scratch::of(files);
                    let count = Cell::new(0);
                    let fails = |_: Step, _: &str| {
                        count.set(count.get() + 1);
                        match count.get() == n + 1 {
                            true => Err(io::Error::from(ErrorKind::StorageFull)),
                            false => Ok(()),
                        }
                    };
                    let _ = scratch.plan(new).unwrap().write_with(&fails);
                    if count.get() <= n {
                        break;
                    }
                    if scratch.files() != whole {
                        let done = scratch.write(new);
                        done.unwrap_or_else(|e| panic!("{first}, then {n}: {e}"));
                    }
                    assert_eq!(scratch.files(), whole, "{first}, then {n}");
                }
            }
        }
    }

    #[test]
    fn move_26_every_kind_of_link_in_the_document_itself_is_corrected_after_a_stop() {
        let links = |name: &str| {
            format!(
                "---\ntype: note\nabout: {name}.md\n---\n[a]({name}.md) [b](./{name}.md#x) \
                 [c](/notes/{name}.md) [d](<{name}.md>) [e][e] <a href=\"{name}.md\">f</a>\n\n\
                 [e]: {name}.md\n"
            )
        };
        let scratch = Scratch::with([("lore.yaml", SETTINGS), (OLD, &links("Plan"))]);
        let stops = stops_before(Step::Exchange, SMALL);
        let stopped = scratch.plan(SMALL).unwrap().write_with(&stops);
        if stopped.is_ok() {
            assert_eq!(scratch.files()[SMALL], links("plan"));
            return; // The disk takes the two names for two files.
        }
        assert_eq!(scratch.files()[SMALL], links("Plan"));
        scratch.write(SMALL).unwrap();
        assert_eq!(scratch.files()[SMALL], links("plan"));
    }

    #[test]
    fn a_file_that_is_not_the_one_of_the_run_is_not_taken_for_it() {
        for (old, new) in [(OLD, NEW), ("notes/Plan.pdf", "notes/idea.pdf")] {
            let scratch = stopped_at(Step::Exchange, "b.md");
            fs::remove_file(scratch.0.join(old)).unwrap();
            scratch.put(new, "other");
            let before = scratch.files();
            assert_eq!(
                scratch.write(NEW).unwrap_err(),
                format!(
                    "{old} is gone, and {new} is not what the stopped run has written there. \
                     Nothing written. If it is the right file all the same, give it the name \
                     {old}, then run the same command again."
                )
            );
            assert_eq!(scratch.files(), before);
            // The way that the message names, with one more stop.
            fs::rename(scratch.0.join(new), scratch.0.join(old)).unwrap();
            let stops = stops_before(Step::Exchange, "b.md");
            let plan = scratch.plan(NEW).unwrap();
            plan.write_with(&stops).unwrap_err();
            scratch.write(NEW).unwrap();
            let mut whole = moved(NEW);
            whole.insert(new.to_string(), "other".to_string());
            assert_eq!(scratch.files(), whole);
        }
    }

    #[test]
    fn a_file_that_cannot_get_its_name_in_one_step_stops_the_move_before_it_begins() {
        let scratch = Scratch::new();
        // As if `notes/2026/` were on another disk for this one file. The
        // photo goes before it.
        let other_disk = |step: Step, name: &str| match (step, name) {
            (Step::Link, "notes/2026/idea.pdf") => Err(io::Error::from(ErrorKind::CrossesDevices)),
            _ => Ok(()),
        };
        let plan = scratch.plan("notes/2026/idea.md").unwrap();
        assert_eq!(
            plan.write_with(&other_disk).unwrap_err().message(),
            "notes/Plan.pdf and notes/2026/idea.pdf would lie on two disks, and Lore moves a file \
             only on its own. Nothing written. Give a name on the same disk."
        );
        assert_eq!(scratch.files(), Scratch::new().files());
        assert!(!scratch.0.join("notes/2026").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_that_nobody_may_remove_stops_the_move_before_it_begins() {
        let scratch = Scratch::new();
        let paper = scratch.0.join("notes/Plan.pdf");
        let list = |change: &[&str]| {
            let mut command = std::process::Command::new("/bin/chmod");
            let done = command.args(change).arg(&paper).status();
            assert!(done.unwrap().success());
        };
        list(&["+a", "group:everyone deny delete"]);
        let written = scratch.write(NEW);
        let files = scratch.files();
        if paper.exists() {
            list(&["-N"]);
        }
        let message = written.unwrap_err();
        let rest = message
            .strip_prefix("notes/Plan.pdf has an access list that forbids to move it. ")
            .unwrap_or_else(|| panic!("{message}"));
        let is_copy = rest.starts_with("Its copy ");
        let is_copies = rest.starts_with("Its copies ");
        assert!(
            (is_copy || is_copies) && rest.contains("Nothing written."),
            "{message}"
        );
        let temps: Vec<_> = files
            .keys()
            .filter(|name| is_temporary(file_of(name)))
            .collect();
        assert!(
            if is_copy {
                temps.len() == 1
            } else {
                temps.len() >= 2
            },
            "{temps:?}: {message}"
        );
        for name in &temps {
            assert!(message.contains(name.as_str()), "{name}: {message}");
            let unlocked = std::process::Command::new("/bin/chmod")
                .arg("-N")
                .arg(scratch.0.join(name))
                .status();
            assert!(unlocked.unwrap().success());
        }
        let before = Scratch::new().files();
        assert_eq!(files.len(), before.len() + temps.len());
        for (name, text) in before {
            assert_eq!(files.get(&name), Some(&text), "{name}");
        }
    }

    #[test]
    fn a_link_that_would_break_and_is_new_since_the_stop_is_asked_about() {
        let first = "[a](../notes/Plan.md)\n";
        let scratch = Scratch::new();
        scratch.put("shut/a.md", first);
        let stops = stops_before(Step::Exchange, "b.md");
        let plan = scratch.plan_with(NEW, true).unwrap();
        plan.write_with(&stops).unwrap_err();
        let refused = |place: &str| {
            format!(
                "1 link would break and Lore may not change it: {place}. It is new since the run \
                 stopped. Nothing written. To finish all the same, add --leave-broken."
            )
        };
        // One more in the same file, and one in another file.
        let second = "[a](../notes/Plan.md)\n\n[b](../notes/Plan.pdf)\n";
        for (file, text, place) in [
            ("shut/a.md", second, "shut/a.md:3"),
            ("shut/b.md", first, "shut/b.md:1"),
        ] {
            scratch.put(file, text);
            let before = scratch.files();
            assert_eq!(scratch.write(NEW).unwrap_err(), refused(place));
            assert_eq!(scratch.files(), before);
            scratch.put("shut/a.md", first);
        }
        // Allowed once more, it stays allowed after a second stop.
        let plan = scratch.plan_with(NEW, true).unwrap();
        plan.write_with(&stops).unwrap_err();
        let plan = scratch.plan(NEW).unwrap();
        assert_eq!(plan.broken, ["shut/a.md:1", "shut/b.md:1"]);
        plan.write().unwrap();
        let mut whole = moved(NEW);
        whole.insert("shut/a.md".to_string(), first.to_string());
        whole.insert("shut/b.md".to_string(), first.to_string());
        assert_eq!(scratch.files(), whole);
    }

    #[test]
    fn move_12_a_disk_without_hard_links_is_refused() {
        let scratch = Scratch::new();
        let no_links = |step: Step, _: &str| match step {
            Step::Link => Err(io::Error::from(ErrorKind::Unsupported)),
            _ => Ok(()),
        };
        let stopped = scratch.plan(NEW).unwrap().write_with(&no_links);
        assert_eq!(
            stopped.unwrap_err().message(),
            "This disk cannot protect a new file from being overwritten. Nothing written."
        );
        assert_eq!(scratch.files(), Scratch::new().files());
    }

    /// What a run to `NEW` leaves that stops before this step.
    fn stopped_at(step: Step, name: &str) -> Scratch {
        let stops = before_each_step(NEW);
        let mut stops = stops.iter();
        let stop = stops.find(|(s, n, _)| *s == step && n == name);
        Scratch::of(&stop.expect("a step").2)
    }

    #[test]
    fn g20_the_same_call_says_what_it_finishes() {
        let scratch = stopped_at(Step::Exchange, "b.md");
        let plan = scratch.plan(NEW).unwrap();
        assert_eq!(
            plan.notes,
            [
                "Finishing the move notes/Plan.md -> notes/idea.md that stopped earlier. Done \
              before: 3 of 6 files."
            ]
        );
        assert_eq!(plan.documents, 1);
    }

    #[test]
    fn g23_a_document_edited_since_the_stop_is_not_removed() {
        for edited in [&[OLD][..], &[NEW], &[OLD, NEW], &["notes/idea.pdf"]] {
            let scratch = stopped_at(Step::Exchange, "b.md");
            for name in edited {
                scratch.put(name, "mine");
            }
            let before = scratch.files();
            let message = scratch.write(NEW).unwrap_err();
            let start = "notes/Plan.md and notes/idea.md differ now. Nothing removed. Join them \
                         by hand into one file, notes/Plan.md, and remove the other one. Then run \
                         the same command again.\nDone: ";
            let start = match edited {
                ["notes/idea.pdf"] => start.replace(".md", ".pdf"),
                _ => start.to_string(),
            };
            assert!(message.starts_with(&start), "{message}");
            let open = "b.md, notes/Plan.md (removed), notes/Plan.pdf (removed)";
            assert!(message.ends_with(open), "{message}");
            assert_eq!(scratch.files(), before);
        }
        // Joined by hand into the old one, the move goes on. A new one alone
        // could be any file: `a_file_that_is_not_the_one_of_the_run_...`.
        let scratch = stopped_at(Step::Exchange, "b.md");
        scratch.put(OLD, "mine");
        fs::remove_file(scratch.0.join(NEW)).unwrap();
        scratch.write(NEW).unwrap();
        let mut whole = moved(NEW);
        whole.insert(NEW.to_string(), "mine".to_string());
        assert_eq!(scratch.files(), whole);
    }

    #[test]
    fn g24_an_edit_of_the_document_before_its_copy_is_kept() {
        let scratch = stopped_at(Step::Fill, NEW);
        assert!(scratch.files().contains_key("notes/idea.pdf"));
        let text = format!("{NOTE}Mine.\n");
        scratch.put(OLD, &text);
        // It stops once more, behind the copy.
        let stops = |step: Step, name: &str| match (step, name) {
            (Step::Exchange, "a.md") => Err(io::Error::from(ErrorKind::StorageFull)),
            _ => Ok(()),
        };
        let plan = scratch.plan(NEW).unwrap();
        plan.write_with(&stops).unwrap_err();
        assert!(scratch.files().contains_key(NEW) && scratch.files().contains_key(OLD));
        scratch.write(NEW).unwrap();
        let mut whole = moved(NEW);
        whole.get_mut(NEW).unwrap().push_str("Mine.\n");
        assert_eq!(scratch.files(), whole);
    }

    #[test]
    fn g24_an_edit_of_a_file_with_a_link_is_kept() {
        let scratch = stopped_at(Step::Exchange, "b.md");
        let text = "---\nabout: notes/Plan.md\n---\nMine.\n[a](/notes/Plan.md)\n";
        scratch.put("b.md", text);
        let plan = scratch.plan(NEW).unwrap();
        assert_eq!(
            plan.notes[1],
            "b.md was edited since the stop. The edit is kept."
        );
        plan.write().unwrap();
        let mut whole = moved(NEW);
        whole.insert("b.md".to_string(), text.replace("Plan.md", "idea.md"));
        assert_eq!(scratch.files(), whole);
    }

    #[test]
    fn g25_a_leftover_that_the_record_does_not_name_stays() {
        let scratch = stopped_at(Step::Exchange, "b.md");
        // Also with a text that this run writes.
        let whole = &moved(NEW)["b.md"];
        scratch.put(".lore-7-0.tmp", whole);
        scratch.put(".lore-7-2.tmp", &whole[..9]);
        scratch.put("notes/.lore-7-1.tmp", "mine");
        scratch.put("notes/x.lore-aside", "mine");
        let plan = scratch.plan(NEW).unwrap();
        plan.write().unwrap();
        let left = [
            ".lore-7-0.tmp",
            ".lore-7-2.tmp",
            "notes/.lore-7-1.tmp",
            "notes/x.lore-aside",
        ];
        assert_eq!(plan.left_over().collect::<Vec<_>>(), left);
    }

    #[test]
    fn g25_an_empty_file_that_lore_cannot_show_to_be_its_own_stays() {
        let foreign = [".lore-123-0.tmp", "notes/.lore-123-0.tmp"];
        let fresh = Scratch::new();
        let resumed = stopped_at(Step::Fill, "b.md");
        for scratch in [&fresh, &resumed] {
            foreign.iter().for_each(|name| scratch.put(name, ""));
            let plan = scratch.plan(NEW).unwrap();
            plan.write().unwrap();
            assert_eq!(plan.left_over().collect::<Vec<_>>(), foreign);
            let mut whole = moved(NEW);
            whole.extend(foreign.map(|name| (name.to_string(), String::new())));
            assert_eq!(scratch.files(), whole);
        }
    }

    /// The name alone does not count, because another file may have it by now.
    #[test]
    fn g25_a_half_filled_file_goes_if_the_record_holds_its_identity() {
        for is_own in [true, false] {
            let scratch = stopped_at(Step::Fill, "b.md");
            let text = &scratch.files()[UNFINISHED];
            let record = Record::from_json(text.as_bytes()).unwrap();
            // Those for `a.md` and `b.md`.
            assert_eq!(record.temporary.len(), 2);
            for file in &record.temporary {
                fs::write(scratch.0.join(&file.path), &moved(NEW)["b.md"][..9]).unwrap();
                assert_eq!(file_id(&scratch.0.join(&file.path)), file.id);
            }
            if !is_own {
                scratch.note_anew(|_, noted| noted.map(|(device, file)| (device, file + 1)));
            }
            let plan = scratch.plan(NEW).unwrap();
            plan.write().unwrap();
            let left = plan.left_over().count();
            assert_eq!(left, if is_own { 0 } else { 2 });
        }
    }

    /// The identity alone does not count either, because somebody may have
    /// written into the file.
    #[test]
    fn g25_a_file_with_a_known_identity_and_another_text_stays() {
        let (new, old) = (&moved(NEW)["b.md"], FILES[5].1);
        for (text, goes) in [
            ("", true),
            (&new[..9], true),
            (new, true),
            // The attributes of the old document come with its text.
            (&old[..old.len() - 3], true),
            (old, true),
            ("mine", false),
            (&format!("{new}mine"), false),
        ] {
            let scratch = stopped_at(Step::Fill, "b.md");
            let record = Record::from_json(scratch.files()[UNFINISHED].as_bytes()).unwrap();
            let name = &record.temporary[1].path;
            fs::write(scratch.0.join(name), text).unwrap();
            let plan = scratch.plan(NEW).unwrap();
            plan.write().unwrap();
            let left: Vec<_> = plan.left_over().collect();
            assert_eq!(left.is_empty(), goes, "{text}");
            let mut whole = moved(NEW);
            if !goes {
                assert_eq!(left, [name]);
                whole.insert(name.clone(), text.to_string());
            }
            assert_eq!(scratch.files(), whole, "{text}");
        }
    }

    #[test]
    fn a_new_place_that_is_excluded_since_the_stop_is_refused() {
        let new = "notes/2026/idea.md";
        let whole = Scratch::new();
        whole.write(new).unwrap();
        for file in ["notes/2026/idea.pdf", new] {
            let scratch = Scratch::new();
            // The photo is moved, the paper and the document are not.
            let stops = stops_before(Step::Fill, "notes/2026/idea.pdf");
            let plan = scratch.plan(new).unwrap();
            plan.write_with(&stops).unwrap_err();
            let before = scratch.files();
            assert!(before.contains_key("notes/2026/back.jpg"));
            let rules = |name: &str| SETTINGS.replace("[", &format!("[\"{name}\", "));
            let refused = scratch.plan_by(&rules(file), new, true);
            assert_eq!(
                refused.unwrap_err(),
                format!(
                    "{file} is excluded in lore.yaml. Nothing written. The move stopped before \
                     this file had its new place. Take it off exclude until the move is \
                     finished, then run the same command again."
                )
            );
            assert_eq!(scratch.files(), before);
            // What lies there already does not stop the rest.
            let is_there = scratch.plan_by(&rules("notes/2026/back.jpg"), new, false);
            is_there.unwrap();
            // The way that the message names.
            scratch.write(new).unwrap();
            assert_eq!(scratch.files(), whole.files());
        }
    }

    #[test]
    fn a_stopped_move_into_git_can_be_given_up() {
        let scratch = Scratch::new();
        let new = ".git/idea.md";
        let call = scratch.call(&[OLD, new]);
        let mut record = Record::new("move", &[OLD, new], call, Vec::new());
        record.bind(&scratch.0);
        scratch.put(UNFINISHED, &record.to_json());
        assert_eq!(
            scratch.write(new).unwrap_err(),
            ".git/idea.md would lie in a folder .git, which Lore never reads. Nothing written. \
             Every file is still in its old place. Remove .lore-unfinished.json, then give \
             another name."
        );
        fs::remove_file(scratch.0.join(UNFINISHED)).unwrap();
        scratch.write(NEW).unwrap();
        assert_eq!(scratch.files(), moved(NEW));
    }

    #[test]
    fn a_file_that_a_note_shares_since_the_stop_is_not_taken_away() {
        const LABEL: &str = "Take the label resource out of that note";
        const REPAIR: &str = "Repair the labels of that note";
        let excluded = "---\nresource: ../notes/Plan.pdf\n---\n";
        let unclear = "---\nresource: ../notes/Plan.pdf\na: 1\na: 2\n---\n";
        let open = "---\nresource: notes/Plan.pdf\n---\n";
        for (step, name) in [
            (Step::Fill, NEW),                  // the paper has both names
            (Step::Fill, "notes/idea.pdf"),     // nothing is moved
            (Step::Exchange, "b.md"),           // the document too
            (Step::TakeAway, "notes/Plan.pdf"), // the old document is gone
        ] {
            for (note, text, how, who, way) in [
                ("shut/tax.md", excluded, "is", "an excluded note", LABEL),
                (
                    "shut/tax.md",
                    unclear,
                    "may be",
                    "an excluded note, whose labels cannot be read",
                    REPAIR,
                ),
                ("tax.md", open, "is", "tax.md", LABEL),
            ] {
                let at = format!("{step:?} of {name}, {note}");
                let scratch = stopped_at(step, name);
                scratch.put(note, text);
                let before = scratch.files();
                let refused = scratch.plan_with(NEW, true).map(|_| ());
                assert_eq!(
                    refused,
                    Err(format!(
                        "notes/Plan.pdf {how} shared by notes/Plan.md and {who}. Nothing \
                         written. {way}, then run the same command again to finish the move."
                    )),
                    "{at}"
                );
                assert_eq!(scratch.files(), before, "{at}");
                // The way that the message names.
                let repaired = "---\ntitle: Tax\n---\n";
                scratch.put(note, repaired);
                scratch.write(NEW).unwrap_or_else(|e| panic!("{at}: {e}"));
                let mut whole = moved(NEW);
                whole.insert(note.to_string(), repaired.to_string());
                assert_eq!(scratch.files(), whole, "{at}");
            }
        }
    }

    #[test]
    fn a_new_link_in_a_file_that_cannot_be_read_is_asked_about() {
        let labels = "---\nabout: ../notes/Plan.md\na: 1\na: 2\n---\n";
        let more = "---\nabout: ../notes/Plan.md\nreplaced_by: ../notes/Plan.md\na: 1\na: 2\n---\n";
        let scratch = Scratch::new();
        scratch.put("shut/a.md", labels);
        let bytes = |text: &str| [b"\xff ", text.as_bytes()].concat();
        let foreign = scratch.0.join("shut/b.md");
        fs::write(&foreign, bytes("Plan.md")).unwrap();
        let stops = |step: Step, name: &str| match (step, name) {
            (Step::Exchange, "b.md") => Err(io::Error::from(ErrorKind::StorageFull)),
            _ => Ok(()),
        };
        let plan = scratch.plan_with(NEW, true).unwrap();
        plan.write_with(&stops).unwrap_err();
        // What was allowed stays allowed.
        scratch.plan(NEW).unwrap();
        let refused = |place: &str| {
            format!(
                "1 link would break and Lore may not change it: {place}. It is new since the run \
                 stopped. Nothing written. To finish all the same, add --leave-broken."
            )
        };
        scratch.put("shut/a.md", more);
        let place = "shut/a.md:2 (labels that cannot be read)";
        assert_eq!(scratch.plan(NEW).unwrap_err(), refused(place));
        scratch.put("shut/a.md", labels);
        fs::write(&foreign, bytes("Plan.md Plan.md")).unwrap();
        let place = "shut/b.md (not UTF-8)";
        assert_eq!(scratch.plan(NEW).unwrap_err(), refused(place));
        scratch.plan_with(NEW, true).unwrap().write().unwrap();
        assert!(!scratch.0.join(OLD).exists());
    }

    #[test]
    fn g6_a_file_that_changes_during_the_run_stops_it_and_is_kept() {
        let scratch = Scratch::new();
        let save = |step: Step, name: &str| {
            if step == Step::Exchange && name == "b.md" {
                scratch.put("b.md", "[a](notes/Plan.md) mine\n");
            }
            Ok(())
        };
        let stopped = scratch.plan(NEW).unwrap().write_with(&save).unwrap_err();
        assert_eq!(
            stopped.message(),
            "b.md changed while Lore was writing. Done: 3 of 6 files. Run the same command again \
             to finish."
        );
        assert_eq!(stopped.done, ["notes/idea.pdf", NEW, "a.md"]);
        scratch.write(NEW).unwrap();
        assert_eq!(scratch.files()["b.md"], "[a](notes/idea.md) mine\n");
    }

    #[cfg(unix)]
    #[test]
    fn g33_a_folder_exchanged_for_a_link_during_the_run_stops_it() {
        let scratch = Scratch::new();
        let place = |name: &str| scratch.0.join(name);
        scratch.put("other/Plan.md", NOTE);
        let exchange = |step: Step, name: &str| {
            if step == Step::Exchange && name == "b.md" {
                fs::rename(place("notes"), place("away"))?;
                std::os::unix::fs::symlink("other", place("notes"))?;
            }
            Ok(())
        };
        let plan = scratch.plan(NEW).unwrap();
        let stopped = plan.write_with(&exchange).unwrap_err();
        let cause = "notes/ is now a link that leads elsewhere. Stopped.";
        assert_eq!(stopped.cause, cause);
        // Nothing is removed, neither here nor behind the link.
        let files = scratch.files();
        for name in ["other/Plan.md", "away/Plan.md", "away/Plan.pdf"] {
            assert!(files.contains_key(name), "{name}: {files:?}");
        }
    }

    #[test]
    fn g20_a_record_with_a_foreign_path_is_refused() {
        for path in ["../x.md", "/etc/x.md", "lore.yaml", "notes/x.pdf", ""] {
            let scratch = stopped_at(Step::Exchange, "b.md");
            let record = &scratch.files()[UNFINISHED];
            let text = record.replacen("\"b.md\"", &format!("\"{path}\""), 1);
            assert_ne!(*record, text);
            scratch.put(UNFINISHED, &text);
            let before = scratch.files();
            assert_eq!(
                scratch.write(NEW).unwrap_err(),
                ".lore-unfinished.json holds a path that this move does not write. Nothing \
                 written. Look at it. To begin anew, remove it and run again.",
                "{path}"
            );
            assert_eq!(scratch.files(), before);
        }
    }

    #[test]
    fn g20_a_move_whose_two_files_are_gone_is_refused() {
        let scratch = stopped_at(Step::Exchange, "b.md");
        for name in [OLD, NEW] {
            fs::remove_file(scratch.0.join(name)).unwrap();
        }
        let message = scratch.write(NEW).unwrap_err();
        assert!(message.contains("are both gone."), "{message}");
        // With the old one back it begins anew, and nothing is lost.
        scratch.put(OLD, NOTE);
        fs::remove_file(scratch.0.join("notes/idea.pdf")).unwrap();
        scratch.write(NEW).unwrap();
        assert_eq!(scratch.files(), moved(NEW));
    }
    #[test]
    fn g20_when_both_files_are_gone_a_file_of_lore_with_text_is_named() {
        let scratch = stopped_at(Step::Exchange, "b.md");
        for name in [OLD, NEW] {
            fs::remove_file(scratch.0.join(name)).unwrap();
        }
        scratch.put("notes/.lore-9-0.tmp", NOTE);
        let message = scratch.write(NEW).unwrap_err();
        assert!(
            message.contains("are both gone. notes/.lore-9-0.tmp may hold the text."),
            "{message}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_moved_document_made_private_keeps_narrower_rights_on_retry() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| fs::Permissions::from_mode(m);
        // Existing destination on retry keeps its exact rights (0444 stays
        // 0444, 0600 stays 0600, 0644 stays 0644).
        for (old_mode, new_mode) in [(0o600, 0o444), (0o644, 0o600), (0o600, 0o644)] {
            let scratch = stopped_at(Step::TakeAway, OLD);
            let old = scratch.0.join(OLD);
            let new = scratch.0.join(NEW);
            fs::set_permissions(&old, mode(old_mode)).unwrap();
            fs::set_permissions(&new, mode(new_mode)).unwrap();
            scratch.write(NEW).unwrap();
            assert!(!old.exists());
            assert_eq!(
                fs::metadata(&new).unwrap().permissions().mode() & 0o777,
                new_mode
            );
        }

        // Source made private mid-run before take_away: copy started owner-only
        // and stays owner-only.
        let scratch = Scratch::new();
        let old = scratch.0.join(OLD);
        let new = scratch.0.join(NEW);
        fs::set_permissions(&old, mode(0o644)).unwrap();
        let narrow = |step: Step, name: &str| {
            if step == Step::TakeAway && name == OLD {
                fs::set_permissions(&old, mode(0o600))?;
            }
            Ok(())
        };
        let stopped = scratch.plan(NEW).unwrap().write_with(&narrow).unwrap_err();
        assert!(
            stopped.cause.contains("The rights or the access list of"),
            "{}",
            stopped.cause
        );
        assert!(old.exists());
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // Fresh move transfers the source mode only at the end.
        let scratch = Scratch::new();
        let old = scratch.0.join(OLD);
        let new = scratch.0.join(NEW);
        fs::set_permissions(&old, mode(0o640)).unwrap();
        scratch.write(NEW).unwrap();
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o640
        );

        // A failing chmod at the end returns an error and leaves NEW at 0600.
        let scratch = Scratch::new();
        let old = scratch.0.join(OLD);
        let new = scratch.0.join(NEW);
        fs::set_permissions(&old, mode(0o640)).unwrap();
        let fail = |step: Step, name: &str| {
            if step == Step::Rights && name == NEW {
                return Err(ErrorKind::PermissionDenied.into());
            }
            Ok(())
        };
        let stopped = scratch.plan(NEW).unwrap().write_with(&fail).unwrap_err();
        assert!(
            stopped
                .cause
                .contains("Could not set the rights of notes/idea.md"),
            "{}",
            stopped.cause
        );
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // If somebody sets the copy to 0400 before the end, it stays 0400 and
        // Lore says so.
        let scratch = Scratch::new();
        let old = scratch.0.join(OLD);
        let new = scratch.0.join(NEW);
        fs::set_permissions(&old, mode(0o644)).unwrap();
        let set_0400 = |step: Step, name: &str| {
            if step == Step::Rights && name == NEW {
                fs::set_permissions(&new, mode(0o400))?;
            }
            Ok(())
        };
        let stopped = scratch
            .plan(NEW)
            .unwrap()
            .write_with(&set_0400)
            .unwrap_err();
        assert!(
            stopped.cause.contains("Its rights were not changed."),
            "{}",
            stopped.cause
        );
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o400
        );
        scratch.write(NEW).unwrap();
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o400
        );
        fs::set_permissions(&new, mode(0o644)).unwrap();

        // An editor exchanging NEW right before take_away finishes leaves the
        // editor's file untouched and reports an error.
        let scratch = Scratch::new();
        let old = scratch.0.join(OLD);
        let new = scratch.0.join(NEW);
        fs::set_permissions(&old, mode(0o640)).unwrap();
        let exchange = |step: Step, name: &str| {
            if step == Step::Remove && name == OLD {
                let editor = scratch.0.join("editor.md");
                fs::write(&editor, fs::read(&new)?)?;
                fs::set_permissions(&editor, mode(0o644))?;
                fs::rename(&editor, &new)?;
            }
            Ok(())
        };
        let stopped = scratch
            .plan(NEW)
            .unwrap()
            .write_with(&exchange)
            .unwrap_err();
        assert!(
            stopped.cause.contains("Its rights were not changed."),
            "{}",
            stopped.cause
        );
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o644
        );

        // Second try with an unreadable source: Lore restricts its own copy,
        // reports a failed chmod without claiming success, and leaves an
        // editor-exchanged copy alone.
        let probe = Scratch::new();
        let old = probe.0.join(OLD);
        fs::set_permissions(&old, mode(0o000)).unwrap();
        let unreadable = File::open(&old).is_err();
        fs::set_permissions(&old, mode(0o644)).unwrap();
        if !unreadable {
            eprintln!("skipped: this user may read mode 000 files");
            return;
        }
        let scratch = stopped_at(Step::TakeAway, OLD);
        let old = scratch.0.join(OLD);
        let new = scratch.0.join(NEW);
        fs::set_permissions(&new, mode(0o644)).unwrap();
        fs::set_permissions(&old, mode(0o000)).unwrap();
        let fail = |step: Step, name: &str| {
            if step == Step::Rights && name == NEW {
                return Err(ErrorKind::PermissionDenied.into());
            }
            Ok(())
        };
        let message = scratch
            .plan_by_with(SETTINGS, NEW, false, &fail)
            .unwrap_err();
        assert!(
            message.contains("Could not make notes/idea.md readable for its owner only:")
                && !message.contains("was made readable"),
            "{message}"
        );
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o644
        );
        let message = scratch.write(NEW).unwrap_err();
        assert!(
            message.contains("notes/idea.md was made readable for its owner only."),
            "{message}"
        );
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let editor = scratch.0.join("editor.md");
        fs::write(&editor, fs::read(&new).unwrap()).unwrap();
        fs::set_permissions(&editor, mode(0o644)).unwrap();
        fs::rename(&editor, &new).unwrap();
        let message = scratch.write(NEW).unwrap_err();
        fs::set_permissions(&old, mode(0o644)).unwrap();
        assert!(
            message.contains("notes/idea.md was left alone because it is not the file Lore wrote."),
            "{message}"
        );
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    #[test]
    fn g20_a_record_with_a_foreign_temporary_path_is_refused() {
        let scratch = stopped_at(Step::Exchange, "b.md");
        let other = std::env::temp_dir().join(format!(
            "lore-move-victim-{}-{}",
            std::process::id(),
            std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()
        ));
        fs::create_dir(&other).unwrap();
        let victim = other.join(".lore-99-0.tmp");
        fs::write(&victim, "precious").unwrap();
        let mut record = Record::from_json(scratch.files()[UNFINISHED].as_bytes()).unwrap();
        record.temporary.push(Temporary {
            path: victim.to_string_lossy().into_owned(),
            id: file_id(&victim),
            whole: Some((8, checksum(b"precious"))),
        });
        record.bind(&scratch.0);
        scratch.put(UNFINISHED, &record.to_json());
        assert_eq!(
            scratch.write(NEW).unwrap_err(),
            ".lore-unfinished.json holds a path that this move does not write. Nothing written. \
             Look at it. To begin anew, remove it and run again."
        );
        assert_eq!(fs::read_to_string(&victim).unwrap(), "precious");
        let _ = fs::remove_dir_all(&other);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_resource_replaced_by_symlink_or_removed_keeps_source() {
        let old_pdf = "notes/Plan.pdf";
        let new_pdf = "notes/idea.pdf";
        let expected_pdf = FILES
            .iter()
            .find(|(name, _)| *name == old_pdf)
            .expect("source pdf")
            .1;
        for (when, target_file) in [(Step::Exchange, "b.md"), (Step::Remove, old_pdf)] {
            // Case 1: target replaced by a symbolic link pointing back to source.
            let scratch = Scratch::new();
            let old = scratch.0.join(old_pdf);
            let new = scratch.0.join(new_pdf);
            let tamper = |step: Step, name: &str| {
                if step == when && name == target_file {
                    fs::remove_file(&new)?;
                    std::os::unix::fs::symlink("Plan.pdf", &new)?;
                }
                Ok(())
            };
            let stopped = scratch.plan(NEW).unwrap().write_with(&tamper).unwrap_err();
            assert!(
                stopped.cause.contains("is now a symbolic link")
                    && stopped.cause.contains("Source retained: notes/Plan.pdf"),
                "{when:?}: {}",
                stopped.cause
            );
            assert!(old.symlink_metadata().unwrap().is_file(), "{when:?}");
            assert_eq!(fs::read_to_string(&old).unwrap(), expected_pdf, "{when:?}");

            // Case 2: target removed between link and source removal.
            let scratch = Scratch::new();
            let old = scratch.0.join(old_pdf);
            let new = scratch.0.join(new_pdf);
            let remove_target = |step: Step, name: &str| {
                if step == when && name == target_file {
                    fs::remove_file(&new)?;
                }
                Ok(())
            };
            let stopped = scratch
                .plan(NEW)
                .unwrap()
                .write_with(&remove_target)
                .unwrap_err();
            assert!(
                stopped.cause.contains("is gone since Lore wrote it")
                    && stopped.cause.contains("Source retained: notes/Plan.pdf"),
                "{when:?}: {}",
                stopped.cause
            );
            assert!(old.symlink_metadata().unwrap().is_file(), "{when:?}");
            assert_eq!(fs::read_to_string(&old).unwrap(), expected_pdf, "{when:?}");

            // Case 3: target replaced by another regular file.
            let scratch = Scratch::new();
            let old = scratch.0.join(old_pdf);
            let new = scratch.0.join(new_pdf);
            let replace_target = |step: Step, name: &str| {
                if step == when && name == target_file {
                    let other = scratch.0.join("notes/other.pdf");
                    fs::write(&other, "other")?;
                    fs::rename(&other, &new)?;
                }
                Ok(())
            };
            let stopped = scratch
                .plan(NEW)
                .unwrap()
                .write_with(&replace_target)
                .unwrap_err();
            assert!(
                stopped.cause.contains("changed while Lore was writing")
                    && stopped
                        .cause
                        .contains("Both are kept: notes/Plan.pdf and notes/idea.pdf"),
                "{when:?}: {}",
                stopped.cause
            );
            assert!(old.symlink_metadata().unwrap().is_file(), "{when:?}");
            assert_eq!(fs::read_to_string(&old).unwrap(), expected_pdf, "{when:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_temp_renamed_for_removal_in_put_with_is_cleared_on_retry() {
        let scratch = Scratch::new();
        let captured = std::cell::RefCell::new(None);
        let capture = |step: Step, name: &str| {
            if step == Step::Fill && name == NEW {
                let text = fs::read(scratch.0.join(UNFINISHED))?;
                let record = Record::from_json(&text).expect("valid record");
                // `put_with` pre-notes both the temp name and its removal
                // rename target with the same real inode.
                assert_eq!(record.temporary.len(), 2);
                assert_eq!(record.temporary[0].id, record.temporary[1].id);
                assert_ne!(record.temporary[0].path, record.temporary[1].path);
                assert_eq!(
                    file_id(&scratch.0.join(&record.temporary[0].path)),
                    record.temporary[0].id
                );
                *captured.borrow_mut() = Some(record);
                return Err(io::Error::from(ErrorKind::StorageFull));
            }
            Ok(())
        };
        let _ = scratch.plan(NEW).unwrap().write_with(&capture);
        let mut record = captured.into_inner().expect("captured at Step::Fill");
        // Simulate SIGKILL after `remove_as_judged` renames temp -> removal_name
        // and before `remove_file`: only `removal_name` sits on disk with the
        // pre-noted identity and written bytes.
        let to = scratch.0.join(&record.temporary[1].path);
        fs::write(&to, &moved(NEW)[NEW]).unwrap();
        let id = file_id(&to);
        record.temporary[0].id = id;
        record.temporary[1].id = id;
        scratch.put(UNFINISHED, &record.to_json());
        let plan = scratch.plan(NEW).unwrap();
        plan.write().unwrap();
        assert_eq!(plan.left_over().count(), 0);
        assert_eq!(scratch.files(), moved(NEW));
    }
}
