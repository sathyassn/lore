//! What `lore adopt` finds in a folder that is taken over: the type that each
//! folder speaks for, the labels and notes that are missing, and what is left
//! alone. Nothing here is guessed for a single document: a type comes from its
//! folder or from the call, a date only from a file name that begins with one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::config::{NameForm, TypeRule};
use crate::documents::{read, Cause, Document, Unread};
use crate::files::{bare_name, is_in_inbox, without_ending};
use crate::labels::{check_names, has_name_form, has_value};
use crate::links::alike;
use crate::privacy::hidden;
use crate::report::{Fact, TreePath};
use crate::walk::walk;
use crate::{Config, Date, InputError};

/// Names that other tools give to a label, each with the name in Lore.
const OTHER_NAMES: [(&str, &str); 14] = [
    ("superseded_by", "replaced_by"),
    ("superseded-by", "replaced_by"),
    ("replaced-by", "replaced_by"),
    ("created", "date"),
    ("created_at", "date"),
    ("created_on", "date"),
    ("name", "title"),
    ("heading", "title"),
    ("doc_type", "type"),
    ("document_type", "type"),
    ("keywords", "tags"),
    ("topics", "tags"),
    ("last_review", "last_reviewed"),
    ("reviewed", "last_reviewed"),
];

/// What the call asks for.
#[derive(Clone, Copy, Debug)]
pub struct Wish<'a> {
    /// Files and folders by their path from the collection; none for all.
    pub paths: &'a [String],
    /// The type for documents and files in `paths` that have none.
    pub doc_type: Option<&'a str>,
}

impl Wish<'_> {
    fn holds(&self, path: &str) -> bool {
        self.paths.is_empty() || self.paths.iter().any(|place| lies_in(path, place))
    }

    /// Whether the call names this very file.
    fn names(&self, path: &str) -> bool {
        self.paths.iter().any(|place| place == path)
    }
}

/// A folder that speaks for one type, or for none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    /// Its path, empty for the collection itself.
    pub path: String,
    pub documents: usize,
    /// How many of these miss a label that every document needs.
    pub not_labelled: usize,
    /// The files in it that need a note and have none.
    pub files: usize,
    pub doc_type: Option<String>,
    /// Why the type is not sure.
    pub doubt: Option<Doubt>,
}

/// Why a folder does not say the type of its documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// Only its name is like a type; `lore.yaml` does not name it.
    OnlyName,
    NoType,
    /// It holds several types, for this reason.
    Mixed(String),
}

/// A document that misses a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub path: String,
    /// The folder that speaks for it.
    pub folder: String,
    /// Its type, if it is known.
    pub doc_type: Option<String>,
    /// The labels that can be added, with their values.
    pub add: Vec<(&'static str, String)>,
    /// The labels that every document needs and that stay missing.
    pub open: Vec<&'static str>,
    /// These, and the others that its type needs and that are not there.
    pub missing: Vec<String>,
    /// How many of the labels that its type needs are there, and how many it
    /// needs.
    pub there: (usize, usize),
}

/// One note for the files of one name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The path of the note.
    pub path: String,
    pub files: Vec<String>,
    pub doc_type: Option<String>,
    pub title: String,
    pub date: Option<String>,
    /// The labels that its type needs and that stay empty in the note.
    pub missing: Vec<String>,
}

/// A label with another name than this collection has for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherName {
    pub path: String,
    pub name: &'static str,
    pub here: &'static str,
}

/// All that a run of `lore adopt` finds, each list sorted by its path.
#[derive(Clone, Debug, Default)]
pub struct Survey {
    pub folders: Vec<Folder>,
    pub gaps: Vec<Gap>,
    pub notes: Vec<Note>,
    /// Notes that describe several files already, with these files.
    pub shared_notes: Vec<(String, Vec<String>)>,
    /// Files whose note cannot be written, because something else has its name.
    pub taken: Vec<(String, String)>,
    /// Files whose name holds a private value, which their note would repeat
    /// in its own name, its title and its heading. They get no note.
    pub private_names: Vec<String>,
    /// Pictures, each with a document that shows it.
    pub pictures: Vec<(String, String)>,
    /// Two names that a Mac takes for one, and how they differ.
    pub same_names: Vec<String>,
    /// Pages without labels.
    pub left_alone: Vec<String>,
    /// Documents that another program writes, each with its name.
    pub records: Vec<(String, &'static str)>,
    pub other_names: Vec<OtherName>,
    /// Documents outside the folder of their type, each with its new path.
    pub to_move: Vec<(String, String)>,
    /// What could not be read, and documents whose labels could not.
    pub unread: Vec<Unread>,
    /// Links that leave the collection. They are not followed.
    pub outside: Vec<String>,
    /// How many files and documents wait in the inbox.
    pub in_inbox: usize,
    /// How many documents and files are not labelled and cannot be before a
    /// person has done something: labels that cannot be read, and two names
    /// for one file. They stand in no other list of what is missing.
    pub held_back: usize,
}

impl Survey {
    /// How many documents miss a label and how many files a note.
    pub fn not_labelled(&self) -> usize {
        let files: usize = self.notes.iter().map(|note| note.files.len()).sum();
        self.gaps.len() + files + self.without_note() + self.held_back
    }

    /// How many files get no note, because of its name.
    fn without_note(&self) -> usize {
        self.taken.len() + self.private_names.len()
    }

    /// The same number after everything here that can be written is written.
    pub fn not_labelled_then(&self) -> usize {
        let gaps = self.gaps.iter().filter(|gap| !gap.missing.is_empty());
        let gaps = gaps.count();
        let of_note = |note: &Note| match &note.doc_type {
            // The note is there then, and may miss a label.
            Some(_) => usize::from(!note.missing.is_empty()),
            None => note.files.len(),
        };
        let notes: usize = self.notes.iter().map(of_note).sum();
        gaps + notes + self.without_note() + self.held_back
    }
}

/// Looks through the collection at `root`. `owner` names the program that
/// writes the document at a path, if there is one.
pub fn survey(
    root: &Path,
    settings: &Config,
    wish: &Wish,
    owner: &dyn Fn(&str) -> Option<&'static str>,
) -> Result<Survey, String> {
    let failed = |e: InputError| e.to_string();
    let collection = read(root, settings).map_err(failed)?;
    let root = root.canonicalize();
    let root = root.map_err(|e| {
        format!(
            "The collection cannot be read: {}.",
            crate::folder::cause(e.kind())
        )
    })?;
    let tree = walk(&root);
    let mut out = Survey::default();

    let mut same = Vec::new();
    let paths = tree.files.iter().map(|file| &file.path).chain(&tree.dirs);
    let paths = paths.filter(|path| !settings.is_excluded(&path.display()));
    check_names(paths, &mut same);
    let mut of_pairs = BTreeSet::new();
    for finding in &same {
        let other = finding.facts.iter().find_map(|fact| match fact {
            Fact::Target(other) => Some(other.clone()),
            _ => None,
        });
        let pair = [Some(finding.path.display().into_owned()), other];
        if pair.iter().flatten().any(|path| wish.holds(path)) {
            let sentence = finding.sentence(crate::Paths::Revealed);
            let sentence = format!("{} {sentence}", finding.path.display());
            out.same_names.push(sentence);
        }
        of_pairs.extend(pair.into_iter().flatten());
    }
    let is_of_pair = |path: &str| of_pairs.iter().any(|one| lies_in(path, one));

    let mut folders = Folders::new(settings);
    let mut documents = Vec::new();
    for document in &collection.documents {
        // No call can hold a name that is not UTF-8.
        let Some(path) = document.path.as_str() else {
            continue;
        };
        if is_in_inbox(&document.path, settings) {
            continue;
        }
        if settings.is_without_labels(path) {
            if wish.holds(path) {
                out.left_alone.push(path.to_string());
            }
        } else if let Some(owner) = owner(path) {
            if wish.holds(path) {
                out.records.push((path.to_string(), owner));
            }
        } else {
            folders.learn(path, document);
            documents.push((path, document));
        }
    }
    if let Some(name) = wish.doc_type {
        folders.allow(wish, name, &documents)?;
    }

    for (path, document) in documents.iter().filter(|(path, _)| wish.holds(path)) {
        let place = folders.place(path);
        let folder = folders.known.entry(place.path.clone()).or_default();
        folder.documents += 1;
        let others = other_names(settings, document);
        let own = document.doc_type.as_deref();
        let given = || wish.doc_type.or(folder.sure_type());
        // A type under another name is still a type that somebody has given.
        let has_other = |label: &str| others.iter().any(|(_, here)| *here == label);
        let doc_type = own.or_else(|| given().filter(|_| !has_other("type")));
        let doc_type = doc_type.map(str::to_string);
        for (name, here) in &others {
            out.other_names.push(OtherName {
                path: path.to_string(),
                name,
                here,
            });
        }
        let rule = doc_type
            .as_deref()
            .and_then(|name| settings.type_rule(name));
        if let Some(new) = rule.and_then(|rule| better_place(settings, rule, path)) {
            out.to_move.push((path.to_string(), new));
        }
        let gap = gap(path, &place.path, document, doc_type, rule, &has_other);
        if let Some(gap) = gap {
            folder.not_labelled += 1;
            if is_of_pair(path) {
                out.held_back += 1;
            } else {
                out.gaps.push(gap);
            }
        }
    }

    let waiting = collection.without_note.iter();
    let waiting = waiting.filter(|path| !is_in_inbox(path, settings));
    let mut notes: BTreeMap<String, Vec<&TreePath>> = BTreeMap::new();
    for file in waiting {
        if !wish.holds(&file.display()) {
            continue;
        }
        if file.as_str().is_some_and(|path| !is_of_pair(path)) {
            notes.entry(bare_name(file)).or_default().push(file);
        } else {
            out.held_back += 1;
        }
    }
    let there = tree.files.iter().map(|file| &file.path);
    let there: BTreeMap<String, String> = (there.chain(&tree.dirs).chain(&tree.symlinks))
        .map(|path| (alike(&path.display()), path.display().into_owned()))
        .collect();
    for files in notes.into_values() {
        let bare = TreePath::from_bytes(without_ending(files[0]).to_vec());
        let path = format!("{}.md", bare.display());
        let files: Vec<String> = files.iter().map(|f| f.display().into_owned()).collect();
        let place = folders.place(&path);
        let folder = folders.known.entry(place.path.clone()).or_default();
        folder.files += files.len();
        if let Some(other) = there.get(&alike(&path)) {
            let taken = files.into_iter().map(|file| (file, other.clone()));
            out.taken.extend(taken);
            continue;
        }
        let stem = file_stem(&path);
        let title = title_of(stem);
        if hidden(stem) != stem || hidden(&title) != title {
            out.private_names.extend(files);
            continue;
        }
        let doc_type = wish.doc_type.or(folder.sure_type()).map(str::to_string);
        let date = day_of(stem).map(str::to_string);
        let is_there = |label: &str| match label {
            "date" => date.is_some(),
            label => matches!(label, "type" | "title"),
        };
        let rule = doc_type
            .as_deref()
            .and_then(|name| settings.type_rule(name));
        let needed = rule.map_or(&[][..], |rule| &rule.required);
        out.notes.push(Note {
            missing: needed.iter().filter(|l| !is_there(l)).cloned().collect(),
            doc_type,
            title,
            date,
            path,
            files,
        });
    }

    let shown = |path: &TreePath| path.display().into_owned();
    for (note, files) in &collection.notes {
        if files.len() > 1 && wish.holds(&note.display()) {
            let files = files.iter().map(shown).collect();
            out.shared_notes.push((shown(note), files));
        }
    }
    for (picture, document) in &collection.pictures {
        if wish.holds(&picture.display()) {
            out.pictures.push((shown(picture), shown(document)));
        }
    }
    let unread = collection.unread.into_iter();
    out.unread = unread.filter(|u| wish.holds(&u.path.display())).collect();
    let broken = out.unread.iter().filter(|unread| {
        unread.cause == Cause::Labels
            && !is_in_inbox(&unread.path, settings)
            && owner(&unread.path.display()).is_none()
    });
    out.held_back += broken.count();
    let outside = collection.outside.iter().map(shown);
    out.outside = outside.filter(|path| wish.holds(path)).collect();
    let in_inbox = collection.in_inbox.iter();
    out.in_inbox = in_inbox.filter(|p| wish.holds(&p.path.display())).count();
    let known = folders.known.into_values();
    out.folders = known
        .filter(|folder| folder.documents + folder.files > 0)
        .collect();
    Ok(out)
}

impl Folder {
    fn sure_type(&self) -> Option<&str> {
        self.doc_type.as_deref().filter(|_| self.doubt.is_none())
    }
}

/// The folders that speak for a type, as far as documents were found in them.
struct Folders<'a> {
    settings: &'a Config,
    known: BTreeMap<String, Folder>,
}

impl<'a> Folders<'a> {
    fn new(settings: &'a Config) -> Self {
        Folders {
            settings,
            known: BTreeMap::new(),
        }
    }

    /// The nearest folder above the file `path` that speaks for a type, or else
    /// the first folder on its way, with what is known of it by now.
    fn place(&mut self, path: &str) -> Folder {
        let folder = self.look_up(path);
        let known = self.known.entry(folder.path.clone());
        known.or_insert(folder).clone()
    }

    fn look_up(&self, path: &str) -> Folder {
        let settings = self.settings;
        let new = |path: &str, doc_type: Option<&TypeRule>, doubt| Folder {
            path: path.to_string(),
            doc_type: doc_type.map(|rule| rule.name.clone()),
            doubt,
            ..Folder::default()
        };
        let above = path.rmatch_indices('/').map(|(at, _)| &path[..at]);
        for folder in above {
            let is_of = |rule: &&TypeRule| {
                rule.folder.as_deref() == Some(folder) || rule.also_in.iter().any(|f| f == folder)
            };
            let rules: Vec<&TypeRule> = settings.types.iter().filter(is_of).collect();
            match rules.as_slice() {
                [] => {}
                [rule] => return new(folder, Some(rule), None),
                [first, second, ..] => {
                    let cause =
                        format!("lore.yaml names it for {} and {}", first.name, second.name);
                    return new(folder, None, Some(Doubt::Mixed(cause)));
                }
            }
            if settings.matters.iter().any(|matter| matter == folder) {
                let cause = "a matter holds several types".to_string();
                return new(folder, None, Some(Doubt::Mixed(cause)));
            }
            // A folder in that of its own type says nothing new.
            let is_new = |rule: &&TypeRule| {
                let own = rule.folder.as_deref();
                is_like(folder, rule) && !own.is_some_and(|own| lies_in(folder, own))
            };
            let mut like = settings.types.iter().filter(|r| r.owner.is_none());
            if let Some(rule) = like.find(is_new) {
                return new(folder, Some(rule), Some(Doubt::OnlyName));
            }
        }
        let first = path.split_once('/').map_or("", |(first, _)| first);
        new(first, None, Some(Doubt::NoType))
    }

    /// Takes in what `document` says about its folder.
    fn learn(&mut self, path: &str, document: &Document) {
        let place = self.place(path);
        let Some(rule) = place
            .doc_type
            .and_then(|name| self.settings.type_rule(&name))
        else {
            return;
        };
        let cause = match &document.doc_type {
            Some(own) if *own == rule.name => return,
            Some(own) => format!("{} has the type {}", file_of(path), hidden(own)),
            None => match self.other_form(rule, file_stem(path)) {
                Some(other) => format!("{} is named like a {}", file_of(path), other.name),
                None => return,
            },
        };
        let folder = self.known.entry(place.path).or_default();
        if !matches!(folder.doubt, Some(Doubt::Mixed(_))) {
            folder.doubt = Some(Doubt::Mixed(cause));
        }
    }

    /// Another type that wants a date in front, if this name has one and a
    /// name of the type `rule` must not.
    fn other_form(&self, rule: &TypeRule, stem: &str) -> Option<&'a TypeRule> {
        if rule.file_name != Some(NameForm::Plain) {
            return None;
        }
        self.settings.types.iter().find(|other| {
            matches!(other.file_name, Some(NameForm::Day | NameForm::Month))
                && other
                    .file_name
                    .is_some_and(|form| has_name_form(stem, form))
        })
    }

    /// Refuses the type `name` for documents that nobody may label with it: it
    /// is unknown or belongs to another program, or the call names a folder of
    /// several types as a whole.
    fn allow(
        &mut self,
        wish: &Wish,
        name: &str,
        documents: &[(&str, &Document)],
    ) -> Result<(), String> {
        let types = || self.settings.types.iter().map(|rule| rule.name.as_str());
        let Some(rule) = self.settings.type_rule(name) else {
            let next = match crate::config::did_you_mean(name, types()) {
                next if next.is_empty() => {
                    format!(" Types: {}.", types().collect::<Vec<_>>().join(", "))
                }
                next => next,
            };
            let name = hidden(name);
            return Err(format!(
                "Type \"{name}\" is not in lore.yaml.{next} Nothing written."
            ));
        };
        if let Some(owner) = rule.owner {
            return Err(format!(
                "The type {name} belongs to {owner}. Nothing written."
            ));
        }
        for (path, document) in documents {
            if document.doc_type.is_some() || !wish.holds(path) || wish.names(path) {
                continue;
            }
            let place = self.place(path);
            if let Some(Doubt::Mixed(cause)) = place.doubt {
                return Err(format!(
                    "{}/ holds several types: {}. Nothing written. Name its documents one by one.",
                    hidden(&place.path),
                    hidden(&cause)
                ));
            }
        }
        Ok(())
    }
}

/// Whether the folder `path` has the name of the type `rule`, also with an `s`
/// behind it, or of its folder.
fn is_like(path: &str, rule: &TypeRule) -> bool {
    let name = alike(file_of(path));
    let own = alike(&rule.name);
    let folder = rule.folder.as_deref().map(|folder| alike(file_of(folder)));
    name == own || name.strip_suffix('s') == Some(&own) || folder == Some(name)
}

/// What the document lacks of the labels that every document needs and of those
/// that its type needs, or nothing if all of them are there.
fn gap(
    path: &str,
    folder: &str,
    document: &Document,
    doc_type: Option<String>,
    rule: Option<&TypeRule>,
    has_other: &dyn Fn(&str) -> bool,
) -> Option<Gap> {
    let mut gap = Gap {
        path: path.to_string(),
        folder: folder.to_string(),
        doc_type,
        add: Vec::new(),
        open: Vec::new(),
        missing: Vec::new(),
        there: (0, 0),
    };
    let stem = file_stem(path);
    for label in ["type", "title", "date"] {
        if has_value(document.label(label)) || label == "type" && document.doc_type.is_some() {
            continue;
        }
        let value = match label {
            // An unknown word in `type` is for `lore check`.
            _ if rule.is_none() => None,
            "type" => gap.doc_type.clone(),
            "title" => title_in(document).or_else(|| Some(title_of(stem))),
            _ => day_of(stem).map(str::to_string),
        };
        // A label that is there without a value is not touched, and no value
        // that may be private is written a second time.
        let is_free = document.label(label).is_none() && !has_other(label);
        match value.filter(|value| is_free && hidden(value) == *value) {
            Some(value) => gap.add.push((label, value)),
            None => gap.open.push(label),
        }
    }
    gap.missing = gap.open.iter().map(|label| label.to_string()).collect();
    if let Some(rule) = rule {
        let is_there = |label: &&String| has_value(document.label(label));
        let there = rule.required.iter().filter(is_there);
        gap.there = (there.count(), rule.required.len());
        let others = rule.required.iter().filter(|label| {
            !is_there(label) && !matches!(label.as_str(), "type" | "title" | "date")
        });
        gap.missing.extend(others.cloned());
    }
    (!gap.add.is_empty() || !gap.missing.is_empty()).then_some(gap)
}

/// The labels of `document` that this collection does not know and that stand
/// for one which it has, if that one is not there.
fn other_names(settings: &Config, document: &Document) -> Vec<(&'static str, &'static str)> {
    let stands_for = |(name, here): &(&str, &str)| {
        settings.label(name).is_none()
            && settings.label(here).is_some()
            && document.label(name).is_some()
            && document.label(here).is_none()
    };
    OTHER_NAMES.into_iter().filter(stands_for).collect()
}

/// The path that the document would have in the folder of its type, if it lies
/// in no right place. These are the ones of `lore check`: that folder, those
/// under `also_in`, the matters, and whatever lies below them.
fn better_place(settings: &Config, rule: &TypeRule, path: &str) -> Option<String> {
    let folder = rule.folder.as_deref()?;
    let mut others = rule.also_in.iter().chain(&settings.matters);
    let is_right = lies_in(path, folder) || others.any(|other| lies_in(path, other));
    (!is_right && rule.owner.is_none()).then(|| format!("{folder}/{}", file_of(path)))
}

/// Whether `path` is `place` or lies below it. The empty path is the
/// collection.
fn lies_in(path: &str, place: &str) -> bool {
    let rest = path.strip_prefix(place);
    place.is_empty() || rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn file_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The name of the file without its ending.
fn file_stem(path: &str) -> &str {
    let name = file_of(path);
    match name.rfind('.') {
        Some(at) if at > 0 => &name[..at],
        _ => name,
    }
}

/// The first heading, if it can stand as a title on one line.
fn title_in(document: &Document) -> Option<String> {
    let mut texts = document.body.headings.iter().map(|h| h.text.trim());
    let text = texts.find(|text| !text.is_empty())?;
    (!text.contains(char::is_control)).then(|| text.to_string())
}

/// The day that a file name begins with. It must be a real one, and no letter
/// or digit may follow it.
fn day_of(stem: &str) -> Option<&str> {
    let day = stem.get(..10)?;
    let is_whole = !stem[10..].starts_with(char::is_alphanumeric);
    (is_whole && Date::parse_iso(day).is_some()).then_some(day)
}

/// `Car insurance` for `2026-03-01-car-insurance`.
fn title_of(stem: &str) -> String {
    let rest = day_of(stem).map_or(stem, |day| &stem[day.len()..]);
    let words = rest.split(|c: char| c == '-' || c == '_' || c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let text = match words.is_empty() {
        true => stem.to_string(),
        false => words.join(" "),
    };
    let mut signs = text.chars();
    match signs.next() {
        Some(first) => first.to_uppercase().chain(signs).collect(),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adopt_5_and_g16_only_a_real_day_in_front_of_a_name_is_a_date() {
        assert_eq!(day_of("2026-03-01-car"), Some("2026-03-01"));
        assert_eq!(day_of("2026-03-01"), Some("2026-03-01"));
        assert_eq!(day_of("2026-03-01_car"), Some("2026-03-01"));
        for stem in [
            "2026-03-01car",
            "2026-03-01\u{f6}l",
            "2026-02-30-car",
            "2026-03-car",
            "car-2026-03-01",
            "2026-03-012",
            "é",
        ] {
            assert_eq!(day_of(stem), None, "{stem}");
        }
    }

    #[test]
    fn adopt_7_a_title_from_the_name_of_a_file() {
        for (stem, title) in [
            ("car", "Car"),
            ("2026-03-01-car_insurance", "Car insurance"),
            ("2026-03-01", "2026-03-01"),
            ("öl--wechsel", "Öl wechsel"),
        ] {
            assert_eq!(title_of(stem), title);
        }
    }
}
