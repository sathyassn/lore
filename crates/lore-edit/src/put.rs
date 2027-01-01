//! Files papers: each is copied to its place, gets a note, and only then
//! leaves its old place. `replace` does the same and changes one document more.
//!
//! A paper may be the only copy there is. So its old file goes last, after the
//! new one was read again and written through to the disk. It goes only if it is
//! still the file that was copied, and if the new one, opened once more directly
//! before, is still the copy. A record beside `lore.yaml` holds every step, so
//! that the same call can finish a run that stopped.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use lore_core::folder::{read_bounded, read_path_bounded, MAX_OUTPUT_BYTES};
use lore_core::frontmatter::{self, FieldValue, Split};
use lore_core::targets::{is_page, Kind, Lead, Page, Place, Reference, Targets, Tree};
use lore_core::unfinished::{call_of_filing, show_call};
use lore_core::walk::{self, walk};
use lore_core::{Config, CONFIG_FILE};

use crate::guard::UNFINISHED;
use crate::new;
use crate::outputs::file_id;
use crate::preview::{checksum, Preview};
use crate::record::{Record, Temporary, Write};
use crate::relocate::{as_name, file_of, folder_of, real_place};
use crate::write::{
    self, is_temporary, look, look_anywhere, Before, Confirmed, Log, Replacement, Seen, Source,
    Step, Stopped,
};

const AGAIN: &str = "Run the same command again to finish.";

/// One paper of a call.
#[derive(Clone, Debug)]
pub struct Paper {
    /// Its path as the call gives it.
    pub given: PathBuf,
    /// Its path from the collection, or its whole path if it lies elsewhere.
    pub old: String,
    /// The path that it gets in the collection.
    pub new: String,
}

/// What a call asks for, worked out as far as the settings say.
#[derive(Clone, Debug)]
pub struct Wish<'a> {
    /// `put` or `replace`.
    pub command: &'a str,
    /// The arguments of the call, as [`call_of_filing`] takes them.
    pub names: &'a [String],
    pub papers: Vec<Paper>,
    /// The note about the papers: its path and its text.
    pub note: Option<(String, String)>,
    /// The document that gets the name of its successor, if it lacks it.
    pub old: Option<Replacement>,
    /// Whether this call is allowed to change files on disk.
    pub write: bool,
}

/// Papers that are to be filed, or what is left of a run that stopped.
#[derive(Debug)]
pub struct Plan {
    root: PathBuf,
    command: String,
    names: Vec<String>,
    goes: Vec<Going>,
    note: Option<Note>,
    old: Option<Replacement>,
    /// What else the user should know.
    pub notes: Vec<String>,
    /// The record that a stopped run has left.
    found: Option<Record>,
    /// Whether this run finishes one that has written something.
    pub is_rest: bool,
    /// Files that a stopped run may have left.
    leftovers: Vec<String>,
    /// What was read and what is written.
    pub preview: Preview,
}

#[derive(Debug)]
struct Note {
    path: String,
    text: String,
    /// Whether it is there already. Its text is then what it holds now.
    is_there: bool,
}

/// One paper on its way.
#[derive(Debug)]
struct Going {
    old: String,
    new: String,
    /// The old file, while it has its name.
    seen: Option<Seen>,
    /// What the new file holds, or will hold.
    content: Vec<u8>,
    how: How,
}

/// How far a paper is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum How {
    /// It has no copy yet.
    Copy,
    /// It has one, and the old file has to go.
    Copied,
    /// It has one, and the old file is another one since. Both stay.
    Changed,
    /// Its old file is gone.
    Gone,
    /// Its old file has only the hidden name in which a run left it. It is the
    /// one that was copied, and goes.
    Hidden(String),
    /// The same, but it is not what the new file holds. It gets its name back,
    /// and both stay.
    Back(String),
}

/// The name of the file `given` for a record: its path from `root`, or its
/// whole path if it lies elsewhere. The file need not be there.
pub fn name_of(root: &Path, given: &Path) -> Result<String, String> {
    let root = root.canonicalize().unwrap_or(root.to_path_buf());
    let place = real_place(given)?;
    as_name(given, place.strip_prefix(&root).unwrap_or(&place))
}

/// A name from [`name_of`] as an argument of a call, where it can be taken
/// neither for an option nor for a label.
pub fn as_argument(name: &str) -> String {
    let is_clear = name.contains('/') || !(name.starts_with('-') || name.contains('='));
    let front = if is_clear { "" } else { "./" };
    format!("{front}{name}")
}

/// The record that this very call has left in the collection. That of any
/// other run stops the call.
pub fn left_by(root: &Path, command: &str, names: &[String]) -> Result<Option<Record>, String> {
    match Record::read(root)? {
        Some(record) if record.command != command || record.names != names => Err(format!(
            "Finish the {} first: {}",
            record.command,
            show_call(&record.call)
        )),
        found => Ok(found),
    }
}

/// Works out what happens to each file and changes nothing. A preview that is
/// given back in `saved` must fit, unless the run finishes one that has written
/// already.
pub fn plan(
    root: &Path,
    settings: &Config,
    wish: Wish,
    saved: Option<&Preview>,
) -> Result<Plan, String> {
    plan_with(root, settings, wish, saved, &|_, _| Ok(()))
}

fn plan_with(
    root: &Path,
    settings: &Config,
    wish: Wish,
    saved: Option<&Preview>,
    before: Before,
) -> Result<Plan, String> {
    let unread = |e: std::io::Error| {
        format!(
            "The collection cannot be read: {}.",
            lore_core::folder::cause(e.kind())
        )
    };
    let root = root.canonicalize().map_err(unread)?;
    let found = left_by(&root, wish.command, wish.names)?;
    let mut now = Preview::new(wish.command, &root);
    now.reads(CONFIG_FILE, settings.source());
    let planner = Planner {
        walked: walk(&root),
        root,
        settings,
        found,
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

struct Planner<'a> {
    root: PathBuf,
    settings: &'a Config,
    walked: walk::Tree,
    found: Option<Record>,
}

impl Planner<'_> {
    fn plan(self, wish: Wish, now: &mut Preview, before: Before) -> Result<Plan, String> {
        if let Some(old) = &wish.old {
            now.reads(&old.seen.name, &old.seen.content);
        }
        self.has_the_same_places(&wish)?;
        self.check_record(&wish)?;
        let mut seen = Vec::new();
        for paper in &wish.papers {
            let file = self.look_at(paper, wish.write, before)?;
            if let Some(file) = &file {
                now.reads(&paper.old, &file.content);
            }
            seen.push(file);
        }
        let mut goes = Vec::new();
        for (n, (paper, file)) in wish.papers.iter().zip(seen).enumerate() {
            let is_last_missing = file.is_none() && {
                let later = &wish.papers[n + 1..];
                let is_there = |paper: &Paper| paper.given.symlink_metadata().is_ok();
                later.iter().all(is_there)
            };
            goes.push(self.going(paper, file, is_last_missing)?);
        }
        let note = match &wish.note {
            Some((path, text)) => Some(self.note(path, text, &goes)?),
            None => None,
        };
        let mut notes = Vec::new();
        if self.found.is_none() {
            self.are_new(&goes)?;
            for going in &goes {
                notes.extend(self.links_to(&going.old)?);
            }
        }
        let has_note = note.as_ref().is_some_and(|note| note.is_there);
        let is_rest =
            self.found.is_some() && (has_note || goes.iter().any(|going| going.how != How::Copy));
        for going in &goes {
            if going.how == How::Copy {
                now.writes(&going.new, Some(&going.content));
            }
            now.writes(&going.old, None);
        }
        if let Some(note) = note.as_ref().filter(|note| !note.is_there) {
            now.writes(&note.path, Some(note.text.as_bytes()));
        }
        if let Some(old) = &wish.old {
            now.writes(&old.seen.name, Some(&old.content));
        }
        Ok(Plan {
            leftovers: self.leftovers(
                &goes,
                note.as_ref(),
                wish.old.as_ref(),
                wish.command,
                wish.names,
            ),
            command: wish.command.to_string(),
            names: wish.names.to_vec(),
            old: wish.old,
            preview: now.clone(),
            root: self.root,
            found: self.found,
            goes,
            note,
            notes,
            is_rest,
        })
    }

    /// Checks that every path named by a recovery record belongs to this run:
    /// inside the collection in a folder of this run, or an outside source
    /// named in the call. A record that says otherwise is damaged.
    fn check_record(&self, wish: &Wish) -> Result<(), String> {
        let Some(record) = &self.found else {
            return Ok(());
        };
        let damaged = |path: &str| {
            Err(format!(
                "{UNFINISHED} is damaged: it names {path}, which is not part of this {}. Nothing \
                 written. Look at it. To begin anew, remove it and run again.",
                record.command
            ))
        };
        let is_normal_inside = |path: &str| {
            !path.is_empty()
                && Path::new(path)
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
        };
        let has_parent = |path: &str| {
            Path::new(path)
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        };
        let old_note = wish
            .old
            .as_ref()
            .map(|old| old.seen.name.as_str())
            .or_else(|| {
                (wish.command == "replace")
                    .then(|| {
                        wish.names
                            .first()
                            .map(|n| n.strip_prefix("./").unwrap_or(n))
                    })
                    .flatten()
            });
        let mut inside_folders = BTreeSet::from([""]);
        let mut outside_sources = BTreeSet::new();
        let mut outside_folders = BTreeSet::new();
        for paper in &wish.papers {
            if self.is_inside(&paper.old) {
                let mut folder = folder_of(&paper.old);
                while !folder.is_empty() {
                    inside_folders.insert(folder);
                    folder = folder_of(folder);
                }
            } else {
                outside_sources.insert(paper.old.as_str());
                outside_folders.insert(folder_of(&paper.old));
            }
            let mut folder = folder_of(&paper.new);
            while !folder.is_empty() {
                inside_folders.insert(folder);
                folder = folder_of(folder);
            }
        }
        for name in wish
            .note
            .as_ref()
            .map(|(path, _)| path.as_str())
            .into_iter()
            .chain(old_note)
        {
            let mut folder = folder_of(name);
            while !folder.is_empty() {
                inside_folders.insert(folder);
                folder = folder_of(folder);
            }
        }
        for write in &record.writes {
            if self.is_inside(&write.path) {
                if !is_normal_inside(&write.path) {
                    return damaged(&write.path);
                }
            } else if has_parent(&write.path) || !outside_sources.contains(write.path.as_str()) {
                return damaged(&write.path);
            }
        }
        for file in &record.temporary {
            if has_parent(&file.path) {
                return damaged(&file.path);
            }
            if self.is_inside(&file.path) {
                let is_aside =
                    old_note.is_some_and(|note| file.path == format!("{note}.lore-aside"));
                let ok_name = is_temporary(file_of(&file.path)) || is_aside;
                if !is_normal_inside(&file.path)
                    || !ok_name
                    || !inside_folders.contains(folder_of(&file.path))
                {
                    return damaged(&file.path);
                }
            } else if !is_temporary(file_of(&file.path))
                || !outside_folders.contains(folder_of(&file.path))
            {
                return damaged(&file.path);
            }
        }
        Ok(())
    }

    /// After a stop the settings may say another place than the one that the
    /// run has begun to write.
    fn has_the_same_places(&self, wish: &Wish) -> Result<(), String> {
        let Some(record) = &self.found else {
            return Ok(());
        };
        let news = wish.papers.iter().map(|paper| &paper.new);
        for new in news.chain(wish.note.iter().map(|(path, _)| path)) {
            if record.checksum(new).is_none() {
                let begun = record.writes.first().map_or("", |write| &write.path);
                return Err(format!(
                    "The {} that stopped began with {begun}, and lore.yaml now says {new}. \
                     Nothing further written. Change lore.yaml back, then run the same command \
                     again.",
                    record.command
                ));
            }
        }
        Ok(())
    }

    /// Reads a paper in its old place, if it is there.
    fn look_at(
        &self,
        paper: &Paper,
        may_write: bool,
        before: Before,
    ) -> Result<Option<Seen>, String> {
        let old = &paper.old;
        let shown = show_path(old);
        let refuse = |cause: &str| Err(format!("{shown} {cause}"));
        match paper.given.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound && self.found.is_some() => return Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Err(format!("{shown}: no such file or folder. Nothing written."));
            }
            Err(_) => {}
            Ok(meta) if meta.is_symlink() => {
                return refuse("is a link. Nothing written. Name the file that it leads to.")
            }
            Ok(meta) if meta.is_dir() => {
                return refuse("is a folder. Nothing written. Name the files in it.")
            }
            Ok(_) => {}
        }
        if self.is_inside(old) && self.settings.is_excluded(old) {
            return refuse("is excluded in lore.yaml. Nothing written. Take it off exclude.");
        }
        let seen = match look_anywhere(&self.root, &paper.given) {
            Ok(seen) => seen,
            Err(stopped) => {
                let mut message = stopped.message();
                let note = self
                    .found
                    .as_ref()
                    .filter(|_| may_write)
                    .and_then(|record| {
                        write::make_private_own(
                            &self.root,
                            Path::new(&paper.new),
                            record.id_of(&paper.new),
                            record.checksum(&paper.new),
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
        if seen.content.is_empty() {
            return refuse("is empty. Nothing written.");
        }
        Ok(Some(seen))
    }

    fn is_inside(&self, name: &str) -> bool {
        !Path::new(name).is_absolute()
    }

    /// Finds out how far a paper is. `is_last_missing` says that no paper
    /// behind it is gone, so that it is the one that was taken away last.
    fn going(
        &self,
        paper: &Paper,
        seen: Option<Seen>,
        is_last_missing: bool,
    ) -> Result<Going, String> {
        let Paper { old, new, .. } = paper;
        let full = self.root.join(new);
        if old == new {
            return Err(format!(
                "{} lies in its place already. Nothing written. Make its note with lore new.",
                show_path(old)
            ));
        }
        let copy = match (&self.found, full.symlink_metadata()) {
            (Some(_), Ok(_)) => {
                let copy = look(&self.root, &full).map_err(|stopped| stopped.message())?;
                Some(copy.content)
            }
            _ => None,
        };
        let noted = self.found.as_ref().and_then(|record| record.checksum(new));
        let is_noted = |content: &[u8]| noted == Some(&*checksum(content));
        let hidden = || self.hidden(old, noted, is_last_missing);
        let (content, how) = match (copy, &seen) {
            (None, Some(seen)) => {
                // The copy is gone and another file has the old name, so the
                // hidden one may be the only one of its kind.
                if let Some((aside, _)) = hidden().filter(|(_, was)| *was != seen.content) {
                    return Err(format!(
                        "{} holds an earlier {}, because a run stopped. Nothing written. \
                         Give it another name, then run the same command again.",
                        show_path(&aside),
                        show_path(old)
                    ));
                }
                new::is_free(&self.root, folder_of(new), file_of(new), new)
                    .map_err(|cause| format!("{cause} Nothing written."))?;
                (seen.content.clone(), How::Copy)
            }
            (Some(copy), Some(seen)) if copy == seen.content => (copy, How::Copied),
            (Some(copy), Some(_)) if is_noted(&copy) => (copy, How::Changed),
            (Some(_), Some(_)) => {
                return Err(format!(
                    "Destination changed: {} is not what was copied from {}. Nothing \
                     further written. Compare the two, remove the one that you do not need, then \
                     run the same command again.",
                    show_path(new),
                    show_path(old)
                ))
            }
            (Some(copy), None) if is_noted(&copy) => {
                let how = match hidden() {
                    None => How::Gone,
                    Some((aside, content)) if content == copy => How::Hidden(aside),
                    Some((aside, _)) => How::Back(aside),
                };
                (copy, how)
            }
            (Some(_), None) => {
                return Err(match hidden() {
                    Some((aside, _)) => format!(
                        "Destination changed: {new} is not what was copied from {old}, and {old} \
                         lies under the name {aside} because a run stopped. Nothing further \
                         written. Give {aside} its old name back, compare it with {new} and \
                         remove {new} if you want to file {old}, then run the same command again."
                    ),
                    None => format!(
                        "Destination changed: {new} is not what was copied from {old}, and {old} \
                         is gone. Nothing further written. Compare {new} with your backup, then \
                         remove {UNFINISHED} or put {old} back and run again."
                    ),
                });
            }
            (None, None) => {
                return Err(match hidden() {
                    Some((aside, _)) => format!(
                        "{old} lies under the name {aside}, because a run stopped, and {new} is \
                         gone. Nothing written. Give it its old name back, then run the same \
                         command again."
                    ),
                    None => format!(
                        "{old} and {new} are both gone. Nothing written. Put one of them back, \
                         then run the same command again."
                    ),
                })
            }
        };
        Ok(Going {
            old: old.clone(),
            new: new.clone(),
            seen,
            content,
            how,
        })
    }

    /// The file to which a run gave a hidden name when it took `old` away, and
    /// what it holds.
    fn hidden(
        &self,
        old: &str,
        noted: Option<&str>,
        is_last_missing: bool,
    ) -> Option<(String, Vec<u8>)> {
        let record = self.found.as_ref()?;
        let beside = record.temporary.iter().filter(|file| {
            file.whole.is_some()
                && folder_of(&file.path) == folder_of(old)
                && is_temporary(file_of(&file.path))
                && file_id(&self.root.join(&file.path)) == file.id
        });
        beside
            .filter(|file| {
                let meta = self.root.join(&file.path).symlink_metadata();
                meta.is_ok_and(|meta| meta.is_file() && meta.len() > 0)
            })
            .filter_map(|file| {
                Some((
                    file.path.clone(),
                    read_path_bounded(&self.root.join(&file.path), MAX_OUTPUT_BYTES).ok()?,
                ))
            })
            .find(|(_, content)| is_last_missing || noted == Some(&*checksum(content)))
    }

    /// The note that is written, or the one that is there after a stop. That
    /// one may have been edited, and stays if it still names the papers.
    fn note(&self, path: &str, text: &str, goes: &[Going]) -> Result<Note, String> {
        let full = self.root.join(path);
        if self.found.is_none() || full.symlink_metadata().is_err() {
            new::is_free(&self.root, folder_of(path), file_of(path), path)
                .map_err(|cause| format!("{cause} Nothing written."))?;
            return Ok(Note {
                path: path.to_string(),
                text: text.to_string(),
                is_there: false,
            });
        }
        let refuse = |cause: &str| Err(format!("{path} {cause}, then run the same command again."));
        let seen = look(&self.root, &full).map_err(|stopped| stopped.message())?;
        let Ok(text) = String::from_utf8(seen.content) else {
            return refuse("is not UTF-8. Nothing further written. Save it as UTF-8");
        };
        let named = files_named_in(&text);
        for going in goes {
            let file = file_of(&going.new);
            if !named.iter().any(|name| name == file) {
                return refuse(&format!(
                    "does not name {file} in its label resource. Nothing further written. Name \
                     it there"
                ));
            }
        }
        Ok(Note {
            path: path.to_string(),
            text,
            is_there: true,
        })
    }

    /// Refuses a paper that is given twice or lies in the collection already.
    fn are_new(&self, goes: &[Going]) -> Result<(), String> {
        for (n, going) in goes.iter().enumerate() {
            for other in &goes[..n] {
                if other.old == going.old {
                    return Err(format!(
                        "{} is named twice. Nothing written.",
                        show_path(&going.old)
                    ));
                }
                if other.content == going.content {
                    return Err(same_file(&show_path(&going.old), &show_path(&other.old)));
                }
            }
        }
        let inbox = format!("{}/", self.settings.inbox.trim_end_matches('/'));
        for file in &self.walked.files {
            let name = file.path.display();
            if name.starts_with(&inbox) || self.settings.is_excluded(&name) {
                continue;
            }
            let Ok(size) = file.full.symlink_metadata().map(|meta| meta.len()) else {
                continue;
            };
            let alike = |going: &&Going| going.content.len() as u64 == size && going.old != name;
            for going in goes.iter().filter(alike) {
                let open = self.walked.open(file).ok();
                let content =
                    open.and_then(|open| read_bounded(&open, going.content.len() as u64).ok());
                let Some(content) = content else {
                    return Err(format!(
                        "{} cannot be read, and may be the same file as {}. Nothing written. \
                         Make it readable, then run again.",
                        show_path(&name),
                        show_path(&going.old)
                    ));
                };
                if content == going.content {
                    return Err(same_file(&show_path(&going.old), &show_path(&name)));
                }
            }
        }
        Ok(())
    }

    /// The places that lead to the paper `old`, which nobody changes. A paper
    /// that has a note already is refused.
    fn links_to(&self, old: &str) -> Result<Vec<String>, String> {
        if !self.is_inside(old) {
            return Ok(Vec::new());
        }
        let (links, mut notes) = leading_to(&self.root, &self.walked, self.settings, old);
        let shown_old = show_path(old);
        for (name, link) in links {
            let shown_name = show_path(&name);
            if link.kind == Kind::Label("resource") {
                return Err(format!(
                    "{shown_old} has a note already: {shown_name}. Nothing written. Move that \
                     note with lore move, and the paper goes along."
                ));
            }
            notes.push(format!(
                "{shown_name}:{}: a link leads to {shown_old}. It is not changed.",
                link.line
            ));
        }
        Ok(notes)
    }

    /// Files with a name of Lore's own in the folders of this run. Outside the
    /// collection only those that the record names in the folder of a source of
    /// this run.
    fn leftovers(
        &self,
        goes: &[Going],
        note: Option<&Note>,
        old: Option<&Replacement>,
        command: &str,
        names_arg: &[String],
    ) -> Vec<String> {
        let mut folders = BTreeSet::from([""]);
        let mut outside_folders = BTreeSet::new();
        let old_note = old.map(|old| old.seen.name.as_str()).or_else(|| {
            (command == "replace")
                .then(|| names_arg.first().map(|n| n.strip_prefix("./").unwrap_or(n)))
                .flatten()
        });
        for going in goes {
            if self.is_inside(&going.old) {
                let mut folder = folder_of(&going.old);
                while !folder.is_empty() {
                    folders.insert(folder);
                    folder = folder_of(folder);
                }
            } else {
                outside_folders.insert(folder_of(&going.old));
            }
            let mut folder = folder_of(&going.new);
            while !folder.is_empty() {
                folders.insert(folder);
                folder = folder_of(folder);
            }
        }
        for name in note
            .map(|note| note.path.as_str())
            .into_iter()
            .chain(old_note)
        {
            let mut folder = folder_of(name);
            while !folder.is_empty() {
                folders.insert(folder);
                folder = folder_of(folder);
            }
        }
        let names = self.walked.files.iter().filter_map(|f| f.path.as_str());
        let inside = names
            .filter(|name| folders.contains(folder_of(name)))
            .filter(|name| {
                let is_aside = self.found.is_some() && name.contains(".lore-aside");
                is_temporary(file_of(name)) || is_aside
            });
        let noted = self.found.iter().flat_map(|record| &record.temporary);
        let outside = noted.map(|file| &*file.path).filter(|name| {
            !self.is_inside(name)
                && is_temporary(file_of(name))
                && outside_folders.contains(folder_of(name))
        });
        inside.chain(outside).map(str::to_string).collect()
    }
}

/// The links in the documents of the collection that lead to its file `to`, each
/// with the name of its document, and what was not searched.
fn leading_to(
    root: &Path,
    walked: &walk::Tree,
    settings: &Config,
    to: &str,
) -> (Vec<(String, Reference)>, Vec<String>) {
    let tree = Tree::new(root, walked);
    let targets = Targets::new(&tree, settings);
    let place = Lead::To(Place::inside(to));
    let (mut links, mut notes) = (Vec::new(), Vec::new());
    for file in walked.files.iter().filter(|file| is_page(&file.path)) {
        let name = file.path.display();
        if settings.is_excluded(&name) || name == to {
            continue;
        }
        let open = walked.open(file).ok();
        let limit = settings.max_file_bytes;
        let content = open
            .and_then(|open| read_bounded(&open, limit).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let Some(content) = content else {
            notes.push(format!(
                "Not searched for links: {} (cannot be read).",
                show_path(&name)
            ));
            continue;
        };
        let page = Page::read(&content);
        let from = Place::Inside(file.path.clone());
        let is_wanted = |link: &Reference| !page.is_index && targets.lead(&from, link) == place;
        let found = page.references.iter().filter(|link| is_wanted(link));
        links.extend(found.map(|link| (name.to_string(), link.clone())));
    }
    (links, notes)
}

/// Says how many links lead to the document `name`, which has a successor now.
/// They stay as they are.
pub fn links_to_replaced(root: &Path, settings: &Config, name: &str) -> Vec<String> {
    let root = root.canonicalize().unwrap_or(root.to_path_buf());
    let (links, mut notes) = leading_to(&root, &walk(&root), settings, name);
    let is_link = |link: &&(String, Reference)| !matches!(link.1.kind, Kind::Label(_));
    let lead = match links.iter().filter(is_link).count() {
        0 => return notes,
        1 => "1 link leads".to_string(),
        n => format!("{n} links lead"),
    };
    notes.insert(
        0,
        format!("listed: {lead} to a replaced document ({name})."),
    );
    notes
}

fn same_file(one: &str, other: &str) -> String {
    format!("{one} is the same file as {other}. Nothing written.")
}

/// The files beside a note that its label `resource` names.
fn files_named_in(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Split::Block { yaml, .. } = frontmatter::split(text) else {
        return Vec::new();
    };
    let labels = frontmatter::parse(yaml).ok();
    let field = labels
        .iter()
        .flat_map(|labels| &labels.fields)
        .find(|field| field.key == "resource");
    let Some(field) = field else {
        return Vec::new();
    };
    let one = match &field.value {
        FieldValue::Scalar(text) => Some(text),
        _ => None,
    };
    let items = field.items.iter().flatten().map(|item| &item.text);
    let names = one.into_iter().chain(items);
    let plain = |name: &String| name.trim().trim_start_matches("./").to_string();
    names.map(plain).collect()
}

/// What came of the old files at the end of a run.
#[derive(Default)]
struct Outcome {
    /// Those that could not be removed.
    left: Vec<String>,
    /// Those that are other files since, each with its copy.
    changed: Vec<String>,
    /// What there is to say about files that were saved meanwhile.
    causes: Vec<String>,
}

impl Plan {
    /// Where each file goes, one line for each.
    pub fn head(&self, is_done: bool) -> Vec<String> {
        let (moves, writes) = if is_done {
            ("moved", "wrote")
        } else {
            ("move", "write")
        };
        let goes = |going: &&Going| !matches!(going.how, How::Gone | How::Changed | How::Back(_));
        let mut lines: Vec<String> = self
            .goes
            .iter()
            .filter(goes)
            .map(|going| {
                let folder = Path::new(folder_of(&going.old));
                let leaves = if folder.is_absolute() {
                    let masked = show_path(folder_of(&going.old));
                    match Path::new(&masked).file_name() {
                        Some(short) => format!(" (leaves {})", short.to_string_lossy()),
                        None => String::new(),
                    }
                } else {
                    String::new()
                };
                format!(
                    "{moves} {} -> {}{leaves}",
                    show_path(&going.old),
                    show_path(&going.new)
                )
            })
            .collect();
        if let Some(note) = self.note.as_ref().filter(|note| !note.is_there) {
            let line = format!("{writes} {}", show_path(&note.path));
            match (&mut lines[..], &self.goes[..]) {
                ([one], [_]) => *one += &format!("; {line}"),
                (_, [_]) => lines.push(line),
                (_, goes) => {
                    let files: Vec<&str> = goes.iter().map(|going| file_of(&going.new)).collect();
                    lines.push(format!("{line} with resource: [{}]", files.join(", ")));
                }
            }
        }
        lines
    }

    /// Whether this run writes the note.
    pub fn writes_note(&self) -> bool {
        self.note.as_ref().is_some_and(|note| !note.is_there)
    }

    /// What an earlier run has done, if this one finishes it.
    pub fn done_before(&self) -> Option<String> {
        if !self.is_rest {
            return None;
        }
        let is_copied = |going: &&Going| going.how != How::Copy;
        let mut done: Vec<String> = self
            .goes
            .iter()
            .filter(is_copied)
            .map(|going| show_path(&going.new))
            .collect();
        if let Some(note) = self.note.as_ref().filter(|note| note.is_there) {
            done.push(show_path(&note.path));
        }
        let what = match &*self.command {
            "replace" => "filing",
            _ => "copying",
        };
        Some(format!(
            "An earlier {} stopped after {what} {}.",
            self.command,
            done.join(", ")
        ))
    }

    /// Files with a name of Lore's own that the run did not clear, because
    /// nothing shows that Lore made them.
    pub fn left_over(&self) -> impl Iterator<Item = &String> {
        let is_there = |name: &&String| self.root.join(name).symlink_metadata().is_ok();
        self.leftovers.iter().filter(is_there)
    }

    /// Whether the run has nothing more to finish, also if it ended with
    /// something to say.
    pub fn is_over(&self) -> bool {
        self.root.join(UNFINISHED).symlink_metadata().is_err()
    }

    /// Files the papers, or finishes that.
    pub fn write(&self) -> Result<(), Stopped> {
        self.write_with(&|_, _| Ok(()))
    }

    fn write_with(&self, before: Before) -> Result<(), Stopped> {
        write::check_write_support(write::Platform::current(), write::WriteKind::MoveOrRemove)?;
        self.may_be_written(before)?;
        let mut record = self.record();
        // Also the text that names the files made for a moment must hold it.
        record.bind(&self.root);
        let mut copies = Vec::new();
        for going in &self.goes {
            copies.push(match &going.how {
                // It goes with the other files that a run has left, so its copy
                // is looked at before that.
                How::Hidden(aside) => Some(self.confirm(going, aside, before)?),
                // The paper that was copied may be hidden beside the new one.
                How::Changed => Some(self.confirm(going, &going.old, before)?),
                How::Back(aside) => {
                    let names = [aside, &going.old].map(Path::new);
                    write::give_back(&self.root, names[0], names[1])?;
                    None
                }
                _ => None,
            });
        }
        let has_hidden = self.goes.iter().any(|g| matches!(g.how, How::Hidden(_)));
        let clear_note = match &self.note {
            Some(note) if has_hidden && note.is_there => {
                let old: Vec<&str> = self
                    .goes
                    .iter()
                    .filter_map(|g| match &g.how {
                        How::Hidden(aside) => Some(aside.as_str()),
                        _ => None,
                    })
                    .collect();
                let place = Path::new(&note.path);
                let confirmed = write::confirm(&self.root, place, note.text.as_bytes(), before);
                Some(confirmed.map_err(|stopped| not_confirmed(stopped, &old.join(", ")))?)
            }
            _ => None,
        };
        for (going, _) in self.goes.iter().zip(&copies).filter(|(_, c)| c.is_some()) {
            let _ = before(Step::Remove, &going.old);
        }
        self.clear(&record, &copies, clear_note.as_ref());
        self.are_kept_or_copied(&copies, clear_note.as_ref())?;
        match &self.found {
            None => record.begin_with(&self.root, before)?,
            Some(found) if *found == record => {}
            // A paper may be another one since, so its checksum is noted anew.
            Some(_) => record.renew(&self.root)?,
        }
        let mut done = 0;
        self.write_all(record, before, &mut done)
            .map_err(|stopped| {
                if done == 0 && !self.is_rest {
                    let _ = Record::end(&self.root);
                    return Stopped {
                        left: Vec::new(),
                        ..stopped
                    };
                }
                let steps = self.steps();
                Stopped {
                    done: steps[..done].to_vec(),
                    left: steps[done..].to_vec(),
                    ..stopped
                }
            })
    }

    /// Stops the run if a paper or its note was lost before [`Plan::clear`]
    /// could remove what is left of the paper itself. That gets its name back,
    /// or stays as it is if the name is taken.
    fn are_kept_or_copied(
        &self,
        copies: &[Option<Confirmed>],
        note: Option<&Confirmed>,
    ) -> Result<(), Stopped> {
        let is_there = |name: &str| self.root.join(name).symlink_metadata().is_ok();
        let note_lost = note.filter(|note| !note.is_there());
        for (going, copy) in self.goes.iter().zip(copies) {
            let lost = copy.as_ref().filter(|copy| !copy.is_there()).or(note_lost);
            let Some(lost) = lost else {
                continue;
            };
            let kept = match &going.how {
                // It went while its copy was there.
                How::Hidden(aside) if !is_there(aside) => continue,
                How::Hidden(aside) => {
                    let names = [aside, &going.old].map(Path::new);
                    match write::give_back(&self.root, names[0], names[1]) {
                        Ok(()) => show_path(&going.old),
                        Err(_) => show_path(aside),
                    }
                }
                _ if copy.as_ref().is_some_and(|c| !c.is_there()) => {
                    let folder = folder_of(&going.old);
                    let left = self.left_over().filter(|name| folder_of(name) == folder);
                    let kept: Vec<String> = std::iter::once(&*going.old)
                        .chain(left.map(|name| &**name))
                        .map(show_path)
                        .collect();
                    kept.join(", ")
                }
                _ => continue,
            };
            return Err(lost.stop(&kept));
        }
        Ok(())
    }

    /// The steps of [`Plan::write_all`] by the files that they write.
    fn steps(&self) -> Vec<String> {
        let copies = self.goes.iter().filter(|going| going.how == How::Copy);
        let mut steps: Vec<String> = copies.map(|going| show_path(&going.new)).collect();
        let note = self.note.iter().filter(|note| !note.is_there);
        steps.extend(note.map(|note| show_path(&note.path)));
        steps.extend(self.old.iter().map(|old| show_path(&old.seen.name)));
        let removed = self.goes.iter().filter(|going| going.is_removed());
        steps.extend(removed.map(|going| format!("{} (removed)", show_path(&going.old))));
        steps
    }

    /// First the copies, then the note, then the label of an old document. Only
    /// when all of that is on the disk do the old files go.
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
        for (i, going) in self.goes.iter().enumerate() {
            if going.how != How::Copy {
                continue;
            }
            let Some(seen) = &going.seen else { continue };
            let source = Source::Like(&going.content, seen);
            let made = write::put(&self.root, Path::new(&going.new), source, log, before)?;
            record
                .borrow_mut()
                .set_id(&self.root, &going.new, made.id)?;
            made_files[i] = Some(made);
            *done += 1;
        }
        if let Some(note) = self.note.as_ref().filter(|note| !note.is_there) {
            let source = Source::Text(note.text.as_bytes());
            let _ = write::put(&self.root, Path::new(&note.path), source, log, before)?;
            *done += 1;
        }
        if let Some(old) = &self.old {
            write::replace_noted(std::slice::from_ref(old), log, before)?;
            *done += 1;
        }
        let goes = || self.goes.iter().filter(|going| going.is_removed());
        let mut copies = Vec::new();
        for going in &self.goes {
            copies.push(match going.is_removed() {
                true => Some(self.confirm(going, &going.old, before)?),
                false => None,
            });
        }
        let note_confirmed = if let (Some(note), Some(_)) = (&self.note, goes().next()) {
            let old: Vec<String> = goes().map(|going| show_path(&going.old)).collect();
            let place = Path::new(&note.path);
            let confirmed = write::confirm(&self.root, place, note.text.as_bytes(), before);
            Some(confirmed.map_err(|stopped| not_confirmed(stopped, &old.join(", ")))?)
        } else {
            None
        };
        let mut outcome = Outcome::default();
        for ((i, going), copy) in self.goes.iter().enumerate().zip(&copies) {
            match (&going.how, &going.seen, copy) {
                (How::Copy | How::Copied, Some(seen), Some(copy)) => {
                    let is_gone = self.take_away(
                        going,
                        seen,
                        copy,
                        note_confirmed.as_ref(),
                        log,
                        before,
                        &mut outcome,
                    )?;
                    if is_gone {
                        *done += 1;
                        if let Some(made) = &made_files[i] {
                            write::give_rights(
                                &self.root,
                                Path::new(&going.new),
                                made,
                                &going.content,
                                seen,
                                before,
                            )?;
                        }
                    }
                }
                (How::Changed | How::Back(_), ..) => outcome.keep_both(going),
                _ => {}
            }
        }
        if !outcome.left.is_empty() {
            return Err(Stopped {
                cause: format!(
                    "Copied and compared. {} could not be removed: remove it by hand.",
                    outcome.left.join(", ")
                ),
                next: "Then run the same command again.".to_string(),
                done: Vec::new(),
                left: Vec::new(),
                kept_aside: false,
            });
        }
        if let Some(note) = &self.note {
            let kept: Vec<&str> = self.goes.iter().map(|g| &*g.new).collect();
            if let Some(confirmed) = &note_confirmed {
                if !confirmed.is_there() {
                    return Err(confirmed.stop(&kept.join(", ")));
                }
            } else {
                let place = Path::new(&note.path);
                let confirmed = write::confirm(&self.root, place, note.text.as_bytes(), before);
                confirmed.map_err(|stopped| not_confirmed(stopped, &kept.join(", ")))?;
            }
        }
        before(Step::End, UNFINISHED).map_err(|e| Stopped {
            cause: format!("Could not remove {UNFINISHED}: {}.", e.kind()),
            next: AGAIN.to_string(),
            done: Vec::new(),
            left: Vec::new(),
            kept_aside: false,
        })?;
        Record::end(&self.root)?;
        if outcome.changed.is_empty() {
            return Ok(());
        }
        let mut causes = outcome.causes;
        causes.push(format!(
            "Source changed after copying. Both copies retained: {}.",
            outcome.changed.join(", ")
        ));
        Err(Stopped {
            cause: causes.join(" "),
            next: "Compare them and keep what you need.".to_string(),
            done: Vec::new(),
            left: Vec::new(),
            kept_aside: false,
        })
    }

    /// Makes sure that the copy of a paper is on the disk. If not, the paper
    /// stays where it is, under the name `old`.
    fn confirm<'a>(
        &self,
        going: &'a Going,
        old: &str,
        before: Before,
    ) -> Result<Confirmed<'a>, Stopped> {
        let place = Path::new(&going.new);
        write::confirm(&self.root, place, &going.content, before)
            .map_err(|stopped| not_confirmed(stopped, &show_path(old)))
    }

    /// Removes an old file and says whether it is gone. One that cannot go, or
    /// that is another file since, is noted in `outcome`. It stays, and the run
    /// stops, if its `copy` or `note` is not there any more.
    #[allow(clippy::too_many_arguments)]
    fn take_away(
        &self,
        going: &Going,
        seen: &Seen,
        copy: &Confirmed,
        note: Option<&Confirmed>,
        log: Option<&Log>,
        before: Before,
        outcome: &mut Outcome,
    ) -> Result<bool, Stopped> {
        let Err(stopped) = write::take_away(seen, Some(copy), note, log, before) else {
            // Another file may have come to the free name in between.
            if self.root.join(&going.old).symlink_metadata().is_ok() {
                outcome.keep_both(going);
            }
            return Ok(true);
        };
        if !copy.is_there() || note.is_some_and(|note| !note.is_there()) {
            return Err(stopped);
        }
        if write::compare(seen).is_ok() {
            outcome.left.push(show_path(&going.old));
            return Ok(false);
        }
        let now = look_anywhere(&self.root, &self.root.join(&going.old));
        if now.is_ok_and(|now| now.content != going.content) {
            // The text that was copied may have a name of its own by now.
            if stopped.kept_aside {
                outcome.causes.push(stopped.cause);
            }
            outcome.keep_both(going);
            return Ok(false);
        }
        Err(Stopped {
            next: AGAIN.to_string(),
            ..stopped
        })
    }

    /// Finds out, before the first write, whether every step will work.
    fn may_be_written(&self, before: Before) -> Result<(), Stopped> {
        for going in self.goes.iter().filter(|going| going.is_removed()) {
            if let Some(seen) = &going.seen {
                write::may_take_away(seen, before)?;
                write::compare(seen)?;
            }
        }
        if let Some(old) = &self.old {
            write::may_replace(&old.seen)?;
            write::compare(&old.seen)?;
        }
        write::may_write_into(&self.root, Path::new(""))?;
        let copies = self.goes.iter().filter(|going| going.how == How::Copy);
        let note = self.note.iter().filter(|note| !note.is_there);
        let news = copies.map(|going| &going.new);
        for new in news.chain(note.map(|note| &note.path)) {
            let mut folder = Path::new(folder_of(new));
            while !self.root.join(folder).is_dir() {
                folder = folder.parent().unwrap_or(Path::new(""));
            }
            write::may_write_into(&self.root, folder)?;
            write::may_link(&self.root, folder, None, new, before)?;
        }
        Ok(())
    }

    /// What this run means to do, with the checksum of every file.
    fn record(&self) -> Record {
        let mut writes = Vec::new();
        let mut note = |path: &str, content: &[u8]| {
            writes.push(Write {
                path: path.to_string(),
                is_written: false,
                checksum: Some(checksum(content)),
                id: self.found.as_ref().and_then(|found| found.id_of(path)),
            })
        };
        for going in &self.goes {
            note(&going.new, &going.content);
        }
        if let Some(Note { path, text, .. }) = &self.note {
            note(path, text.as_bytes());
        }
        if let Some(Replacement { seen, content }) = &self.old {
            note(&seen.name, content);
            note(&format!("{}.lore-aside", seen.name), &seen.content);
        }
        for going in &self.goes {
            note(&going.old, &going.content);
        }
        let here = std::env::current_dir().and_then(|here| here.canonicalize());
        let is_here = here.is_ok_and(|here| here == self.root);
        let folder = (!is_here).then_some(&*self.root);
        let call = call_of_filing(&self.command, &self.names, folder);
        let mut record = Record::new(&self.command, &[], call, Vec::new());
        record.names = self.names.clone();
        record.writes = writes;
        record
    }

    /// Removes what a stopped run has left. A paper itself, which it only gave
    /// another name, goes while one of the `copies` holds the same, or the old
    /// file does.
    fn clear(&self, record: &Record, copies: &[Option<Confirmed>], note: Option<&Confirmed>) {
        let mut known: Vec<&[u8]> = Vec::new();
        for going in &self.goes {
            known.push(&going.content);
        }
        if let Some(note) = &self.note {
            known.push(note.text.as_bytes());
        }
        if let Some(old) = &self.old {
            known.extend([&*old.content, &*old.seen.content]);
        }
        let found = self.found.as_ref();
        let old_note = self
            .old
            .as_ref()
            .map(|old| old.seen.name.as_str())
            .or_else(|| {
                (self.command == "replace")
                    .then(|| {
                        self.names
                            .first()
                            .map(|n| n.strip_prefix("./").unwrap_or(n))
                    })
                    .flatten()
            });
        let may_go = |name: &str, content: &[u8]| {
            let sum = checksum(content);
            let folder = folder_of(name);
            let is_paper = |going: &Going| {
                folder_of(&going.old) == folder && {
                    let noted = found.and_then(|found| found.checksum(&going.new));
                    going.content == content || noted == Some(&*sum)
                }
            };
            let papers: Vec<_> = self
                .goes
                .iter()
                .zip(copies)
                .filter(|(going, _)| is_paper(going))
                .collect();
            if !papers.is_empty() {
                return papers.into_iter().all(|(going, copy)| {
                    let is_copied = copy.as_ref().is_some_and(Confirmed::is_there)
                        && note.is_none_or(Confirmed::is_there);
                    let is_same =
                        |seen: &Seen| seen.content == content && write::compare(seen).is_ok();
                    going.content == content && is_copied
                        || going.seen.as_ref().is_some_and(is_same)
                });
            }
            if let Some(old_note) = old_note.filter(|note| folder_of(note) == folder) {
                let is_old_content = self
                    .old
                    .as_ref()
                    .is_some_and(|old| old.seen.content == content)
                    || found.and_then(|f| f.checksum(&format!("{old_note}.lore-aside")))
                        == Some(&*sum);
                if is_old_content && self.root.join(old_note).symlink_metadata().is_ok() {
                    return true;
                }
            }
            false
        };
        record.clear(&self.root, &self.leftovers, found, &known, &may_go);
    }
}

impl Going {
    /// Whether the old file still has to go.
    fn is_removed(&self) -> bool {
        matches!(self.how, How::Copy | How::Copied)
    }
}

impl Outcome {
    fn keep_both(&mut self, going: &Going) {
        self.changed
            .extend([show_path(&going.old), show_path(&going.new)]);
    }
}

/// Masks home paths and private segments in a path shown in a message.
fn show_path(path: &str) -> String {
    lore_core::privacy::show_native_path(lore_core::Paths::Revealed, Path::new(path))
}

/// The copy may not be on the disk, so the old files `old` stay.
fn not_confirmed(stopped: Stopped, old: &str) -> Stopped {
    let is_changed = stopped.cause.ends_with("changed while Lore was writing.");
    let cause = match is_changed {
        true => stopped.cause,
        false => "Destination durability could not be confirmed.".to_string(),
    };
    Stopped {
        cause: format!("{cause} Source retained: {old}."),
        next: AGAIN.to_string(),
        ..stopped
    }
}

/// Stops a run at every step, lets a person change the files in between, and
/// runs the same call again.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::outputs::FileId;
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::fs;
    use std::io;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SETTINGS: &str = "types:\n  insurance: {folder: insurance}\n";
    const NOTE: &str = "insurance/car.md";
    const TEXT: &str = "---\ntype: insurance\nresource: [car.pdf, car-annex-1.jpg]\n---\n";
    /// The old and the new place of each paper, and what it holds. The first
    /// one lies outside the collection.
    const PAPERS: [(&str, &str, &str); 2] = [
        ("Downloads/scan.pdf", "insurance/car.pdf", "scan"),
        (
            "affairs/inbox/back.jpg",
            "insurance/car-annex-1.jpg",
            "back",
        ),
    ];

    /// All files below a folder, each with its bytes.
    type Files = BTreeMap<String, Vec<u8>>;

    /// Stand in a record for the identity of a file that is still the one that
    /// was noted, and of one that is not.
    const OWN: FileId = Some((0, 0));
    const FOREIGN: FileId = Some((0, 1));

    /// The document that a replace changes, before and after it.
    const REPLACED: &str = "affairs/insurance/old.md";
    const BEFORE: &str = "---\ntype: insurance\n---\nold\n";
    const AFTER: &str = "---\ntype: insurance\nreplaced_by: car.md\n---\nold\n";

    /// A collection `affairs` and a folder `Downloads`, removed at the end. The
    /// calls in it are those of a replace if the second field says so.
    struct Scratch(PathBuf, bool);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Scratch {
        fn new() -> Scratch {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let time = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
            let name = format!("lore-put-{}-{time}-{n}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir(&folder).unwrap(); // fails if the folder exists
            let scratch = Scratch(folder.canonicalize().unwrap(), false);
            scratch.put("affairs/lore.yaml", SETTINGS);
            scratch.put(REPLACED, BEFORE);
            for (old, _, text) in PAPERS {
                scratch.put(old, text);
            }
            scratch
        }

        fn replacing() -> Scratch {
            let mut scratch = Scratch::new();
            scratch.1 = true;
            scratch
        }

        /// The files after a whole run.
        fn whole(&self) -> Files {
            let mut files = filed();
            if self.1 {
                files.insert(REPLACED.to_string(), AFTER.into());
            }
            files
        }

        /// The old document with the name of its successor, if it lacks that.
        fn old(&self) -> Option<Replacement> {
            let seen = look(&self.root(), &self.0.join(REPLACED)).unwrap();
            let text = String::from_utf8(seen.content.clone()).unwrap();
            let is_open = self.1 && !text.contains("replaced_by: ");
            let content = text.replacen("\n---\n", "\nreplaced_by: car.md\n---\n", 1);
            is_open.then(|| Replacement {
                seen,
                content: content.into_bytes(),
            })
        }

        fn root(&self) -> PathBuf {
            self.0.join("affairs")
        }

        fn put(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn remove(&self, name: &str) {
            fs::remove_file(self.0.join(name)).unwrap();
        }

        fn has(&self, name: &str) -> bool {
            self.0.join(name).symlink_metadata().is_ok()
        }

        fn files(&self) -> Files {
            fn collect(top: &Path, folder: &Path, found: &mut Files) {
                for entry in fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    let meta = path.symlink_metadata().unwrap();
                    if meta.is_dir() {
                        collect(top, &path, found);
                    } else if meta.is_file() {
                        let name = path.strip_prefix(top).unwrap();
                        let name = name.to_str().unwrap().to_string();
                        found.insert(name, fs::read(&path).unwrap());
                    }
                }
            }
            let mut found = Files::new();
            collect(&self.0, &self.0, &mut found);
            found
        }

        /// Gives each file in the record the identity that `of` says.
        fn note_ids(&self, text: &[u8], of: impl Fn(FileId, FileId) -> FileId) -> Vec<u8> {
            let mut record = Record::from_json(text).unwrap();
            for file in &mut record.temporary {
                file.id = of(file_id(&self.root().join(&file.path)), file.id);
            }
            for write in &mut record.writes {
                if write.id.is_some() {
                    write.id = of(file_id(&self.root().join(&write.path)), write.id);
                }
            }
            record.bind(&self.root());
            record.to_json().into_bytes()
        }

        /// What a kill at this moment leaves.
        fn stop(&self) -> Files {
            let mut files = self.files();
            if let Some(text) = files.get_mut(&record_name()) {
                *text = self.note_ids(text, |now, noted| match now == noted {
                    true => OWN,
                    false => FOREIGN,
                });
            }
            files
        }

        /// Puts everything back as it was at a [`Scratch::stop`].
        fn restore(&self, files: &Files) {
            for entry in fs::read_dir(&self.0).unwrap() {
                fs::remove_dir_all(entry.unwrap().path()).unwrap();
            }
            for (name, content) in files {
                let path = self.0.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, content).unwrap();
            }
            if let Some(text) = files.get(&record_name()) {
                let text = self.note_ids(text, |now, noted| match noted == OWN {
                    true => now,
                    false => noted,
                });
                fs::write(self.0.join(record_name()), text).unwrap();
            }
        }

        fn plan(&self) -> Result<Plan, String> {
            self.plan_with(&|_, _| Ok(()))
        }

        fn plan_with(&self, before: Before) -> Result<Plan, String> {
            let root = self.root();
            let papers = PAPERS.map(|(old, new, _)| {
                let given = self.0.join(old);
                Paper {
                    old: name_of(&root, &given).unwrap(),
                    given,
                    new: new.to_string(),
                }
            });
            let mut names: Vec<String> = papers.iter().map(|p| as_argument(&p.old)).collect();
            names.extend(["--type", "insurance", "--name", "car"].map(str::to_string));
            if self.1 {
                names.insert(0, "insurance/old.md".to_string());
            }
            let wish = Wish {
                command: if self.1 { "replace" } else { "put" },
                names: &names,
                papers: papers.to_vec(),
                note: Some((NOTE.to_string(), TEXT.to_string())),
                old: self.old(),
                write: true,
            };
            plan_with(&root, &Config::parse(SETTINGS).unwrap(), wish, None, before)
        }

        fn write_with(&self, before: Before) -> Result<(), String> {
            let written = self.plan_with(before)?.write_with(before);
            written.map_err(|stopped| stopped.message())
        }

        fn write(&self) -> Result<(), String> {
            self.write_with(&|_, _| Ok(()))
        }

        /// Runs to the end and returns what a kill right before each step would
        /// have left, without repetitions.
        fn stops(&self) -> Vec<(String, Files)> {
            let stops: RefCell<Vec<(String, Files)>> = RefCell::default();
            let take = |step: Step, name: &str| {
                let files = self.stop();
                let mut stops = stops.borrow_mut();
                if stops.last().is_none_or(|(_, last)| *last != files) {
                    stops.push((format!("{step:?} {name}"), files));
                }
                Ok(())
            };
            self.write_with(&take).unwrap();
            stops.into_inner()
        }
    }

    fn record_name() -> String {
        format!("affairs/{UNFINISHED}")
    }

    /// The files after a whole put.
    fn filed() -> Files {
        let mut files = Files::from([
            ("affairs/lore.yaml".to_string(), SETTINGS.into()),
            (REPLACED.to_string(), BEFORE.into()),
            (format!("affairs/{NOTE}"), TEXT.into()),
        ]);
        for (_, new, text) in PAPERS {
            files.insert(format!("affairs/{new}"), text.into());
        }
        files
    }

    /// The empty files that a stop left and that no record names. They could be
    /// anybody's, so they stay. One with a noted name counts too if it is
    /// another file: all runs of a test have the same process number, so a
    /// later one can take a name of an earlier one.
    fn unknown(stop: &Files) -> Files {
        let record = stop.get(&record_name());
        let record = record.and_then(|text| Record::from_json(text));
        let noted = record.map_or(Vec::new(), |record| record.temporary);
        // A record names a file outside the collection by its whole path.
        let is_noted = |name: &str| {
            noted.iter().filter(|file| file.id == OWN).any(|file| {
                format!("affairs/{}", file.path) == name
                    || Path::new(&file.path).is_absolute()
                        && file.path.ends_with(&format!("/{name}"))
            })
        };
        stop.iter()
            .filter(|(name, text)| is_temporary(file_of(name)) && text.is_empty())
            .filter(|(name, _)| !is_noted(name))
            .map(|(name, text)| (name.clone(), text.clone()))
            .collect()
    }

    /// The files `whole` after a run that finishes what `stop` left.
    fn finished(mut whole: Files, stop: &Files) -> Files {
        whole.extend(unknown(stop));
        whole
    }

    /// Does `run` right before `step` of the file whose name ends with `name`,
    /// once.
    fn at<'a>(
        step: Step,
        name: &'a str,
        run: impl Fn() -> io::Result<()> + 'a,
    ) -> impl Fn(Step, &str) -> io::Result<()> + 'a {
        let is_over = Cell::new(false);
        move |now, of| {
            if now != step || !of.ends_with(name) || is_over.replace(true) {
                return Ok(());
            }
            run()
        }
    }

    /// The files as a kill before `step` of `name` leaves them.
    fn stopped_at(step: Step, name: &str) -> Scratch {
        let scratch = Scratch::new();
        let stop = RefCell::new(None);
        let take = at(step, name, || {
            *stop.borrow_mut() = Some(scratch.stop());
            Ok(())
        });
        scratch.write_with(&take).unwrap();
        drop(take);
        let files = stop.into_inner().expect("a stop");
        scratch.restore(&files);
        scratch
    }

    #[test]
    fn put_14_g2_g20_and_g25_a_stop_at_every_step_is_finished() {
        a_stop_at_every_step_is_finished(&Scratch::new());
    }

    #[test]
    fn replace_12_g2_g20_and_g25_a_stop_at_every_step_is_finished() {
        a_stop_at_every_step_is_finished(&Scratch::replacing());
    }

    fn a_stop_at_every_step_is_finished(scratch: &Scratch) {
        let stops = scratch.stops();
        assert_eq!(scratch.files(), scratch.whole());
        assert!(stops.len() >= 12, "only {} stops", stops.len());
        for (step, files) in &stops {
            // Every paper is there whole at every moment.
            for (_, _, text) in PAPERS {
                let is_there = files.values().any(|now| now == text.as_bytes());
                assert!(is_there, "{step}: {text}");
            }
            scratch.restore(files);
            let written = scratch.write();
            assert_eq!(written, Ok(()), "{step}");
            let expected = finished(scratch.whole(), files);
            assert_eq!(scratch.files(), expected, "{step}");
        }
    }

    /// Each first stop whose number has this rest is followed by every second
    /// one. Several tests share them, so that they run side by side.
    fn a_run_that_stops_twice_is_finished(scratch: Scratch, rest: usize) {
        let firsts = scratch.stops();
        // The same files are finished in the same way, however they came to be.
        // The test above finishes what the first stops leave.
        let mut tried: BTreeSet<Files> = firsts.iter().map(|(_, files)| files.clone()).collect();
        let first_ones = tried.len();
        let begun = |(_, files): &(String, Files)| files.contains_key(&record_name());
        let firsts = firsts.into_iter().filter(begun);
        for (_, (first, files)) in firsts.enumerate().filter(|(n, _)| n % 3 == rest) {
            scratch.restore(&files);
            for (second, files) in scratch.stops() {
                if !tried.insert(files.clone()) {
                    continue;
                }
                scratch.restore(&files);
                let written = scratch.write();
                assert_eq!(written, Ok(()), "{first}, {second}");
                let expected = finished(scratch.whole(), &files);
                assert_eq!(scratch.files(), expected, "{first}, {second}");
            }
        }
        assert!(tried.len() > first_ones, "no second stop left other files");
    }

    #[test]
    fn put_14_a_run_that_stops_twice_is_finished_1() {
        a_run_that_stops_twice_is_finished(Scratch::new(), 0);
    }

    #[test]
    fn put_14_a_run_that_stops_twice_is_finished_2() {
        a_run_that_stops_twice_is_finished(Scratch::new(), 1);
    }

    #[test]
    fn put_14_a_run_that_stops_twice_is_finished_3() {
        a_run_that_stops_twice_is_finished(Scratch::new(), 2);
    }

    #[test]
    fn replace_12_a_run_that_stops_twice_is_finished_1() {
        a_run_that_stops_twice_is_finished(Scratch::replacing(), 0);
    }

    #[test]
    fn replace_12_a_run_that_stops_twice_is_finished_2() {
        a_run_that_stops_twice_is_finished(Scratch::replacing(), 1);
    }

    #[test]
    fn replace_12_a_run_that_stops_twice_is_finished_3() {
        a_run_that_stops_twice_is_finished(Scratch::replacing(), 2);
    }

    /// A file that a person saves with this text, or removes.
    type Edit<'a> = (&'a str, Option<&'a str>);

    const OLD: &str = PAPERS[1].0;
    const NEW: &str = "affairs/insurance/car-annex-1.jpg";

    #[test]
    fn put_14_and_g25_no_text_is_lost_if_a_person_changes_one_paper_after_a_stop() {
        no_text_is_lost_after(&[
            &[(OLD, Some("mine"))],
            &[(OLD, None)],
            &[(NEW, Some("mine"))],
            &[(NEW, None)],
        ]);
    }

    #[test]
    fn put_14_and_g25_no_text_is_lost_if_a_person_changes_the_note_after_a_stop() {
        let note = format!("affairs/{NOTE}");
        let edited = TEXT.replacen("---\n", "---\nmine: 1\n", 1);
        no_text_is_lost_after(&[
            &[(&note, Some(&edited))],
            &[(&note, Some("mine"))],
            &[(&note, None)],
        ]);
    }

    #[test]
    fn put_14_and_g25_no_text_is_lost_if_a_person_changes_both_papers_after_a_stop() {
        no_text_is_lost_after(&[
            &[(OLD, Some("mine")), (NEW, Some("mine too"))],
            &[(OLD, Some("mine")), (NEW, None)],
            &[(OLD, None), (NEW, None)],
            &[(OLD, None), (NEW, Some("mine"))],
        ]);
    }

    /// After each stop and each of these edits the same call finishes or
    /// refuses. Every text that lay under a name of its own, or under the
    /// hidden one that an old file gets, is still there.
    fn no_text_is_lost_after(edits: &[&[Edit]]) {
        no_text_is_lost(Scratch::new(), edits);
    }

    /// The old document of a replace is edited, so that its text is neither the
    /// one before nor the one after. The edit stays, and the successor is named.
    #[test]
    fn replace_12_an_edit_of_the_old_document_after_a_stop_is_kept() {
        let edited = BEFORE.replace("old\n", "mine\n");
        let edited_after = AFTER.replace("old\n", "mine\n");
        let scratch = Scratch::replacing();
        for (step, files) in scratch.stops() {
            scratch.restore(&files);
            let is_written = files[REPLACED] == AFTER.as_bytes();
            scratch.put(REPLACED, if is_written { &edited_after } else { &edited });
            assert_eq!(scratch.write(), Ok(()), "{step}");
            let mut expected = finished(scratch.whole(), &files);
            expected.insert(REPLACED.to_string(), edited_after.clone().into());
            assert_eq!(scratch.files(), expected, "{step}");
        }
    }

    #[test]
    fn replace_12_no_text_is_lost_if_a_person_changes_the_papers_after_a_stop() {
        no_text_is_lost(
            Scratch::replacing(),
            &[
                &[(OLD, Some("mine"))],
                &[(OLD, None)],
                &[(NEW, Some("mine"))],
                &[(NEW, None)],
            ],
        );
    }

    fn no_text_is_lost(scratch: Scratch, edits: &[&[Edit]]) {
        let stops = scratch.stops();
        // What Lore only began to write beside its target, or beside the
        // record, is no text of anybody.
        let is_text = |name: &str, text: &[u8]| {
            let is_begun = is_temporary(file_of(name))
                && ["affairs", "affairs/insurance"].contains(&folder_of(name));
            // A replace changes the old document, which has a test of its own.
            !is_begun && !text.is_empty() && name != record_name() && name != REPLACED
        };
        for (step, files) in &stops {
            for edits in edits {
                let what = format!("{step}, {edits:?}");
                scratch.restore(files);
                for (name, text) in *edits {
                    match text {
                        Some(text) => scratch.put(name, text),
                        None if scratch.has(name) => scratch.remove(name),
                        None => {}
                    }
                }
                let before = scratch.files();
                let written = scratch.write();
                let after = scratch.files();
                for (name, text) in &before {
                    let is_there = after.values().any(|now| now == text);
                    assert!(
                        is_there || !is_text(name, text),
                        "{what}: {name} is lost ({written:?})"
                    );
                }
                if written.is_ok() && files.contains_key(&record_name()) {
                    let left = after.keys().find(|name| name.contains(".lore-"));
                    assert_eq!(left, None, "{what}");
                }
            }
        }
    }

    #[test]
    fn put_16_a_new_scan_saved_after_the_stop_is_kept_beside_the_copy() {
        let scratch = stopped_at(Step::TakeAway, "inbox/back.jpg");
        scratch.put("affairs/inbox/back.jpg", "new scan");
        let message = scratch.write().unwrap_err();
        let both = "Source changed after copying. Both copies retained: inbox/back.jpg, \
                    insurance/car-annex-1.jpg.";
        assert!(message.starts_with(both), "{message}");
        let mut expected = filed();
        expected.insert("affairs/inbox/back.jpg".to_string(), "new scan".into());
        assert_eq!(scratch.files(), expected);
    }

    #[test]
    fn put_16_and_g6_a_new_scan_saved_during_the_run_is_kept() {
        for (step, name) in [
            (Step::Confirm, NOTE),
            (Step::TakeAway, "inbox/back.jpg"),
            (Step::Look, "inbox/back.jpg"),
            (Step::Remove, "inbox/back.jpg"),
        ] {
            let scratch = Scratch::new();
            // As an editor does it: a new file in place of the old one.
            let save = || {
                let new = scratch.0.join("new");
                fs::write(&new, "new scan")?;
                fs::rename(&new, scratch.root().join("inbox/back.jpg"))
            };
            let message = scratch.write_with(&at(step, name, save)).unwrap_err();
            let both = "Both copies retained: inbox/back.jpg, insurance/car-annex-1.jpg.";
            assert!(message.contains(both), "{step:?}: {message}");
            let mut expected = filed();
            expected.insert("affairs/inbox/back.jpg".to_string(), "new scan".into());
            assert_eq!(scratch.files(), expected, "{step:?}");
        }
    }

    #[test]
    fn put_10_and_g31_a_copy_that_may_not_be_on_the_disk_keeps_the_source() {
        let scratch = Scratch::new();
        let fail = at(Step::Confirm, "car-annex-1.jpg", || {
            Err(io::Error::other("no answer"))
        });
        let message = scratch.write_with(&fail).unwrap_err();
        let retained =
            "Destination durability could not be confirmed. Source retained: inbox/back.jpg.";
        assert!(message.starts_with(retained), "{message}");
        let files = scratch.files();
        for (old, new, text) in PAPERS {
            assert_eq!(files[old], text.as_bytes());
            assert_eq!(files[&format!("affairs/{new}")], text.as_bytes());
        }
        assert!(scratch.has(&record_name()));
        scratch.write().unwrap();
        assert_eq!(scratch.files(), filed());
    }

    #[test]
    fn put_10_a_source_that_cannot_be_removed_stays_and_is_named() {
        let scratch = Scratch::new();
        let fail = at(Step::TakeAway, "scan.pdf", || {
            Err(ErrorKind::PermissionDenied.into())
        });
        let message = scratch.write_with(&fail).unwrap_err();
        assert!(message.starts_with("Copied and compared. "), "{message}");
        let by_hand = "Downloads/scan.pdf could not be removed: remove it by hand.";
        assert!(message.contains(by_hand), "{message}");
        assert!(message.ends_with("Then run the same command again."));
        assert!(scratch.has("Downloads/scan.pdf"));
        assert!(!scratch.has("affairs/inbox/back.jpg"));
        // As the message says.
        scratch.remove("Downloads/scan.pdf");
        scratch.write().unwrap();
        assert_eq!(scratch.files(), filed());
    }

    #[test]
    fn put_10_and_g8_a_step_that_fails_stops_the_run_and_the_same_call_finishes() {
        for step in [Step::Fill, Step::Link] {
            // The disk is full at this one of the three new files.
            for full_at in 1..=3 {
                let scratch = Scratch::new();
                let begun = scratch.files();
                let count = Cell::new(0);
                let written = scratch.write_with(&|now, _| {
                    // Some steps are tried before the record is there.
                    if now == step && scratch.has(&record_name()) {
                        count.set(count.get() + 1);
                        if count.get() == full_at {
                            return Err(ErrorKind::StorageFull.into());
                        }
                    }
                    Ok(())
                });
                let message = written.unwrap_err();
                assert!(message.contains("no space left."), "{message}");
                if full_at == 1 {
                    assert!(message.contains("Nothing written."), "{message}");
                    assert_eq!(scratch.files(), begun);
                } else {
                    let done = format!("Done: {} of 5 files.", full_at - 1);
                    assert!(message.contains(&done), "{message}");
                }
                scratch.write().unwrap();
                assert_eq!(scratch.files(), filed(), "{step:?} {full_at}");
            }
        }
    }

    #[test]
    fn g8_a_replace_that_meets_a_full_disk_is_finished_by_the_same_call() {
        let scratch = Scratch::replacing();
        let full = at(Step::Fill, "insurance/old.md", || {
            Err(ErrorKind::StorageFull.into())
        });
        let message = scratch.write_with(&full).unwrap_err();
        assert!(message.contains("no space left."), "{message}");
        assert!(message.contains("Done: 3 of 6 files."), "{message}");
        let files = scratch.files();
        assert_eq!(files[REPLACED], BEFORE.as_bytes());
        for (old, _, text) in PAPERS {
            assert_eq!(files[old], text.as_bytes());
        }
        scratch.write().unwrap();
        assert_eq!(scratch.files(), scratch.whole());
    }

    #[test]
    fn g31_a_replace_keeps_the_source_too() {
        let scratch = Scratch::replacing();
        let fail = at(Step::Confirm, "car.pdf", || {
            Err(io::Error::other("no answer"))
        });
        let message = scratch.write_with(&fail).unwrap_err();
        let retained = "Destination durability could not be confirmed. Source retained: ";
        assert!(message.starts_with(retained), "{message}");
        for (old, _, text) in PAPERS {
            assert_eq!(scratch.files()[old], text.as_bytes());
        }
        scratch.write().unwrap();
        assert_eq!(scratch.files(), scratch.whole());
    }

    #[test]
    fn g6_and_g32_an_old_document_saved_during_a_replace_is_kept() {
        let edited = BEFORE.replace("old\n", "mine\n");
        for step in [Step::Compare, Step::CompareAgain, Step::Exchange] {
            let scratch = Scratch::replacing();
            // As an editor does it: a new file in place of the old one.
            let save = || {
                let new = scratch.0.join("new");
                fs::write(&new, &edited)?;
                fs::rename(&new, scratch.0.join(REPLACED))
            };
            let written = scratch.write_with(&at(step, "insurance/old.md", save));
            let message = written.unwrap_err();
            let files = scratch.files();
            assert_eq!(files[REPLACED], edited.as_bytes(), "{step:?}: {message}");
            for (old, _, text) in PAPERS {
                assert_eq!(files[old], text.as_bytes(), "{step:?}: {message}");
            }
            scratch.write().unwrap();
            let mut expected = scratch.whole();
            let both = AFTER.replace("old\n", "mine\n");
            expected.insert(REPLACED.to_string(), both.into());
            assert_eq!(scratch.files(), expected, "{step:?}");
        }
    }

    #[test]
    fn g28_a_disk_without_hard_links_is_refused_before_the_first_write() {
        for scratch in [Scratch::new(), Scratch::replacing()] {
            let begun = scratch.files();
            let no_links = |step, _: &str| match step {
                Step::Link => Err(io::Error::from(ErrorKind::Unsupported)),
                _ => Ok(()),
            };
            let message = scratch.write_with(&no_links).unwrap_err();
            assert_eq!(
                message,
                "This disk cannot protect a new file from being overwritten. Nothing written."
            );
            assert_eq!(scratch.files(), begun);
        }
    }

    #[cfg(unix)]
    #[test]
    fn g33_a_folder_exchanged_for_a_link_during_the_run_stops_it() {
        for scratch in [Scratch::new(), Scratch::replacing()] {
            fs::create_dir(scratch.0.join("other")).unwrap();
            let exchange = || {
                let folder = scratch.root().join("insurance");
                fs::rename(&folder, scratch.0.join("away"))?;
                std::os::unix::fs::symlink(scratch.0.join("other"), folder)
            };
            let message = scratch
                .write_with(&at(Step::Fill, NOTE, exchange))
                .unwrap_err();
            let cause = "insurance/ is now a link that leads elsewhere. Stopped.";
            assert!(message.starts_with(cause), "{message}");
            assert_eq!(fs::read_dir(scratch.0.join("other")).unwrap().count(), 0);
            let files = scratch.files();
            for (old, _, text) in PAPERS {
                assert_eq!(files[old], text.as_bytes());
            }
        }
    }

    #[test]
    fn g20_a_copy_that_was_changed_stops_the_call_and_nothing_is_removed() {
        let scratch = stopped_at(Step::TakeAway, "inbox/back.jpg");
        scratch.put("affairs/insurance/car-annex-1.jpg", "mine");
        let begun = scratch.files();
        let message = scratch.write().unwrap_err();
        assert!(message.starts_with("Destination changed: "), "{message}");
        assert_eq!(scratch.files(), begun);
        // Removing only the source still refuses: the file at the target does
        // not match what was copied from the source.
        scratch.remove("affairs/inbox/back.jpg");
        let message = scratch.write().unwrap_err();
        assert!(message.starts_with("Destination changed: "), "{message}");
        assert!(scratch.has(&record_name()));
        // Putting the source back and removing the foreign target lets the
        // same call finish.
        scratch.put("affairs/inbox/back.jpg", "back");
        scratch.remove("affairs/insurance/car-annex-1.jpg");
        scratch.write().unwrap();
        assert_eq!(scratch.files(), filed());
    }

    #[test]
    fn g20_a_paper_that_is_gone_at_both_places_is_not_taken_for_filed() {
        let scratch = stopped_at(Step::TakeAway, "inbox/back.jpg");
        scratch.remove("affairs/inbox/back.jpg");
        scratch.remove("affairs/insurance/car-annex-1.jpg");
        let message = scratch.write().unwrap_err();
        assert!(message.contains("are both gone"), "{message}");
        assert!(scratch.has(&record_name()));
    }

    /// What another program can do to a copy: write into the file, put another
    /// file in its place, also one with the same bytes, or remove it.
    const LOSSES: [&str; 4] = ["written into", "another file", "the same bytes", "removed"];

    /// Does that to the file `name`, which holds `text`.
    fn lose(scratch: &Scratch, name: &str, text: &str, loss: &str) -> io::Result<()> {
        let (path, new) = (scratch.0.join(name), scratch.0.join("new"));
        let saved = if loss == "the same bytes" {
            text
        } else {
            "mine"
        };
        match loss {
            "written into" => fs::write(path, saved),
            "removed" => fs::remove_file(path),
            _ => fs::write(&new, saved).and_then(|()| fs::rename(new, path)),
        }
    }

    /// What Lore says after that about the source `old` and its copy `new`.
    fn both_named(old: &str, new: &str, loss: &str) -> String {
        match loss {
            "removed" => format!("{old}."),
            _ => format!("{old} and {new}."),
        }
    }

    #[test]
    fn put_10_and_g31_a_copy_that_is_lost_before_the_source_goes_keeps_it() {
        let (old, new, text) = PAPERS[0];
        let copy = format!("affairs/{new}");
        for (step, name) in [
            (Step::Confirm, "car-annex-1.jpg"),
            (Step::Confirm, NOTE),
            (Step::TakeAway, "scan.pdf"),
            (Step::Look, "scan.pdf"),
            (Step::Remove, "scan.pdf"),
        ] {
            for loss in LOSSES {
                for scratch in [Scratch::new(), Scratch::replacing()] {
                    let what = format!("{step:?} {name}, {loss}");
                    let lose = at(step, name, || lose(&scratch, &copy, text, loss));
                    let message = scratch.write_with(&lose).unwrap_err();
                    let both = both_named(old, new, loss);
                    assert!(message.contains(&both), "{what}: {message}");
                    let files = scratch.files();
                    assert_eq!(files[old], text.as_bytes(), "{what}");
                    assert_eq!(scratch.has(&copy), loss != "removed", "{what}");
                    assert!(scratch.has(&record_name()), "{what}");
                    let hidden = files.keys().find(|name| is_temporary(file_of(name)));
                    assert_eq!(hidden, None, "{what}");
                    // As the message says.
                    if scratch.has(&copy) {
                        scratch.remove(&copy);
                    }
                    scratch.write().unwrap();
                    assert_eq!(scratch.files(), scratch.whole(), "{what}");
                }
            }
        }
    }

    /// A stopped run left the source under its hidden name.
    #[test]
    fn put_14_and_g31_a_hidden_source_comes_back_if_its_copy_is_lost() {
        for loss in LOSSES {
            let scratch = stopped_at(Step::Look, "inbox/back.jpg");
            assert!(!scratch.has(OLD));
            let lose = at(Step::Remove, "inbox/back.jpg", || {
                lose(&scratch, NEW, "back", loss)
            });
            let message = scratch.write_with(&lose).unwrap_err();
            let both = both_named("inbox/back.jpg", "insurance/car-annex-1.jpg", loss);
            assert!(message.contains(&both), "{loss}: {message}");
            assert_eq!(scratch.files()[OLD], b"back", "{loss}");
            assert!(scratch.has(&record_name()), "{loss}");
            if scratch.has(NEW) {
                scratch.remove(NEW);
            }
            scratch.write().unwrap();
            assert_eq!(scratch.files(), filed(), "{loss}");
        }
    }

    #[test]
    fn put_16_and_g31_a_new_scan_and_a_lost_copy_leave_all_three() {
        let all_there = |scratch: &Scratch, message: &str| {
            for text in ["back", "new scan", "mine"] {
                let is_there = scratch.files().values().any(|now| now == text.as_bytes());
                assert!(is_there, "{text}: {message}");
            }
        };
        // During the run, right before the source would go.
        let scratch = Scratch::new();
        let save = || {
            fs::write(scratch.0.join(OLD), "new scan")?;
            fs::write(scratch.0.join(NEW), "mine")
        };
        let written = scratch.write_with(&at(Step::Remove, "inbox/back.jpg", save));
        let message = written.unwrap_err();
        let both = "inbox/back.jpg.lore-aside and insurance/car-annex-1.jpg.";
        assert!(message.contains(both), "{message}");
        all_there(&scratch, &message);
        // After a stop that left the source under its hidden name.
        let scratch = stopped_at(Step::Look, "inbox/back.jpg");
        scratch.put(OLD, "new scan");
        let lose = at(Step::Remove, "inbox/back.jpg", || {
            fs::write(scratch.0.join(NEW), "mine")
        });
        let message = scratch.write_with(&lose).unwrap_err();
        let both = "Both are kept: inbox/back.jpg, inbox/.lore-";
        assert!(message.contains(both), "{message}");
        all_there(&scratch, &message);
    }

    #[test]
    fn beside_preserves_lore_aside_suffix_for_private_source_name_with_three_versions() {
        for (existing_aside, expected_suffix) in [(false, ".lore-aside"), (true, ".lore-aside-2")] {
            let scratch = Scratch::new();
            let private_src = "inbox/scan-someone@corp.test.pdf";
            scratch.put(&format!("affairs/{private_src}"), "first version");
            if existing_aside {
                scratch.put(
                    &format!("affairs/{private_src}.lore-aside"),
                    "earlier aside",
                );
            }
            let root = scratch.root();
            let settings = Config::load_from_collection(&root).unwrap();
            let names = vec![private_src.to_string()];
            let papers = vec![Paper {
                given: root.join(private_src),
                old: private_src.to_string(),
                new: "insurance/private-scan.pdf".to_string(),
            }];
            let wish = Wish {
                command: "put",
                names: &names,
                papers,
                note: Some((
                    "insurance/private-scan.md".to_string(),
                    "---\ntype: insurance\nresource: private-scan.pdf\n---\n".to_string(),
                )),
                old: None,
                write: true,
            };
            let plan = plan(&root, &settings, wish, None).unwrap();
            // At Step::Look the original source has been renamed to its hidden temp file.
            // Writing a new file at the original path and failing Step::Look forces
            // set_aside() + both_kept() so three versions exist and put.rs:1246 checks
            // stopped.cause.contains(".lore-aside").
            let save = at(Step::Look, private_src, || {
                fs::write(root.join(private_src), "second version")?;
                Err(io::Error::other("concurrent save"))
            });
            let message = plan.write_with(&save).unwrap_err().message();
            assert!(
                !message.contains("someone@corp.test"),
                "message leaked private email: {message}"
            );
            assert!(
                message.contains("was saved while Lore wrote. Both are kept:"),
                "put.rs:1246 dropped the kept third-version message: {message}"
            );
            let expected_aside = format!("inbox/[hidden]{expected_suffix}");
            assert!(
                message.contains(&expected_aside),
                "expected `{expected_aside}` in message: {message}"
            );
            // All three versions must exist on disk with their expected contents.
            let files = scratch.files();
            assert_eq!(
                files["affairs/insurance/private-scan.pdf"],
                b"first version"
            );
            assert_eq!(files[&format!("affairs/{private_src}")], b"second version");
            assert_eq!(
                files[&format!("affairs/{private_src}{expected_suffix}")],
                b"first version"
            );
            if existing_aside {
                assert_eq!(
                    files[&format!("affairs/{private_src}.lore-aside")],
                    b"earlier aside"
                );
            }
        }
    }

    #[test]
    fn beside_masks_private_segment_below_lore_aside_parent_and_keeps_long_name_temp_message() {
        // Case A: parent folder name contains `.lore-aside` and a subfolder below it
        // holds a private name; rename to `.lore-aside` fails (name > 255 bytes with
        // `.lore-aside`), so the kept third version stays as `.lore-*.tmp` inside that
        // folder. `beside()` must still mask the private segment below `archive.lore-aside`,
        // and `put` must still keep the third-version message naming `.lore-` via `kept_aside`.
        let scratch = Scratch::new();
        let long_name = format!("{}.pdf", "a".repeat(246));
        let private_dir = "inbox/archive.lore-aside/someone@corp.test";
        let private_src = format!("{private_dir}/{long_name}");
        scratch.put(&format!("affairs/{private_src}"), "first version");
        let root = scratch.root();
        let settings = Config::load_from_collection(&root).unwrap();
        let names = vec![private_src.clone()];
        let papers = vec![Paper {
            given: root.join(&private_src),
            old: private_src.clone(),
            new: "insurance/long-scan.pdf".to_string(),
        }];
        let wish = Wish {
            command: "put",
            names: &names,
            papers,
            note: Some((
                "insurance/long-scan.md".to_string(),
                "---\ntype: insurance\nresource: long-scan.pdf\n---\n".to_string(),
            )),
            old: None,
            write: true,
        };
        let plan = plan(&root, &settings, wish, None).unwrap();
        let save = at(Step::Look, &private_src, || {
            fs::write(root.join(&private_src), "second version")?;
            Err(io::Error::other("concurrent save"))
        });
        let message = plan.write_with(&save).unwrap_err().message();
        assert!(
            !message.contains("someone@corp.test"),
            "beside() leaked private folder below archive.lore-aside: {message}"
        );
        assert!(
            message.contains("was saved while Lore wrote. Both are kept:"),
            "put.rs dropped third-version message when rename to .lore-aside failed: {message}"
        );
        assert!(
            message.contains("inbox/archive.lore-aside/[hidden]/.lore-"),
            "expected masked temp path in message: {message}"
        );
        // All three versions must exist on disk with their expected contents.
        let files = scratch.files();
        assert_eq!(files["affairs/insurance/long-scan.pdf"], b"first version");
        assert_eq!(files[&format!("affairs/{private_src}")], b"second version");
        let temp_prefix = format!("affairs/{private_dir}/.lore-");
        let kept_temp = files
            .iter()
            .find(|(k, _)| k.starts_with(&temp_prefix) && k.ends_with(".tmp"));
        assert_eq!(
            kept_temp.map(|(_, v)| v.as_slice()),
            Some(&b"first version"[..]),
            "expected third version under {temp_prefix}*.tmp"
        );
    }

    #[test]
    fn long_source_name_keeps_third_version_under_temp_file_and_names_it() {
        // Without `.lore-aside` anywhere in the folder path, a 250-byte file name
        // cannot be renamed to `<name>.lore-aside` (> 255 bytes), so the third
        // version stays under `.lore-*.tmp` and put.rs must still include the
        // `both_kept` message via `stopped.kept_aside`.
        let scratch = Scratch::new();
        let long_name = format!("{}.pdf", "b".repeat(246));
        let src = format!("inbox/{long_name}");
        scratch.put(&format!("affairs/{src}"), "first version");
        let root = scratch.root();
        let settings = Config::load_from_collection(&root).unwrap();
        let names = vec![src.clone()];
        let papers = vec![Paper {
            given: root.join(&src),
            old: src.clone(),
            new: "insurance/long-plain.pdf".to_string(),
        }];
        let wish = Wish {
            command: "put",
            names: &names,
            papers,
            note: Some((
                "insurance/long-plain.md".to_string(),
                "---\ntype: insurance\nresource: long-plain.pdf\n---\n".to_string(),
            )),
            old: None,
            write: true,
        };
        let plan = plan(&root, &settings, wish, None).unwrap();
        let save = at(Step::Look, &src, || {
            fs::write(root.join(&src), "second version")?;
            Err(io::Error::other("concurrent save"))
        });
        let message = plan.write_with(&save).unwrap_err().message();
        assert!(
            message.contains("was saved while Lore wrote. Both are kept:"),
            "put.rs dropped third-version message when rename to .lore-aside failed: {message}"
        );
        assert!(
            message.contains("and inbox/.lore-"),
            "expected temp file name in message: {message}"
        );
        let files = scratch.files();
        assert_eq!(files["affairs/insurance/long-plain.pdf"], b"first version");
        assert_eq!(files[&format!("affairs/{src}")], b"second version");
        let kept_temp = files
            .iter()
            .find(|(k, _)| k.starts_with("affairs/inbox/.lore-") && k.ends_with(".tmp"));
        assert_eq!(
            kept_temp.map(|(_, v)| v.as_slice()),
            Some(&b"first version"[..]),
            "expected third version under affairs/inbox/.lore-*.tmp"
        );
    }

    /// The hidden name of the source in the folder `folder`.
    fn hidden_in(scratch: &Scratch, folder: &str) -> String {
        let files = scratch.files();
        let mut hidden = files
            .keys()
            .filter(|name| folder_of(name) == folder && is_temporary(file_of(name)));
        hidden.next().expect("a hidden file").clone()
    }

    #[test]
    fn put_14_and_g25_a_hidden_source_that_was_shortened_stays() {
        // As the last one that was taken away it gets its name back.
        let scratch = stopped_at(Step::Look, "scan.pdf");
        scratch.put(&hidden_in(&scratch, "Downloads"), "sc");
        let message = scratch.write().unwrap_err();
        assert!(message.contains("Both copies retained: "), "{message}");
        assert_eq!(scratch.files()[PAPERS[0].0], b"sc");

        // If the other source is gone too, it stays as it is and is named.
        let scratch = stopped_at(Step::Look, "scan.pdf");
        let hidden = hidden_in(&scratch, "Downloads");
        scratch.put(&hidden, "sc");
        scratch.remove(OLD);
        let plan = scratch.plan().unwrap();
        plan.write().unwrap();
        let mut expected = filed();
        expected.insert(hidden.clone(), "sc".into());
        assert_eq!(scratch.files(), expected);
        let named: Vec<_> = plan.left_over().collect();
        assert!(matches!(&named[..], [one] if one.ends_with(&hidden)));
    }

    #[test]
    fn put_14_and_g25_a_half_written_copy_goes() {
        let scratch = stopped_at(Step::Fill, "insurance/car.pdf");
        scratch.put(&hidden_in(&scratch, "affairs/insurance"), "sc");
        scratch.write().unwrap();
        assert_eq!(scratch.files(), filed());
    }

    #[test]
    fn g25_a_call_that_is_refused_leaves_no_file() {
        for begin in [Scratch::new as fn() -> Scratch, Scratch::replacing] {
            let mut tried = 0;
            loop {
                let scratch = begin();
                let begun = scratch.files();
                let (count, is_refused) = (Cell::new(0), Cell::new(false));
                let written = scratch.write_with(&|_, _| {
                    let n = count.replace(count.get() + 1);
                    if n < tried || is_refused.get() || scratch.has(&record_name()) {
                        return Ok(());
                    }
                    is_refused.set(true);
                    Err(ErrorKind::PermissionDenied.into())
                });
                if !is_refused.get() {
                    break;
                }
                assert!(written.is_err(), "step {tried}");
                assert_eq!(scratch.files(), begun, "step {tried}");
                tried += 1;
            }
            assert!(tried >= 4, "only {tried} steps before the record");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_paper_made_private_keeps_narrower_rights_during_and_after_a_stop() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| fs::Permissions::from_mode(m);
        for scratch in [Scratch::new(), Scratch::replacing()] {
            let src = scratch.0.join(PAPERS[0].0);
            let dst = scratch.root().join(PAPERS[0].1);
            fs::set_permissions(&src, mode(0o644)).unwrap();
            // Narrowed right before take_away removes the source: the copy
            // started owner-only and stays owner-only.
            let narrow = at(Step::TakeAway, "scan.pdf", || {
                fs::set_permissions(&src, mode(0o600))
            });
            let message = scratch.write_with(&narrow).unwrap_err();
            assert!(
                message.contains("The rights or the access list of"),
                "{message}"
            );
            assert!(src.exists());
            assert_eq!(
                fs::metadata(&src).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600
            );
            // Resuming finishes while leaving the existing copy untouched.
            scratch.write().unwrap();
            assert!(!src.exists());
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // Existing destination on retry keeps its exact rights (0444 stays
        // 0444, 0600 stays 0600, neither wider nor narrower).
        for (src_mode, dst_mode) in [(0o600, 0o444), (0o644, 0o600), (0o600, 0o644)] {
            let scratch = stopped_at(Step::TakeAway, "scan.pdf");
            let src = scratch.0.join(PAPERS[0].0);
            let dst = scratch.root().join(PAPERS[0].1);
            fs::set_permissions(&src, mode(src_mode)).unwrap();
            fs::set_permissions(&dst, mode(dst_mode)).unwrap();
            scratch.write().unwrap();
            assert!(!src.exists());
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                dst_mode
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_chmod_or_exchanged_copy_is_reported_by_put_and_replace() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| fs::Permissions::from_mode(m);
        // Fresh run: chmod failing at the end returns an error and leaves the
        // copy owner-only.
        for scratch in [Scratch::new(), Scratch::replacing()] {
            let src = scratch.0.join(PAPERS[0].0);
            let dst = scratch.root().join(PAPERS[0].1);
            fs::set_permissions(&src, mode(0o644)).unwrap();
            let fail = at(Step::Rights, "car.pdf", || {
                Err(ErrorKind::PermissionDenied.into())
            });
            let message = scratch.write_with(&fail).unwrap_err();
            assert!(
                message.contains("Could not set the rights of insurance/car.pdf"),
                "{message}"
            );
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // If somebody sets the copy to 0400 before the end, it stays 0400 and
        // Lore says so.
        for scratch in [Scratch::new(), Scratch::replacing()] {
            let src = scratch.0.join(PAPERS[0].0);
            let dst = scratch.root().join(PAPERS[0].1);
            fs::set_permissions(&src, mode(0o644)).unwrap();
            let set_0400 = at(Step::Rights, "car.pdf", || {
                fs::set_permissions(&dst, mode(0o400))
            });
            let message = scratch.write_with(&set_0400).unwrap_err();
            assert!(
                message.contains("Its rights were not changed."),
                "{message}"
            );
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o400
            );
            scratch.write().unwrap();
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o400
            );
            fs::set_permissions(&dst, mode(0o644)).unwrap();
        }
        // Second try with an unreadable source: Lore restricts its own copy,
        // reports a failed chmod without claiming success, and leaves an
        // editor-exchanged copy alone.
        let probe = Scratch::new();
        let src = probe.0.join(PAPERS[0].0);
        fs::set_permissions(&src, mode(0o000)).unwrap();
        let unreadable = fs::File::open(&src).is_err();
        fs::set_permissions(&src, mode(0o644)).unwrap();
        if !unreadable {
            eprintln!("skipped: this user may read mode 000 files");
            return;
        }
        let scratch = stopped_at(Step::TakeAway, "scan.pdf");
        let src = scratch.0.join(PAPERS[0].0);
        let dst = scratch.root().join(PAPERS[0].1);
        fs::set_permissions(&dst, mode(0o644)).unwrap();
        fs::set_permissions(&src, mode(0o000)).unwrap();
        let fail = at(Step::Rights, "car.pdf", || {
            Err(ErrorKind::PermissionDenied.into())
        });
        let message = scratch.write_with(&fail).unwrap_err();
        assert!(
            message.contains("Could not make insurance/car.pdf readable for its owner only:")
                && !message.contains("was made readable"),
            "{message}"
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o644
        );
        // Without failure, Lore's own copy becomes owner-only.
        let message = scratch.write().unwrap_err();
        assert!(
            message.contains("insurance/car.pdf was made readable for its owner only."),
            "{message}"
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // An editor-exchanged file with the same bytes is left untouched.
        let editor = scratch.0.join("editor.pdf");
        fs::write(&editor, PAPERS[0].2).unwrap();
        fs::set_permissions(&editor, mode(0o644)).unwrap();
        fs::rename(&editor, &dst).unwrap();
        let message = scratch.write().unwrap_err();
        fs::set_permissions(&src, mode(0o644)).unwrap();
        assert!(
            message.contains(
                "insurance/car.pdf was left alone because it is not the file Lore wrote."
            ),
            "{message}"
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o644
        );

        // If another program writes into the copy and makes it unreadable
        // during put, cleanup keeps both the source and the edited copy and
        // names the copy.
        let scratch = Scratch::new();
        let src = scratch.0.join(PAPERS[0].0);
        let dst = scratch.root().join(PAPERS[0].1);
        fs::set_permissions(&src, mode(0o644)).unwrap();
        let folder = scratch.root().join("insurance");
        let fired = Cell::new(false);
        let edit_and_lock = |step: Step, name: &str| {
            if step != Step::Link
                || !name.ends_with("car.pdf")
                || !scratch.has(&record_name())
                || fired.replace(true)
            {
                return Ok(());
            }
            let temp = fs::read_dir(&folder)?
                .flatten()
                .map(|entry| entry.path())
                .find(|path| {
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(is_temporary)
                })
                .ok_or_else(|| io::Error::from(ErrorKind::NotFound))?;
            fs::write(&temp, "edited during put")?;
            fs::set_permissions(&temp, mode(0o000))
        };
        let message = scratch.write_with(&edit_and_lock).unwrap_err();
        assert!(
            message.contains("insurance/car.pdf") && message.contains("Both are kept"),
            "{message}"
        );
        assert_eq!(fs::read(&src).unwrap(), PAPERS[0].2.as_bytes());
        assert!(dst.exists());
        fs::set_permissions(&dst, mode(0o644)).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"edited during put");
    }

    #[test]
    fn a_damaged_record_pointing_at_an_unrelated_absolute_file_stops_and_keeps_it() {
        let scratch = stopped_at(Step::TakeAway, "scan.pdf");
        let other = scratch.0.join("elsewhere");
        fs::create_dir_all(&other).unwrap();
        let victim = other.join(".lore-999-0.tmp");
        fs::write(&victim, "precious").unwrap();
        let mut record = Record::from_json(&scratch.files()[&record_name()]).unwrap();
        record.temporary.push(Temporary {
            path: victim.to_string_lossy().into_owned(),
            id: file_id(&victim),
            whole: Some((8, checksum(b"precious"))),
        });
        record.bind(&scratch.root());
        scratch.put(&record_name(), &record.to_json());
        let message = scratch.write().unwrap_err();
        assert!(message.contains("is damaged"), "{message}");
        assert_eq!(fs::read_to_string(&victim).unwrap(), "precious");
        assert!(scratch.has(&record_name()));
    }

    #[test]
    fn an_unrelated_file_taking_a_finished_target_stops_the_retry() {
        let scratch = stopped_at(Step::TakeAway, "inbox/back.jpg");
        assert!(!scratch.has(PAPERS[0].0));
        scratch.put("affairs/insurance/car.pdf", "unrelated");
        let message = scratch.write().unwrap_err();
        assert!(message.starts_with("Destination changed: "), "{message}");
        assert!(scratch.has(OLD));
        assert!(scratch.has(&record_name()));
        assert_eq!(scratch.files()["affairs/insurance/car.pdf"], b"unrelated");
    }

    #[test]
    fn losing_the_note_before_removing_a_source_keeps_the_source_and_record() {
        let note_path = format!("affairs/{NOTE}");
        for (step, name) in [
            (Step::TakeAway, "scan.pdf"),
            (Step::Look, "scan.pdf"),
            (Step::Remove, "scan.pdf"),
            (Step::TakeAway, "inbox/back.jpg"),
            (Step::Look, "inbox/back.jpg"),
            (Step::Remove, "inbox/back.jpg"),
        ] {
            for loss in ["removed", "written into"] {
                for scratch in [Scratch::new(), Scratch::replacing()] {
                    let what = format!("{step:?} {name}, {loss}");
                    let lose_note = at(step, name, || lose(&scratch, &note_path, TEXT, loss));
                    let message = scratch.write_with(&lose_note).unwrap_err();
                    assert!(message.contains(NOTE), "{what}: {message}");
                    assert!(scratch.has(&record_name()), "{what}");
                    if name == "scan.pdf" {
                        assert_eq!(
                            scratch.files()[PAPERS[0].0],
                            PAPERS[0].2.as_bytes(),
                            "{what}"
                        );
                    }
                    assert_eq!(scratch.files()[OLD], PAPERS[1].2.as_bytes(), "{what}");
                    if scratch.has(&note_path) {
                        scratch.remove(&note_path);
                    }
                    scratch.write().unwrap();
                    assert_eq!(scratch.files(), scratch.whole(), "{what}");
                }
            }
        }
    }
}
