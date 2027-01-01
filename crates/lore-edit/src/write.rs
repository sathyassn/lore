//! Replaces documents as a whole and creates new ones, only inside the
//! collection. A document is there, old or new, at every moment.
//!
//! On macOS and Linux, a text that another program saves meanwhile is not lost:
//! the new file and the document are exchanged in one step, and what came out
//! is compared with what was read. One limit is left. A program that has held
//! the old file open since before may write into it after that last look, when
//! it has no name any more.
//!
//! On Windows in Lore 0.1.0, Lore stays without unsafe code (ADR-0004).
//! Reading, checking, and creating a new document where nothing stands work
//! (via Rust's standard library `CreateHardLink`, followed by removing the
//! temporary name; refused when the target exists or the disk lacks hard
//! links). Every other writing command is refused at command entry by
//! [`check_write_support`] before any draft, log line, folder or lock is made,
//! because `std::fs` cannot keep a concurrent save between comparison and
//! rename or preserve a private file's access rights.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use lore_core::folder::{
    cause, format_limit, id_of, open_dir_nonblock, open_regular_nonblock, read_bounded, Folder,
    NotOpened, ReadBounded, MAX_CONTROL_BYTES, MAX_OUTPUT_BYTES,
};
use lore_core::labels::same_name;
use lore_core::TreePath;

use crate::guard::way_of_codeflow;
use crate::outputs::{file_id, FileId};
use crate::preview::checksum;
use crate::record::Temporary as Noted;

/// A document as it was read, before a change is worked out from it.
#[derive(Clone, Debug)]
pub struct Seen {
    /// The path from the root of the collection. For a link it is the path of
    /// the document that it leads to.
    pub path: TreePath,
    /// This path as it is shown.
    pub name: String,
    pub content: Vec<u8>,
    folder: PathBuf,
    folder_name: String,
    folder_id: FileId,
    file: OsString,
    id: FileId,
    rights: Changed,
}

/// A document and its new content.
#[derive(Clone, Debug)]
pub struct Replacement {
    pub seen: Seen,
    pub content: Vec<u8>,
}

/// The operating system for which Lore decides whether a writing command is
/// supported in 0.1.0. Passed as a value so every branch is testable on macOS
/// and Linux as well as Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Unix,
    Windows,
    Other,
}

impl Platform {
    pub const fn current() -> Platform {
        #[cfg(unix)]
        {
            Platform::Unix
        }
        #[cfg(windows)]
        {
            Platform::Windows
        }
        #[cfg(not(any(unix, windows)))]
        {
            Platform::Other
        }
    }
}

/// The kind of write a command asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteKind {
    /// Creating a new document where nothing stands (`lore new`).
    NewDocument,
    /// Editing or replacing an existing file (`lore set`, `lore adopt`,
    /// `lore check --fix`, `lore init`).
    EditExisting,
    /// Moving or removing an existing file (`lore move`, `lore put`,
    /// `lore replace`).
    MoveOrRemove,
    /// Writing an index or manifest file (`lore index`), new or existing.
    IndexOutput,
}

fn write_support_trouble(platform: Platform, kind: WriteKind) -> Result<(), Trouble> {
    match (platform, kind) {
        (Platform::Unix, _) | (Platform::Windows | Platform::Other, WriteKind::NewDocument) => {
            Ok(())
        }
        (Platform::Windows, WriteKind::EditExisting) => Err(trouble(
            "Editing or replacing an existing document is not supported on Windows in Lore 0.1.0, \
             because Rust's standard library cannot keep a concurrent save or preserve Windows \
             file access rights."
                .to_string(),
            "On Windows 0.1.0, reading, checking, and creating new documents work; edit existing \
             files by hand.",
        )),
        (Platform::Windows, WriteKind::MoveOrRemove) => Err(trouble(
            "Moving or removing an existing file is not supported on Windows in Lore 0.1.0, \
             because Rust's standard library cannot keep a concurrent save or preserve Windows \
             file access rights."
                .to_string(),
            "On Windows 0.1.0, reading, checking, and creating new documents work; move or remove \
             files by hand.",
        )),
        (Platform::Windows, WriteKind::IndexOutput) => Err(trouble(
            "Writing index or manifest files is not supported on Windows in Lore 0.1.0, because \
             Rust's standard library cannot keep a concurrent save or preserve Windows file \
             access rights."
                .to_string(),
            "On Windows 0.1.0, reading, checking, and creating new documents work; use lore index \
             --format markdown or --format json to print to standard output.",
        )),
        (Platform::Other, _) => Err(trouble(
            "This writing command is not supported on this platform in Lore 0.1.0, because atomic \
             file exchange and access-right checks are only built for macOS and Linux."
                .to_string(),
            "Reading, checking, and creating new documents work here.",
        )),
    }
}

/// Decides at the entry of a writing command whether `kind` is supported on
/// `platform` in Lore 0.1.0, before any draft, log line, folder or lock is
/// made.
pub fn check_write_support(platform: Platform, kind: WriteKind) -> Result<(), Stopped> {
    write_support_trouble(platform, kind).map_err(nothing_written)
}

/// Why a run ended early, and how far it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub cause: String,
    /// What the user can do; may be empty.
    pub next: String,
    /// The documents with their new content, and those without.
    pub done: Vec<String>,
    pub left: Vec<String>,
}

impl Stopped {
    pub fn message(&self) -> String {
        let done = if self.done.is_empty() {
            "Nothing written.".to_string()
        } else {
            let all = self.done.len() + self.left.len();
            format!("Done: {} of {all} files.", self.done.len())
        };
        let message = format!("{} {done} {}", self.cause, self.next);
        message.trim_end().to_string()
    }
}

/// What went wrong with one document.
#[derive(Debug)]
struct Trouble {
    cause: String,
    next: &'static str,
    /// Whether the new content is in place all the same.
    is_placed: bool,
}

const AGAIN: &str = "Run the same command again to finish.";

fn trouble(cause: String, next: &'static str) -> Trouble {
    Trouble {
        cause,
        next,
        is_placed: false,
    }
}

fn nothing_written(trouble: Trouble) -> Stopped {
    Stopped {
        cause: trouble.cause,
        next: trouble.next.to_string(),
        done: Vec::new(),
        left: Vec::new(),
    }
}

/// Lore reads the records of CodeFlow and never writes them.
fn of_codeflow(name: &str, next: &'static str) -> Trouble {
    trouble(format!("{name} belongs to CodeFlow."), next)
}

fn is_refused(error: &io::Error) -> bool {
    let kind = error.kind();
    kind == ErrorKind::PermissionDenied || kind == ErrorKind::ReadOnlyFilesystem
}

fn could_not_write(name: &str, error: &io::Error) -> Trouble {
    match error.kind() {
        ErrorKind::StorageFull => trouble(
            format!("Could not write {name}: no space left."),
            "Free space, then run the same command again.",
        ),
        kind => trouble(format!("Could not write {name}: {kind}."), AGAIN),
    }
}

/// A moment right before a step. The tests let something happen there; an
/// error stands for a step that fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The new file is made as a copy of the document. An error of the kind
    /// `Unsupported` stands for a disk that cannot copy its attributes.
    Clone,
    /// The new content is written beside the document.
    Fill,
    /// The disk is asked whether it can exchange two files.
    Try,
    /// All documents are compared with what was read.
    Compare,
    /// The document is compared once more.
    CompareAgain,
    /// The new content and the document are exchanged.
    Exchange,
    /// What came out of the exchange is compared with what was read.
    Look,
    /// It was the old document and is removed.
    Remove,
    /// It was something else and goes back.
    PutBack,
    /// A document that is created gets its name.
    Link,
    /// The old document of a move gets another name, under which it goes.
    TakeAway,
    /// A document gets another spelling of its name.
    Respell,
    /// A copy is read again and written through to the disk, with its folders.
    Confirm,
    /// A file that this run made or left gets its rights changed.
    Rights,
    /// The record of the run is removed.
    End,
}

pub(crate) type Before<'a> = &'a dyn Fn(Step, &str) -> io::Result<()>;

/// Reads the document at `path`. It must lie inside the folder `root`, also
/// when a link leads to it.
pub fn look(root: &Path, path: &Path) -> Result<Seen, Stopped> {
    let given = path.display();
    let refuse = |cause: String| nothing_written(trouble(cause, ""));
    let unread = |e: io::Error| refuse(format!("{given} cannot be read: {}.", cause(e.kind())));
    let root = root.canonicalize().map_err(unread)?;
    let place = path.canonicalize().map_err(|e| match e.kind() {
        ErrorKind::NotFound => refuse(format!("{given}: {}.", cause(e.kind()))),
        _ => unread(e),
    })?;
    let root_name = folder_name(&root, Path::new(""));
    let Ok(inside) = place.strip_prefix(&root) else {
        return Err(refuse(format!("{given} lies outside {root_name}.")));
    };
    look_at(&root, path, &place, inside)
}

/// [`look`] for a file that may also lie outside the folder `root`. Its name is
/// its whole path then.
pub fn look_anywhere(root: &Path, path: &Path) -> Result<Seen, Stopped> {
    let real = path.canonicalize().ok().zip(root.canonicalize().ok());
    match real {
        Some((place, root)) if !place.starts_with(&root) => {
            let folder = place.parent().unwrap_or(&place);
            let inside = place.strip_prefix(folder).unwrap_or(&place);
            let mut seen = look_at(folder, path, &place, inside)?;
            seen.path = TreePath::from_bytes(place.as_os_str().as_encoded_bytes().to_vec());
            seen.name = seen.path.display().into_owned();
            seen.folder_name = format!("{}/", seen.folder.display());
            Ok(seen)
        }
        _ => look(root, path),
    }
}

/// Reads the file `place`, a path without links, which is `inside` the folder
/// `root` and was given as `path`.
fn look_at(root: &Path, path: &Path, place: &Path, inside: &Path) -> Result<Seen, Stopped> {
    let given = path.display();
    let refuse = |cause: String| nothing_written(trouble(cause, ""));
    let unread = |e: io::Error| refuse(format!("{given} cannot be read: {}.", cause(e.kind())));
    let not_opened = |e| match e {
        NotOpened::NoFile => refuse(format!("{given} is not a file.")),
        NotOpened::Exchanged => refuse(format!("{given} changed while it was read.")),
        NotOpened::Unreadable(e) => unread(e),
    };
    let (Some(above), Some(file)) = (inside.parent(), inside.file_name()) else {
        return Err(not_opened(NotOpened::NoFile));
    };
    let whole = std::path::absolute(path).map_err(unread)?;
    if let Some(next) = way_of_codeflow(&whole, place) {
        return Err(nothing_written(of_codeflow(&slashed(inside), next)));
    }
    // From here on only what was opened counts, whatever takes its place.
    let folder = Folder::open(root).and_then(|root| root.folder(above));
    let folder = folder.map_err(not_opened)?;
    let open = folder.file(Path::new(file)).map_err(not_opened)?;
    let id = open.metadata().map(|meta| id_of(&meta)).map_err(unread)?;
    let rights = changed_at(&open).map_err(unread)?;
    let content = read_bounded(&open, MAX_OUTPUT_BYTES).map_err(|e| match e {
        ReadBounded::NotRegular => not_opened(NotOpened::NoFile),
        ReadBounded::TooLarge { size, limit } => refuse(format!(
            "{given} ({}) is larger than the {} limit.",
            format_limit(size),
            format_limit(limit)
        )),
        ReadBounded::Io(e) => unread(e),
    })?;
    let path = tree_path(inside);
    Ok(Seen {
        name: path.display().into_owned(),
        path,
        content,
        folder_name: folder_name(root, above),
        folder_id: folder.id(),
        folder: folder.path().to_path_buf(),
        file: file.to_os_string(),
        id,
        rights,
    })
}

/// Gives each document its new content, or, if one of them cannot be written
/// or has changed since it was read, none of them. Trouble that only shows
/// while the documents are replaced stops the run at that document.
pub fn replace(changes: &[Replacement]) -> Result<(), Stopped> {
    replace_with(changes, &|_, _| Ok(()))
}

pub(crate) fn replace_with(changes: &[Replacement], before: Before) -> Result<(), Stopped> {
    replace_noted(changes, None, before)
}

/// The record of a run, which names the files that the run makes for a moment
/// or moves to a hidden name. After a stop the next run knows by it that such a
/// file is its own.
pub(crate) struct Log<'a> {
    /// The folder of the record, without links.
    pub root: &'a Path,
    pub name: &'a str,
    /// The record with these files, each with its path from `root`, and the
    /// optional journal staging partner for the renewed file.
    pub text: &'a dyn Fn(&[Noted], Option<Noted>) -> String,
}

impl Log<'_> {
    /// Notes new files in the making, each given with its folder, before
    /// anything is written into them. The program stands in a pinned folder and
    /// does so again afterwards.
    fn note(&self, files: &[(&Path, &Temporary)]) -> Result<(), Trouble> {
        let entry = |(folder, file): &(&Path, &Temporary)| {
            let inside = folder.strip_prefix(self.root).unwrap_or(folder);
            Noted {
                path: slashed(&inside.join(&file.name)),
                id: file._created.id,
                whole: None,
            }
        };
        let files: Vec<_> = files.iter().map(entry).collect();
        self.write_noted(&files)
    }

    /// Notes a new file in the making along with the pre-selected free name
    /// used when removing its temporary link, so a `SIGKILL` between rename and
    /// unlink still matches by exact path and identity.
    fn note_with_removal(
        &self,
        folder: &Path,
        file: &Temporary,
        removal: &OsStr,
    ) -> Result<(), Trouble> {
        let inside = folder.strip_prefix(self.root).unwrap_or(folder);
        let files = [
            Noted {
                path: slashed(&inside.join(&file.name)),
                id: file._created.id,
                whole: None,
            },
            Noted {
                path: slashed(&inside.join(removal)),
                id: file._created.id,
                whole: None,
            },
        ];
        self.write_noted(&files)
    }

    /// Notes existing files before they are moved to hidden names, each with
    /// its device, inode, size and content checksum only.
    fn note_moved(&self, files: &[(&Path, &OsStr, FileId, &[u8])]) -> Result<(), Trouble> {
        let entry = |(folder, name, id, content): &(&Path, &OsStr, FileId, &[u8])| {
            let inside = folder.strip_prefix(self.root).unwrap_or(folder);
            Noted {
                path: slashed(&inside.join(name)),
                id: *id,
                whole: Some((content.len() as u64, checksum(content))),
            }
        };
        let files: Vec<_> = files.iter().map(entry).collect();
        self.write_noted(&files)
    }

    fn write_noted(&self, files: &[Noted]) -> Result<(), Trouble> {
        let failed = |e: io::Error| could_not_write(self.name, &e);
        let here = env::current_dir().map_err(failed)?;
        let back = hold(Path::new(".")).map_err(failed)?;
        let place = place_of_own(self.root, self.name).map_err(failed)?;
        go_into(&hold(self.root).map_err(failed)?).map_err(failed)?;
        let renewed = renew_journal_here(
            place,
            self.name,
            MAX_CONTROL_BYTES,
            "log-note-renew-after-temp",
            &|staging| (self.text)(files, staging),
        );
        let is_back = go_into(&back).is_ok();
        renewed?;
        let inside = here.strip_prefix(self.root).unwrap_or(&here);
        let moved = || exchanged(&here, &folder_name(self.root, inside));
        is_back.then_some(()).ok_or_else(moved)
    }
}

/// [`replace_with`], with a record of the files that it makes for a moment.
pub(crate) fn replace_noted(
    changes: &[Replacement],
    log: Option<&Log>,
    before: Before,
) -> Result<(), Stopped> {
    replace_with_record_for(Platform::current(), changes, log, before)
}

fn replace_with_record_for(
    platform: Platform,
    changes: &[Replacement],
    log: Option<&Log>,
    before: Before,
) -> Result<(), Stopped> {
    check_write_support(platform, WriteKind::EditExisting)?;
    let stop = |n: usize, trouble: Trouble| {
        let names = |changes: &[Replacement]| changes.iter().map(|c| c.seen.name.clone()).collect();
        let (done, left) = changes.split_at(n + usize::from(trouble.is_placed));
        Stopped {
            cause: trouble.cause,
            next: trouble.next.to_string(),
            done: names(done),
            left: names(left),
        }
    };
    let nothing = |trouble| stop(0, trouble);
    for (n, change) in changes.iter().enumerate() {
        let name = &change.seen.name;
        if changes[..n]
            .iter()
            .any(|other| other.seen.path == change.seen.path)
        {
            let twice = format!("{name} is named twice.");
            return Err(nothing(trouble(twice, "Name it once.")));
        }
        change.seen.may_be_written().map_err(nothing)?;
    }
    // All new contents are complete on the disk before the first one counts.
    // Each temporary file is noted in the record as soon as it is made, so a
    // stop before the next one leaves no unnoted file behind.
    let mut new = Vec::with_capacity(changes.len());
    for (n, change) in changes.iter().enumerate() {
        new.push(change.make(before).map_err(nothing)?);
        if let Some(log) = log {
            let _pinned = change.seen.pin().map_err(nothing)?;
            let files = changes[..=n].iter().map(|c| &*c.seen.folder).zip(&new);
            log.note(&files.collect::<Vec<_>>()).map_err(nothing)?;
        }
    }
    for (change, new) in changes.iter().zip(&mut new) {
        change.fill(new, before).map_err(nothing)?;
        // A run with a record has tried it with every document before it began.
        // The file for a trial would be one that the record does not name.
        if log.is_none() {
            change
                .try_exchange(new, "replace", before)
                .map_err(nothing)?;
        }
    }
    for Replacement { seen, .. } in changes {
        let happened = before(Step::Compare, &seen.name);
        happened.map_err(|e| nothing(could_not_write(&seen.name, &e)))?;
        let _pinned = seen.pin().map_err(nothing)?;
        seen.compare().map_err(nothing)?;
    }
    // Pick a distinct free removal name per document and record, before the
    // first exchange, every identity a temporary name can hold during placing:
    // the new file before exchange, the old document after exchange, and the
    // old document under its removal name. That leaves no unnoted file on disk
    // at any moment of the loop and avoids rewriting the record mid-loop.
    let mut next_in: BTreeMap<&Path, usize> = BTreeMap::new();
    let mut seconds = Vec::with_capacity(changes.len());
    for change in changes {
        let _pinned = change.seen.pin().map_err(nothing)?;
        let next = next_in.entry(&change.seen.folder).or_insert(0);
        let (n, second) = free_name_in(Path::new(""), *next)
            .map_err(|e| nothing(could_not_write(&change.seen.name, &e)))?;
        *next = n + 1;
        seconds.push(second);
    }
    let mut pre_noted = Vec::new();
    if let (Some(log), Some(first)) = (log, changes.first()) {
        for ((change, temp), second) in changes.iter().zip(&new).zip(&seconds) {
            let folder = &change.seen.folder;
            let inside = folder.strip_prefix(log.root).unwrap_or(folder);
            let whole = Some((
                change.seen.content.len() as u64,
                checksum(&change.seen.content),
            ));
            let beside = slashed(&inside.join(&temp.name));
            pre_noted.push(Noted {
                path: beside.clone(),
                id: temp._created.id,
                whole: None,
            });
            pre_noted.push(Noted {
                path: beside,
                id: change.seen.id,
                whole: whole.clone(),
            });
            pre_noted.push(Noted {
                path: slashed(&inside.join(second)),
                id: change.seen.id,
                whole,
            });
        }
        let _pinned = first.seen.pin().map_err(nothing)?;
        log.write_noted(&pre_noted).map_err(nothing)?;
    }
    for (n, ((change, new), second)) in changes.iter().zip(new).zip(&seconds).enumerate() {
        let note_extra = |extra: &OsStr| -> Result<(), Trouble> {
            let Some(log) = log else {
                return Ok(());
            };
            let folder = &change.seen.folder;
            let inside = folder.strip_prefix(log.root).unwrap_or(folder);
            let mut all = pre_noted.clone();
            all.push(Noted {
                path: slashed(&inside.join(extra)),
                id: change.seen.id,
                whole: Some((
                    change.seen.content.len() as u64,
                    checksum(&change.seen.content),
                )),
            });
            log.write_noted(&all)?;
            change.seen.is_in_place()
        };
        change
            .place(new, Some(second), &note_extra, before)
            .map_err(|t| stop(n, t))?;
    }
    Ok(())
}

impl Seen {
    /// Goes into the folder of the document, so that a link put in place of
    /// the folder later leads nowhere. Fails if that has happened already.
    fn pin(&self) -> Result<Pinned, Trouble> {
        let pinned = self.held().and_then(|held| Pinned::into(&held));
        self.is_in_place()?;
        pinned.map_err(|_| exchanged(&self.folder, &self.folder_name))
    }

    /// Checks that the current folder is still the one of the document.
    fn is_in_place(&self) -> Result<(), Trouble> {
        if file_id(Path::new(".")) == self.folder_id && stands_in(&self.folder) {
            Ok(())
        } else {
            Err(exchanged(&self.folder, &self.folder_name))
        }
    }

    /// Replacing a file asks nothing of the file itself, so this asks what
    /// writing into it would have asked.
    fn may_be_written(&self) -> Result<(), Trouble> {
        let _pinned = self.pin()?;
        match OpenOptions::new().write(true).open(&self.file) {
            Ok(_) => Ok(()),
            Err(e) if is_refused(&e) => Err(trouble(
                format!("{} is read-only.", self.name),
                "Make it writable or leave it out.",
            )),
            Err(e) if e.kind() == ErrorKind::NotFound => Err(self.changed()),
            Err(e) => Err(could_not_write(&self.name, &e)),
        }
    }

    /// Checks, in its folder, that the document is still what was read, with
    /// the same rights and attributes.
    fn compare(&self) -> Result<(), Trouble> {
        self.check_file(Path::new(&self.file))
    }

    /// Checks, from one open file, that `file` is still `self`: same identity,
    /// bytes, rights, group and attributes.
    fn check_file(&self, file: &Path) -> Result<(), Trouble> {
        let Some((id, rights, bytes)) = read_once_rights(file, self.content.len() as u64) else {
            return Err(self.changed());
        };
        if id != self.id || bytes != self.content {
            return Err(self.changed());
        }
        if rights != self.rights {
            return Err(self.rights_changed());
        }
        Ok(())
    }

    fn changed(&self) -> Trouble {
        let cause = format!("{} changed while Lore was writing.", self.name);
        trouble(cause, AGAIN)
    }

    /// The folder of the document, opened now and only if it is the one that
    /// was read. It is not kept open between the steps, as a run may read
    /// documents in very many folders.
    fn held(&self) -> io::Result<Folder> {
        let held = hold(&self.folder)?;
        match held.id() == self.folder_id {
            true => Ok(held),
            false => Err(ErrorKind::NotFound.into()),
        }
    }

    /// A new file in the current folder with the access list and the other
    /// attributes of the document, made from the open document and never
    /// through its name. `owner` is who owns files of this run. `None` if they
    /// cannot come along, or if the document is not the one that was read.
    /// `folder` is the current folder, where the new file is made.
    fn attributes_copied(&self, folder: &Path, owner: u32) -> Option<Temporary> {
        let source = self.held().ok()?.file(Path::new(&self.file)).ok()?;
        let is_same = source.metadata().is_ok_and(|meta| id_of(&meta) == self.id);
        if !is_same {
            return None;
        }
        Temporary::copy_of(folder, source, &self.content, owner, &|| Ok(())).ok()?
    }

    /// The rights, the owner and the group of the document, from the open
    /// file.
    fn rights(&self) -> io::Result<fs::Metadata> {
        let source = self.held()?.file(Path::new(&self.file)).map_err(not_held)?;
        let meta = source.metadata()?;
        if id_of(&meta) != self.id {
            return Err(ErrorKind::NotFound.into());
        }
        Ok(meta)
    }

    /// The new file cannot have the group of the document.
    fn group_stays(&self) -> Trouble {
        trouble(
            format!(
                "Lore cannot give the new file of {} the group of the document, so its group \
                 would change.",
                self.name
            ),
            "Give the document a group that you belong to, or change it by hand.",
        )
    }

    fn rights_changed(&self) -> Trouble {
        let cause = format!(
            "The rights or the access list of {} changed while Lore was writing.",
            self.name
        );
        trouble(cause, AGAIN)
    }

    fn attributes_stay(&self, shown: &str) -> Trouble {
        trouble(
            format!(
                "Lore cannot carry the access list and the other attributes of {} over to \
                 {shown}, so they would be lost.",
                self.name
            ),
            "Keep the collection on another disk, or change the document by hand.",
        )
    }

    fn beside_all(&self, names: &[OsString]) -> String {
        names
            .iter()
            .map(|name| self.beside(Path::new(name)))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn is_locked(&self, what: &str, kept: &str) -> Trouble {
        trouble(
            format!(
                "{} has an access list that forbids to {what} it. Its copies {kept} have the \
                 same list and stay.",
                self.name
            ),
            "Change that list, remove the copies, or leave the document out.",
        )
    }

    /// Takes the document away if it is still what was read, with the same
    /// rights. It gets another name first and is compared under that one, so
    /// that a text which another program puts in its place meanwhile is found
    /// and kept. If it has a `copy` or a `note`, it goes only while both are
    /// still there.
    fn take_away(
        &self,
        copy: Option<&Confirmed>,
        note: Option<&Confirmed>,
        log: Option<&Log>,
        before: Before,
    ) -> Result<(), Trouble> {
        let failed = |e: &io::Error| {
            let cause = format!("Could not remove {}: {}.", self.name, e.kind());
            trouble(cause, AGAIN)
        };
        let required: Vec<&Confirmed> = [copy, note].into_iter().flatten().collect();
        let _pinned = self.pin()?;
        let name = Path::new(&self.file);
        self.check_file(name)?;
        if let Some(lost) = required.iter().find(|file| !file.is_there()) {
            return Err(lost.lost(&self.name));
        }
        // Find a free hidden name and write it into the record with the
        // document's own device, inode, size and content BEFORE moving the
        // document to it.
        let mut next = 0;
        let mut called_before = false;
        let (aside, second) = loop {
            let (n, candidate) = free_name_in(Path::new(""), next).map_err(|e| failed(&e))?;
            let (_, second) = free_name_in(Path::new(""), n + 1).map_err(|e| failed(&e))?;
            if let Some(log) = log {
                log.note_moved(&[
                    (&self.folder, &candidate, self.id, &self.content),
                    (&self.folder, &second, self.id, &self.content),
                ])?;
                self.is_in_place()?;
            }
            let aside = PathBuf::from(&candidate);
            let moved = if !called_before {
                called_before = true;
                before(Step::TakeAway, &self.name)
                    .and_then(|()| in_one_step::rename_to_free(name, &aside))
            } else {
                in_one_step::rename_to_free(name, &aside)
            };
            match moved {
                Ok(()) => break (aside, second),
                Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 100_000 => next = n + 1,
                Err(e) if e.kind() == ErrorKind::NotFound => return Err(self.changed()),
                Err(e) => return Err(failed(&e)),
            }
        };
        write_folder_through();
        let looked = before(Step::Look, &self.name).is_ok();
        let checked = self.check_file(&aside);
        if looked && checked.is_ok() {
            let _ = before(Step::Remove, &self.name);
            if let Some(lost) = required.iter().find(|file| !file.is_there()) {
                let kept = match in_one_step::rename_to_free(&aside, name) {
                    Ok(()) => self.name.clone(),
                    Err(_) => self.beside(&self.set_aside(&aside)),
                };
                write_folder_through();
                return Err(lost.lost(&kept));
            }
            if !is_file_id(&aside, self.id) {
                write_folder_through();
                return Ok(());
            }
            // Only the file that was compared goes. It is read once more,
            // directly before, under a second noted name: a program that still
            // holds it open may have saved into it or narrowed its rights.
            let is_it = |file: &Path| {
                self.check_file(file).is_ok() && required.iter().all(|req| req.is_there())
            };
            let note_second = |extra: &OsStr| -> Result<(), Trouble> {
                if let Some(log) = log {
                    log.note_moved(&[
                        (&self.folder, aside.as_os_str(), self.id, &self.content),
                        (&self.folder, extra, self.id, &self.content),
                    ])?;
                    self.is_in_place()?;
                }
                Ok(())
            };
            let kept = match remove_as_judged_with(&aside, &is_it, Some(&second), &note_second) {
                Ok(None) => {
                    write_folder_through();
                    return Ok(());
                }
                Ok(Some(kept)) => kept,
                Err(trouble) => {
                    let _ = in_one_step::rename_to_free(&aside, name);
                    write_folder_through();
                    return Err(trouble);
                }
            };
            if !is_file_id(&kept, self.id) {
                write_folder_through();
                return Ok(());
            }
            if let Some(lost) = required.iter().find(|file| !file.is_there()) {
                let kept = match in_one_step::rename_to_free(&kept, name) {
                    Ok(()) => self.name.clone(),
                    Err(_) => self.beside(&self.set_aside(&kept)),
                };
                write_folder_through();
                return Err(lost.lost(&kept));
            }
            let cause = self.check_file(&kept).err();
            let is_back = in_one_step::rename_to_free(&kept, name).is_ok();
            write_folder_through();
            return Err(match (cause, is_back) {
                (None, true) => failed(&ErrorKind::PermissionDenied.into()),
                (Some(trouble), true) => trouble,
                (_, false) => self.both_kept(&self.set_aside(&kept), false),
            });
        }
        // Its name may have another file by now, which stays too.
        let cause = checked.err().unwrap_or_else(|| self.changed());
        match in_one_step::rename_to_free(&aside, name) {
            Ok(()) => Err(cause),
            Err(_) => Err(self.both_kept(&self.set_aside(&aside), false)),
        }
    }

    /// Gives the file the name `new`, which differs only in its capitals or in
    /// how a letter is stored, on a disk that takes the two for one name. There
    /// this rename replaces no file: whatever another program puts under one of
    /// the two names meanwhile is the file that gets the other one.
    fn respell(&self, new: &OsStr, before: Before) -> Result<(), Trouble> {
        let _pinned = self.pin()?;
        self.compare()?;
        let names = fs::read_dir(".").into_iter().flatten().flatten();
        let is_other_file = names.map(|entry| entry.file_name()).any(|name| name == new);
        if is_other_file || file_id(Path::new(new)) != self.id {
            return Err(self.changed());
        }
        before(Step::Respell, &self.name)
            .and_then(|()| fs::rename(&self.file, new))
            .map_err(|e| could_not_write(&self.name, &e))?;
        write_folder_through();
        Ok(())
    }

    /// The file `aside` in the folder of the document, as the user reads it.
    fn beside(&self, aside: &Path) -> String {
        let folder = &self.name[..self.name.rfind('/').map_or(0, |i| i + 1)];
        format!("{folder}{}", aside.display())
    }

    fn both_kept(&self, aside: &Path, is_placed: bool) -> Trouble {
        let name = &self.name;
        let aside = self.beside(aside);
        Trouble {
            cause: format!("{name} was saved while Lore wrote. Both are kept: {name} and {aside}."),
            next: "Compare them and keep what you need.",
            is_placed,
        }
    }

    /// Gives the file `beside` a name that a person finds and that no later run
    /// takes, next to the document. Returns the name that it has then.
    fn set_aside(&self, beside: &Path) -> PathBuf {
        for n in 1..100 {
            let mut aside = self.file.clone();
            aside.push(".lore-aside");
            if n > 1 {
                aside.push(format!("-{n}"));
            }
            let aside = PathBuf::from(aside);
            match in_one_step::rename_to_free(beside, &aside) {
                Ok(()) => return aside,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
        }
        beside.to_path_buf()
    }
}

/// Whether the current folder still has the path `folder`.
fn stands_in(folder: &Path) -> bool {
    Path::new(".").canonicalize().is_ok_and(|now| now == folder)
}

fn exchanged(folder: &Path, name: &str) -> Trouble {
    let is_link = folder.symlink_metadata().is_ok_and(|m| m.is_symlink());
    let what = if is_link {
        "is now a link that leads elsewhere"
    } else {
        "was moved or exchanged while Lore was writing"
    };
    trouble(format!("{name} {what}. Stopped."), "")
}

impl Replacement {
    /// Makes the file beside the document that gets the new content, for its
    /// owner alone: a copy of the document, made through the open file and
    /// never through its name, so a link put in place of that name meanwhile
    /// leads nowhere. On macOS the copy is a clone, which brings the access
    /// list and the other attributes along.
    fn make(&self, before: Before) -> Result<Temporary, Trouble> {
        let seen = &self.seen;
        let _pinned = seen.pin()?;
        let failed = |e: io::Error| could_not_write(&seen.name, &e);
        // A file that nobody needs. Made first, as it shows that the folder can
        // be written and who owns the files of this run, then dropped before
        // `Step::Clone` so a stop there leaves no unnoted file behind.
        let owner = {
            let other = Temporary::new(&seen.folder, true).map_err(|e| {
                if is_refused(&e) {
                    trouble(format!("{} cannot be written.", seen.folder_name), "")
                } else {
                    failed(e)
                }
            })?;
            owner_of(other.open().map_err(failed)?).map_err(failed)?
        };
        let source = Folder::open(Path::new("."))
            .and_then(|here| here.file(Path::new(&seen.file)))
            .map_err(|_| seen.changed())?;
        let is_same = source.metadata().is_ok_and(|meta| id_of(&meta) == seen.id);
        is_same.then_some(()).ok_or_else(|| seen.changed())?;
        let clone = || before(Step::Clone, &seen.name);
        let new = Temporary::copy_of(&seen.folder, source, &seen.content, owner, &clone);
        let new = new.map_err(|e| {
            if e.kind() == ErrorKind::AlreadyExists {
                seen.changed()
            } else {
                failed(e)
            }
        })?;
        new.ok_or_else(|| {
            trouble(
                format!(
                    "Lore cannot carry the access list and the other attributes of {} \
                     over to a new file here, so they would be lost.",
                    seen.name
                ),
                "Keep the collection on another disk, or change the document by hand.",
            )
        })
    }

    /// Writes the new content into that file, through the open file.
    fn fill(&self, new: &mut Temporary, before: Before) -> Result<(), Trouble> {
        let seen = &self.seen;
        let _pinned = seen.pin()?;
        let failed = |e: io::Error| could_not_write(&seen.name, &e);
        let filled = before(Step::Fill, &seen.name).and_then(|()| new.fill(&self.content));
        filled.map_err(failed)?;
        // The steps below go by the name, so it must still lead to this file.
        new.is_at_its_name().ok_or_else(|| seen.changed())
    }

    /// Tries the exchange of that file, which has the attributes of the
    /// document, with one that nobody needs: the disk may have no exchange,
    /// and the access list may forbid to move or remove the new file. `what`
    /// is what this run does with the document.
    fn try_exchange(&self, new: &Temporary, what: &str, before: Before) -> Result<(), Trouble> {
        let kind = if what == "move" {
            WriteKind::MoveOrRemove
        } else {
            WriteKind::EditExisting
        };
        write_support_trouble(Platform::current(), kind)?;
        let seen = &self.seen;
        let _pinned = seen.pin()?;
        let failed = |e: io::Error| could_not_write(&seen.name, &e);
        let other = Temporary::new(&seen.folder, true).map_err(failed)?;
        let tried = before(Step::Try, &seen.name)
            .and_then(|()| in_one_step::exchange(&new.name, &other.name))
            .and_then(|()| in_one_step::exchange(&new.name, &other.name));
        match tried {
            Ok(()) => Ok(()),
            Err(e) if is_refused(&e) => {
                // The copy carries the same list, so it cannot be removed
                // either. It stays, named, and nothing goes by its name.
                let kept = new._created.keep();
                let folder = &seen.name[..seen.name.rfind('/').map_or(0, |i| i + 1)];
                let copy = kept
                    .file_name()
                    .map(OsStr::to_string_lossy)
                    .unwrap_or_default();
                Err(trouble(
                    format!(
                        "{} has an access list that forbids to {what} it. Its copy \
                         {folder}{copy} has the same list and stays.",
                        seen.name
                    ),
                    "Change that list, remove the copy, or leave the document out.",
                ))
            }
            Err(e) if matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::InvalidInput) => {
                Err(trouble(
                    format!(
                        "The disk of {} cannot exchange two files in one step. A text that \
                         another program saves meanwhile could be lost there.",
                        seen.name
                    ),
                    "Keep the collection on another disk, or change the document by hand.",
                ))
            }
            Err(e) => Err(failed(e)),
        }
    }

    /// Exchanges the new content and the old document in one step, so that its
    /// path holds the one or the other at every moment. This has worked only if
    /// what came out is what was read, and the path holds the new content. If
    /// not, nothing is removed: what came out goes back, or both texts stay.
    fn place(
        &self,
        new: Temporary,
        second: Option<&OsStr>,
        note_extra: &dyn Fn(&OsStr) -> Result<(), Trouble>,
        before: Before,
    ) -> Result<(), Trouble> {
        let seen = &self.seen;
        let name = Path::new(&seen.file);
        let failed = |e: io::Error| could_not_write(&seen.name, &e);
        // From here on every name counts from the folder itself, so that the
        // run cleans up there even if its path leads elsewhere by then.
        let _pinned = seen.pin()?;
        let beside = Path::new(&new.name);
        // The identity from when Lore made the file. Another program may have
        // put a file of its own there since.
        let id = new._created.id;
        let temporary = Created {
            path: beside.to_path_buf(),
            id,
            content: self.content.clone(),
            is_kept: Cell::new(false),
            removal_name: None,
        };
        before(Step::CompareAgain, &seen.name).map_err(failed)?;
        // The rights, the owner and the group of the open document, never of
        // whatever has its name.
        let meta = match &new.original {
            Some((file, _)) => file.metadata(),
            None => name.symlink_metadata(),
        };
        seen.is_in_place()?;
        seen.compare()?;
        let meta = meta.map_err(failed)?;
        // The group first: a new group takes some rights away again.
        let new_file = new.open().map_err(failed)?;
        same_group(new_file, &meta).map_err(|_| seen.group_stays())?;
        give_permissions(new_file, meta.permissions()).map_err(failed)?;
        // The copy carries the rights of the document as they were. Changed
        // since, they would be lost, so the document stays as it is.
        if !new.is_original_as_copied() {
            narrow_private(new_file).map_err(failed)?;
            return Err(seen.rights_changed());
        }
        // Whatever another program saves here from now on comes out.
        before(Step::Exchange, &seen.name)
            .and_then(|()| in_one_step::exchange(beside, name))
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => seen.changed(),
                _ => failed(e),
            })?;
        // A power cut must not bring back the old document.
        write_folder_through();
        // Rights given to the old document between the last look and the
        // exchange would go with it, so it comes back.
        let rights_kept = new.is_original_as_copied();
        if rights_kept
            && before(Step::Look, &seen.name).is_ok()
            && holds(beside, seen.id, &seen.content)
            && holds(name, id, &self.content)
        {
            let _ = before(Step::Remove, &seen.name);
            temporary.keep();
            new._created.keep();
            // A file that another program put at the hidden name is not the
            // old document and stays as it is.
            if !is_file_id(beside, seen.id) {
                return Ok(());
            }
            // Only the file that was compared goes: it is moved aside and
            // compared once more under its new name. A text that another
            // program saved into it meanwhile stays.
            let is_old = |file: &Path| seen.check_file(file).is_ok() && new.is_original_as_copied();
            let kept = match remove_as_judged_with(beside, &is_old, second, note_extra) {
                Ok(None) => return Ok(()),
                Ok(Some(kept)) => kept,
                Err(trouble) => {
                    return Err(Trouble {
                        is_placed: true,
                        ..trouble
                    });
                }
            };
            if !is_file_id(&kept, seen.id) {
                return Ok(());
            }
            return Err(seen.both_kept(&seen.set_aside(&kept), true));
        }
        if self.put_back(beside, id, before) {
            return Err(match rights_kept {
                true => seen.changed(),
                false => seen.rights_changed(),
            });
        }
        // The new file may hold a text of another program by now. It stays.
        temporary.keep();
        new._created.keep();
        let is_placed = holds(name, id, &self.content);
        if beside.symlink_metadata().is_err() {
            // Another program took it away, so there are no two texts to name.
            return Err(Trouble {
                is_placed,
                ..seen.changed()
            });
        }
        Err(seen.both_kept(&seen.set_aside(beside), is_placed))
    }

    /// Puts back what came out of the exchange. The new file, which has the
    /// identity `id`, comes back for it. Says whether nothing else happened: if
    /// the document was saved once more, there are two texts to keep.
    fn put_back(&self, beside: &Path, id: FileId, before: Before) -> bool {
        let name = Path::new(&self.seen.file);
        let is_new = |file: &Path| holds(file, id, &self.content);
        let is_gone = |file: &Path| file.symlink_metadata().is_err();
        let is_back = before(Step::PutBack, &self.seen.name).is_ok()
            && if is_gone(name) {
                in_one_step::rename_to_free(beside, name).is_ok()
            } else {
                is_new(name) && in_one_step::exchange(beside, name).is_ok()
            };
        write_folder_through();
        is_back && (is_gone(beside) || is_new(beside))
    }
}

/// Writes the names in the current folder through to the disk. Not every
/// system can.
fn write_folder_through() {
    let _ = open_dir_nonblock(Path::new(".")).and_then(|folder| write_through(&folder));
}

/// Writes the file or folder through to the disk. The unit tests of this crate
/// stop a run many hundred times and never cut the power, so there it does
/// nothing. The tests of the commands run the program as it is.
fn write_through(file: &File) -> io::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    file.sync_all()
}

/// Whether `file` is the regular file `id` with this content. Its identity
/// and its bytes come from one open file, opened once without following a
/// link.
fn holds(file: &Path, id: FileId, content: &[u8]) -> bool {
    read_once(file, content.len() as u64, &|| ())
        .is_some_and(|(now, bytes)| now == id && bytes == content)
}

/// The identity and the content of the regular file `file`, both from one open
/// file, bounded by `limit` bytes. `between` happens after the identity is
/// known and before the bytes are read; the tests let a file take the name
/// there.
fn read_once(file: &Path, limit: u64, between: &dyn Fn()) -> Option<(FileId, Vec<u8>)> {
    let (above, name) = (file.parent()?, file.file_name()?);
    let above = if above.as_os_str().is_empty() {
        Path::new(".")
    } else {
        above
    };
    let open = Folder::open(above).ok()?.file(Path::new(name)).ok()?;
    let id = id_of(&open.metadata().ok()?);
    between();
    let bytes = read_bounded(&open, limit).ok()?;
    Some((id, bytes))
}

/// The identity, rights/attributes and content of the regular file `file`, all
/// from one open file without following a link, bounded by `limit` bytes.
fn read_once_rights(file: &Path, limit: u64) -> Option<(FileId, Changed, Vec<u8>)> {
    let (above, name) = (file.parent()?, file.file_name()?);
    let above = if above.as_os_str().is_empty() {
        Path::new(".")
    } else {
        above
    };
    let open = Folder::open(above).ok()?.file(Path::new(name)).ok()?;
    let id = id_of(&open.metadata().ok()?);
    let rights = changed_at(&open).ok()?;
    let bytes = read_bounded(&open, limit).ok()?;
    Some((id, rights, bytes))
}

/// Removes a trial second name `second` of `id`, whatever its content, while
/// `second` is still `id` and that inode has more than one name. Returns
/// whether the trial name is gone.
fn remove_trial_link(second: &Path, id: FileId) -> bool {
    let has_other_name = |file: &Path| {
        file.symlink_metadata().is_ok_and(|meta| {
            #[cfg(unix)]
            let several = std::os::unix::fs::MetadataExt::nlink(&meta) > 1;
            #[cfg(not(unix))]
            let several = true;
            meta.is_file() && id_of(&meta) == id && several
        })
    };
    if !has_other_name(second) {
        return second.symlink_metadata().is_err();
    }
    remove_as_judged(second, &has_other_name).is_none()
}

/// Removes `path` only if it can be read as the regular file `id` holding
/// exactly `content`, moving to `preferred` first when given. Returns whether
/// it is gone.
fn remove_if_exact_with(
    path: &Path,
    id: FileId,
    content: &[u8],
    preferred: Option<&OsStr>,
) -> bool {
    if !holds(path, id, content) {
        return path.symlink_metadata().is_err();
    }
    remove_as_judged_with(path, &|file| holds(file, id, content), preferred, &|_| {
        Ok(())
    })
    .unwrap_or(None)
    .is_none()
}

/// Reads all bytes of an already-open file from its start, bounded by `limit`.
fn read_open_bytes(mut file: &File, limit: u64) -> Option<Vec<u8>> {
    use std::io::Seek;
    file.seek(io::SeekFrom::Start(0)).ok()?;
    read_bounded(file, limit).ok()
}

/// Removes the file `name` only if `is_it` says that it is the one to go. It
/// is moved to a free name in its folder first and judged there, so the file
/// that goes is the one that was judged, whatever takes `name` meanwhile.
/// Returns where it stays otherwise: under `name` again, or under the free
/// name if `name` has been taken since. Nothing there is no trouble.
fn remove_as_judged(name: &Path, is_it: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    remove_as_judged_with(name, is_it, None, &|_| Ok(())).unwrap_or(None)
}

/// Moves `name` to a free name in `folder`, calling `note` with each candidate
/// before renaming onto it.
fn move_to_free_with(
    folder: &Path,
    name: &Path,
    note: &dyn Fn(&OsStr) -> Result<(), Trouble>,
) -> Result<io::Result<OsString>, Trouble> {
    let mut next = 0;
    loop {
        let (n, free) = match free_name_in(folder, next) {
            Ok(found) => found,
            Err(e) => return Ok(Err(e)),
        };
        note(&free)?;
        match in_one_step::rename_to_free(name, &folder.join(&free)) {
            Ok(()) => return Ok(Ok(free)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 100_000 => next = n + 1,
            Err(e) => return Ok(Err(e)),
        }
    }
}

/// [`remove_as_judged`], trying an already-noted `preferred` name first and
/// otherwise calling `note` with a fresh free name before `name` is moved.
fn remove_as_judged_with(
    name: &Path,
    is_it: &dyn Fn(&Path) -> bool,
    preferred: Option<&OsStr>,
    note: &dyn Fn(&OsStr) -> Result<(), Trouble>,
) -> Result<Option<PathBuf>, Trouble> {
    let folder = name.parent().unwrap_or(Path::new(""));
    let moved = match preferred {
        Some(free) => match in_one_step::rename_to_free(name, &folder.join(free)) {
            Ok(()) => Ok(free.to_os_string()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                move_to_free_with(folder, name, note)?
            }
            Err(e) => Err(e),
        },
        None => move_to_free_with(folder, name, note)?,
    };
    let aside = match moved {
        Ok(free) => folder.join(free),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        // A disk that cannot move in one step: judged where it is.
        Err(_) => {
            if is_it(name) && fs::remove_file(name).is_ok() {
                return Ok(None);
            }
            return Ok(name.symlink_metadata().is_ok().then(|| name.to_path_buf()));
        }
    };
    if is_it(&aside) && fs::remove_file(&aside).is_ok() {
        return Ok(None);
    }
    Ok(match in_one_step::rename_to_free(&aside, name) {
        Ok(()) => Some(name.to_path_buf()),
        Err(_) => Some(aside),
    })
}

/// Whether `file` is the regular file `id`, without following a link.
fn is_file_id(file: &Path, id: FileId) -> bool {
    file.symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && id_of(&meta) == id)
}

/// What the disk does in one step, so that no other program comes in between.
/// The standard library has neither.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
pub(crate) mod in_one_step {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    use std::io;
    use std::path::Path;

    /// Each of the two files gets the name of the other one.
    pub fn exchange(one: impl AsRef<Path>, other: impl AsRef<Path>) -> io::Result<()> {
        let (one, other) = (one.as_ref(), other.as_ref());
        Ok(renameat_with(CWD, one, CWD, other, RenameFlags::EXCHANGE)?)
    }

    /// Gives the file a new name. Fails if that name is taken.
    pub fn rename_to_free(from: &Path, to: &Path) -> io::Result<()> {
        Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
    }
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
pub(crate) mod in_one_step {
    use std::io;
    use std::path::Path;

    pub fn exchange(_one: impl AsRef<Path>, _other: impl AsRef<Path>) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn rename_to_free(_from: &Path, _to: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Creates the document `path`, given from the folder `root`, with the
/// folders that are missing. It never replaces a file, and is refused on a
/// disk that cannot guarantee that.
pub fn create(root: &Path, path: &Path, content: &[u8]) -> Result<(), Stopped> {
    put(root, path, Source::Text(content), None, &|_, _| Ok(())).map(|_| ())
}

/// What a new file is made of.
#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Text(&'a [u8]),
    /// This text, with the rights and the other attributes of the document
    /// that it stands for from then on.
    Like(&'a [u8], &'a Seen),
    /// This file itself, which gets a second name.
    Same(&'a Seen),
}

/// The identity, initial rights and open file handle of a file that [`put`]
/// made in this run.
#[derive(Debug)]
pub(crate) struct Made {
    pub id: FileId,
    rights: Changed,
    file: Option<File>,
}

impl Made {
    fn still_initial(&self, now: &Changed) -> bool {
        #[cfg(unix)]
        let mode_ok = (now.0 & 0o7777) == 0o600;
        #[cfg(not(unix))]
        let mode_ok = true;
        #[cfg(target_os = "linux")]
        let no_acl = !now
            .3
            .iter()
            .any(|(name, _)| name.starts_with(b"system.posix_acl"));
        #[cfg(not(target_os = "linux"))]
        let no_acl = true;
        mode_ok && no_acl && *now == self.rights
    }
}

/// [`create`] for every source. Returns the identity and initial rights of the
/// created file.
pub(crate) fn put(
    root: &Path,
    path: &Path,
    source: Source,
    log: Option<&Log>,
    before: Before,
) -> Result<Made, Stopped> {
    put_with(root, path, source, log, before).map_err(nothing_written)
}

/// Takes the document away if it is still what was read, with the same rights,
/// and if its `copy` and `note` are still there.
pub(crate) fn take_away(
    seen: &Seen,
    copy: Option<&Confirmed>,
    note: Option<&Confirmed>,
    log: Option<&Log>,
    before: Before,
) -> Result<(), Stopped> {
    take_away_for(Platform::current(), seen, copy, note, log, before)
}

fn take_away_for(
    platform: Platform,
    seen: &Seen,
    copy: Option<&Confirmed>,
    note: Option<&Confirmed>,
    log: Option<&Log>,
    before: Before,
) -> Result<(), Stopped> {
    check_write_support(platform, WriteKind::MoveOrRemove)?;
    seen.take_away(copy, note, log, before)
        .map_err(nothing_written)
}

/// The open file at a destination, verified on the open descriptor by device,
/// inode and content checksum before any change of rights.
enum OwnFile {
    File(File),
    Missing,
    NotOurs,
}

/// Opens `path` inside `root` without following links and checks, on that open
/// file, that it is a regular file matching `id` and `expected_sum`.
fn open_own(
    root: &Path,
    path: &Path,
    id: FileId,
    expected_sum: Option<&str>,
) -> io::Result<OwnFile> {
    let (Some(above), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(OwnFile::NotOurs);
    };
    let folder = match hold_below(root, above) {
        Ok(folder) => folder,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(OwnFile::Missing),
        Err(e) => return Err(e),
    };
    let file = match folder.file(Path::new(name)) {
        Ok(file) => file,
        Err(NotOpened::Unreadable(e)) if e.kind() == ErrorKind::NotFound => {
            return Ok(OwnFile::Missing);
        }
        Err(NotOpened::NoFile | NotOpened::Exchanged) => return Ok(OwnFile::NotOurs),
        Err(NotOpened::Unreadable(e)) => return Err(e),
    };
    let meta = file.metadata()?;
    let (Some(id), Some(expected_sum)) = (id, expected_sum) else {
        return Ok(OwnFile::NotOurs);
    };
    if !meta.is_file() || id_of(&meta) != Some(id) {
        return Ok(OwnFile::NotOurs);
    }
    let bytes = match read_bounded(&file, MAX_OUTPUT_BYTES) {
        Ok(bytes) => bytes,
        Err(ReadBounded::NotRegular | ReadBounded::TooLarge { .. }) => return Ok(OwnFile::NotOurs),
        Err(ReadBounded::Io(e)) => return Err(e),
    };
    if checksum(&bytes) != expected_sum {
        return Ok(OwnFile::NotOurs);
    }
    Ok(OwnFile::File(file))
}

/// Gives the file that this run made at `path` inside `root` the group and
/// permissions of `seen`, after verifying on the open file kept from writing
/// that `path` still leads to it and that it still has the recorded `content`
/// and initial rights it was made with.
pub(crate) fn give_rights(
    root: &Path,
    path: &Path,
    made: &Made,
    content: &[u8],
    seen: &Seen,
    before: Before,
) -> Result<(), Stopped> {
    let shown = slashed(path);
    let give = || -> Result<(), Trouble> {
        let failed = |e: io::Error| {
            trouble(
                format!("Could not set the rights of {shown}: {}.", cause(e.kind())),
                "",
            )
        };
        let unchanged = || {
            trouble(
                format!("{shown} changed while Lore was writing. Its rights were not changed."),
                "",
            )
        };
        let (Some(above), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(unchanged());
        };
        let Some(file) = made.file.as_ref() else {
            return Err(unchanged());
        };
        before(Step::Rights, &shown).map_err(failed)?;
        let Some(bytes) = read_open_bytes(file, content.len() as u64) else {
            return Err(unchanged());
        };
        if checksum(&bytes) != checksum(content) {
            return Err(unchanged());
        }
        let now = changed_at(file).map_err(failed)?;
        if !made.still_initial(&now) {
            return Err(trouble(
                format!(
                    "The rights or the access list of {shown} changed while Lore was writing. \
                     Its rights were not changed."
                ),
                "",
            ));
        }
        let folder = match hold_below(root, above) {
            Ok(folder) => folder,
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(unchanged()),
            Err(e) => return Err(failed(e)),
        };
        if folder.file_id(Path::new(name)) != made.id {
            return Err(unchanged());
        }
        same_group_gid(file, seen.rights.2).map_err(|_| seen.group_stays())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            give_permissions(file, fs::Permissions::from_mode(seen.rights.0 & 0o7777))
                .map_err(failed)?;
        }
        Ok(())
    };
    give().map_err(nothing_written)
}

/// Makes a copy from an earlier run at `path` inside `root` readable for its
/// owner only, if the open file matches `id` and `expected_sum`. Returns a
/// sentence to add to the stop message, or `None` if no file is there.
pub(crate) fn make_private_own(
    root: &Path,
    path: &Path,
    id: FileId,
    expected_sum: Option<&str>,
    before: Before,
) -> Option<String> {
    let shown = slashed(path);
    match open_own(root, path, id, expected_sum) {
        Ok(OwnFile::Missing) => None,
        Ok(OwnFile::NotOurs) => Some(format!(
            "{shown} was left alone because it is not the file Lore wrote."
        )),
        Ok(OwnFile::File(file)) => {
            match before(Step::Rights, &shown).and_then(|()| narrow_private(&file)) {
                Ok(()) => Some(format!("{shown} was made readable for its owner only.")),
                Err(e) => Some(format!(
                    "Could not make {shown} readable for its owner only: {}.",
                    cause(e.kind())
                )),
            }
        }
        Err(e) => Some(format!(
            "Could not make {shown} readable for its owner only: {}.",
            cause(e.kind())
        )),
    }
}

/// Whether the file can be taken away: it and its folder can be written, and
/// the disk can give it a free name in one step. It need not be able to
/// exchange two files, which some USB sticks cannot.
pub(crate) fn may_take_away(seen: &Seen, before: Before) -> Result<(), Stopped> {
    may_take_away_for(Platform::current(), seen, before)
}

fn may_take_away_for(platform: Platform, seen: &Seen, before: Before) -> Result<(), Stopped> {
    check_write_support(platform, WriteKind::MoveOrRemove)?;
    let may = || {
        seen.may_be_written()?;
        let _pinned = seen.pin()?;
        let failed = |e: io::Error| match is_refused(&e) {
            true => trouble(format!("{} cannot be written.", seen.folder_name), ""),
            false => could_not_write(&seen.name, &e),
        };
        let mut one = Temporary::new(&seen.folder, true).map_err(failed)?;
        let owner = owner_of(one.open().map_err(failed)?).map_err(failed)?;
        one.close();
        // A copy has the access list of the file, which may keep it here. A stop
        // must not leave the paper in it, so its content goes at once. It is
        // made from the open file, never through its name.
        let copy = cfg!(target_os = "macos").then(|| seen.attributes_copied(&seen.folder, owner));
        if let Some(mut copy) = copy.flatten() {
            copy.fill(b"").map_err(failed)?;
            if let Err(kept) = copy.can_go() {
                return Err(seen.is_locked("move", &seen.beside_all(&kept)));
            }
        }
        let renamed = before(Step::Try, &seen.name).and_then(|()| {
            let from = Path::new(&one.name);
            with_free_name(|name| in_one_step::rename_to_free(from, Path::new(name)))
        });
        match renamed {
            Ok((name, ())) => {
                drop(Created::at(Path::new(&name), b""));
                Ok(())
            }
            Err(e) if matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::InvalidInput) => {
                Err(trouble(
                    format!(
                        "The disk of {} cannot give a file a free name in one step. A file that \
                         another program saves meanwhile could be lost there.",
                        seen.name
                    ),
                    "Copy the file to another disk, and give that copy.",
                ))
            }
            Err(e) => Err(failed(e)),
        }
    };
    may().map_err(nothing_written)
}

/// A new file that [`confirm`] has found on the disk. Whatever it is a copy of
/// may go only while it is still there.
pub(crate) struct Confirmed<'a> {
    /// Its folder, without links.
    folder: PathBuf,
    name: OsString,
    /// Its path as the user reads it.
    shown: String,
    id: FileId,
    content: &'a [u8],
}

impl Confirmed<'_> {
    /// Opens the file again and says whether it is the same one with the same
    /// bytes. To be asked directly before the other file is removed.
    pub fn is_there(&self) -> bool {
        let path = self.folder.join(&self.name);
        let is_same = || {
            path.symlink_metadata().is_ok_and(|meta| meta.is_file()) && file_id(&path) == self.id
        };
        let holds_the_same = || -> io::Result<bool> {
            let file = open_regular_nonblock(&path)?;
            let meta = file.metadata()?;
            if !meta.is_file() {
                return Ok(false);
            }
            let id = id_of(&meta);
            let Ok(now) = read_bounded(&file, self.content.len() as u64) else {
                return Ok(false);
            };
            Ok(id == self.id && now == self.content)
        };
        let is_folder = self
            .folder
            .canonicalize()
            .is_ok_and(|now| now == self.folder);
        // Its name is looked at once more, because it may lead to another file
        // by the time that this one is read.
        is_folder && is_same() && holds_the_same().unwrap_or(false) && is_same()
    }

    /// Says that the file is not there any more, and that `kept` is.
    fn lost(&self, kept: &str) -> Trouble {
        let shown = &self.shown;
        match self.folder.join(&self.name).symlink_metadata() {
            Ok(_) => trouble(
                format!("{shown} changed while Lore was writing. Both are kept: {kept} and {shown}."),
                "Compare them, remove the one that you do not need, then run the same command again.",
            ),
            Err(_) => trouble(
                format!("{shown} is gone since Lore wrote it. Source retained: {kept}."),
                AGAIN,
            ),
        }
    }

    /// Stops the run because the file is not there any more. `kept` names every
    /// other file that is.
    pub fn stop(&self, kept: &str) -> Stopped {
        nothing_written(self.lost(kept))
    }
}

/// Reads the new file `path` in the collection `root` again, and writes it and
/// every folder down to it through to the disk. Only after this has worked may
/// the file go that it is a copy of. `root` is a path without links.
pub(crate) fn confirm<'a>(
    root: &Path,
    path: &Path,
    content: &'a [u8],
    before: Before,
) -> Result<Confirmed<'a>, Stopped> {
    let shown = slashed(path);
    let mut id = None;
    let above = path.parent().unwrap_or(Path::new(""));
    let mut confirm = || -> io::Result<bool> {
        before(Step::Confirm, &shown)?;
        let _pinned = Pinned::into(&hold_below(root, above)?)?;
        if !stands_in(&root.join(above)) {
            return Ok(false);
        }
        let name = Path::new(path.file_name().unwrap_or_default());
        let file = open_regular_nonblock(name)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Ok(false);
        }
        id = id_of(&meta);
        if !holds(name, id, content) {
            return Ok(false);
        }
        write_through(&file)?;
        for folder in above.ancestors() {
            write_through(&open_dir_nonblock(&root.join(folder))?)?;
        }
        Ok(true)
    };
    let cause = match confirm() {
        Ok(true) => {
            return Ok(Confirmed {
                folder: root.join(above),
                name: path.file_name().unwrap_or_default().to_os_string(),
                shown,
                id,
                content,
            })
        }
        Ok(false) => format!("{shown} changed while Lore was writing."),
        Err(_) => format!("It could not be confirmed that {shown} is on the disk."),
    };
    Err(nothing_written(trouble(cause, AGAIN)))
}

/// Gives the file `aside`, which a stopped run took out of its place, its name
/// `path` back. Fails if another file has that name. Both paths count from
/// `root` or are whole ones, and lie in one folder.
pub(crate) fn give_back(root: &Path, aside: &Path, path: &Path) -> Result<(), Stopped> {
    let shown = slashed(path);
    let give = || -> io::Result<()> {
        let above = path.parent().unwrap_or(Path::new(""));
        let folder = match path.is_absolute() {
            // Outside the collection the folder is opened as it is named.
            true => hold(above)?,
            false => hold_below(root, above)?,
        };
        let _pinned = Pinned::into(&folder)?;
        let name = |path: &Path| PathBuf::from(path.file_name().unwrap_or_default());
        in_one_step::rename_to_free(&name(aside), &name(path))?;
        write_folder_through();
        Ok(())
    };
    give().map_err(|e| nothing_written(could_not_write(&shown, &e)))
}

/// Gives the file the name `new` in its folder, which is another spelling of
/// its own, in one single step.
pub(crate) fn respell(seen: &Seen, new: &str, before: Before) -> Result<(), Stopped> {
    respell_for(Platform::current(), seen, new, before)
}

fn respell_for(platform: Platform, seen: &Seen, new: &str, before: Before) -> Result<(), Stopped> {
    check_write_support(platform, WriteKind::MoveOrRemove)?;
    let respelled = seen.respell(OsStr::new(new), before);
    respelled.map_err(nothing_written)
}

/// Whether the disk takes `new`, a name in the same folder, for the document.
pub(crate) fn is_same_name(seen: &Seen, new: &str) -> bool {
    #[cfg(unix)]
    {
        file_id(&seen.folder.join(new)) == seen.id
    }
    #[cfg(not(unix))]
    {
        let candidate = seen.folder.join(new);
        candidate.symlink_metadata().is_ok()
            && candidate
                .canonicalize()
                .is_ok_and(|real| real == seen.folder.join(&seen.file))
    }
}

/// Fails if the document is no longer what was read.
pub(crate) fn compare(seen: &Seen) -> Result<(), Stopped> {
    let compare = || {
        let _pinned = seen.pin()?;
        seen.compare()
    };
    compare().map_err(nothing_written)
}

/// Removes the file `path` of a run that stopped, if it is one and `is_ours`
/// knows it by its identity or its content.
pub(crate) fn clear(root: &Path, path: &Path, is_ours: &dyn Fn(FileId, &[u8]) -> bool) {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let folder = match path.is_absolute() {
        // Outside the collection the folder is opened as it is named.
        true => hold(folder),
        false => hold_below(root, folder),
    };
    let Ok(folder) = folder else {
        return;
    };
    let Ok(_pinned) = Pinned::into(&folder) else {
        return;
    };
    let is_it = |file: &Path| {
        read_once(file, MAX_OUTPUT_BYTES, &|| ()).is_some_and(|(id, bytes)| is_ours(id, &bytes))
    };
    remove_as_judged(Path::new(name), &is_it);
}

/// Whether `name` has the form of the names that [`with_free_name`] gives.
pub(crate) fn is_temporary(name: &str) -> bool {
    let numbers = name
        .strip_prefix(".lore-")
        .and_then(|rest| rest.strip_suffix(".tmp"));
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    numbers
        .and_then(|numbers| numbers.split_once('-'))
        .is_some_and(|(a, b)| is_number(a) && is_number(b))
}

#[cfg(feature = "test-stops")]
pub(crate) fn test_stop(point: &str) {
    if env::var_os("LORE_TEST_STOP").as_deref() == Some(OsStr::new(point)) {
        use std::io::Read;
        let _ = writeln!(io::stderr(), "LORE_TEST_STOP:{point}");
        let _ = io::stderr().flush();
        let mut buf = [0u8; 1];
        let _ = io::stdin().read(&mut buf);
    }
}

/// Returns the identity and initial rights of the new file, or for
/// [`Source::Same`] the identity of the linked source file.
fn put_with(
    root: &Path,
    path: &Path,
    source: Source,
    log: Option<&Log>,
    before: Before,
) -> Result<Made, Trouble> {
    let kind = match source {
        Source::Text(_) => WriteKind::NewDocument,
        Source::Like(_, _) | Source::Same(_) => WriteKind::MoveOrRemove,
    };
    write_support_trouble(Platform::current(), kind)?;
    let shown = slashed(path);
    let failed = |e: io::Error| could_not_write(&shown, &e);
    let whole = std::path::absolute(root.join(path)).map_err(failed)?;
    let root = root.canonicalize().map_err(failed)?;
    let mut names = names_in(&root, path)?;
    let Some(file) = names.pop() else {
        return Err(trouble("A new file needs a name.".to_string(), ""));
    };

    let top = hold(&root).map_err(failed)?;
    let _pinned = Pinned::into(&top).map_err(failed)?;
    let mut made = MadeFolders(Vec::new());
    let (folder, _held) = enter(&root, top, &names, &shown, &mut made)?;
    if let Some(next) = way_of_codeflow(&whole, &folder.join(file)) {
        return Err(of_codeflow(&shown, next));
    }
    // The old name of a file that moves goes in the same run.
    let old = match source {
        Source::Like(_, seen) | Source::Same(seen) if seen.folder == folder => Some(&*seen.file),
        _ => None,
    };
    free_of_capitals(file, old, &shown)?;
    let exists = || trouble(format!("{shown} exists."), "Give another name.");
    if Path::new(file).symlink_metadata().is_ok() {
        return Err(exists());
    }
    let refused = |e: io::Error| {
        if is_refused(&e) {
            cannot_be_written(&root, &folder)
        } else {
            failed(e)
        }
    };
    if let Source::Same(seen) = source {
        before(Step::Fill, &shown).map_err(failed)?;
        #[cfg(feature = "test-stops")]
        test_stop("same-before-link");
        let from_id = || seen.held().ok()?.file_id(Path::new(&seen.file));
        let not_linked = |e: io::Error| match e.kind() {
            _ if Path::new(file).symlink_metadata().is_ok() => exists(),
            ErrorKind::StorageFull => failed(e),
            _ if is_refused(&e) => cannot_be_written(&root, &folder),
            _ => is_unprotected(),
        };
        before(Step::Link, &shown).map_err(not_linked)?;
        // Only a folder that is moved between this look and the link is missed.
        if !stands_in(&folder) {
            let inside = folder.strip_prefix(&root).unwrap_or(&folder);
            return Err(exchanged(&folder, &folder_name(&root, inside)));
        }
        seen.held()
            .and_then(|held| link_from(&held, &seen.file, file))
            .map_err(not_linked)?;
        let linked = Created::at(Path::new(file), &seen.content);
        if linked.id != seen.id {
            // Another program has put a file there. If it was put where the
            // first name leads, that name still holds it, so only the duplicate
            // link goes.
            let linked_id = linked.id;
            linked.keep();
            if linked_id == from_id() {
                remove_as_judged(Path::new(file), &|f| {
                    is_file_id(f, linked_id) && from_id() == linked_id
                });
            }
            return Err(seen.changed());
        }
        linked.keep();
        write_folder_through();
        made.0.clear(); // They stay.
        return Ok(Made {
            id: seen.id,
            rights: (0, 0, 0, Vec::new()),
            file: None,
        });
    }
    let mut new = match source {
        // The new file is made from the open document, never through its name,
        // and starts readable for its owner only (0o600). It gets the rights of
        // the source only at the end, through `give_rights`.
        Source::Like(_, seen) => {
            let rights = seen.rights().map_err(|_| seen.changed())?;
            let owner = {
                let own = Temporary::new(&folder, true).map_err(refused)?;
                let own_file = own.open().map_err(failed)?;
                same_group(own_file, &rights).map_err(|_| seen.group_stays())?;
                owner_of(own_file).map_err(failed)?
            };
            let copy = seen.attributes_copied(&folder, owner);
            let copy = copy.ok_or_else(|| seen.attributes_stay(&shown))?;
            let is_as_read = copy
                .original
                .as_ref()
                .is_some_and(|(_, then)| *then == seen.rights);
            if !is_as_read {
                return Err(seen.rights_changed());
            }
            copy
        }
        Source::Text(_) => Temporary::new(&folder, false).map_err(refused)?,
        Source::Same(_) => unreachable!(),
    };
    // Counted from the folder itself, so that it goes even if its path leads
    // elsewhere by then.
    let mut temporary = Created {
        path: PathBuf::from(&new.name),
        id: new._created.id,
        content: new._created.content.clone(),
        is_kept: Cell::new(false),
        removal_name: None,
    };
    if let Some(log) = log {
        if let Ok((_, removal)) = free_name_in(Path::new(""), 0) {
            temporary.removal_name = Some(removal.clone());
            new._created.removal_name = Some(removal.clone());
            log.note_with_removal(&folder, &new, &removal)?;
        } else {
            log.note(&[(&folder, &new)])?;
        }
    }
    before(Step::Fill, &shown).map_err(failed)?;
    match source {
        Source::Text(content) => {
            new.fill(content).map_err(failed)?;
            temporary.set_content(content);
        }
        Source::Like(content, seen) => {
            new.fill(content).map_err(failed)?;
            temporary.set_content(content);
            if let Err(kept) = new.can_go() {
                temporary.keep();
                let prefix = &shown[..shown.rfind('/').map_or(0, |i| i + 1)];
                let names: Vec<String> = kept
                    .iter()
                    .map(|name| format!("{prefix}{}", name.to_string_lossy()))
                    .collect();
                return Err(seen.is_locked("move", &names.join(", ")));
            }
        }
        Source::Same(_) => unreachable!(),
    }
    new.close();
    let expected: &[u8] = match source {
        Source::Text(content) | Source::Like(content, _) => content,
        Source::Same(_) => unreachable!(),
    };
    // Keep the open file from before it gets its name so `give_rights` never
    // has to open it again on Unix. On Windows keeping it open blocks removal
    // of the temporary name.
    #[cfg(unix)]
    let (kept_file, made_rights) = if let Source::Like(_, _) = source {
        let open = Folder::open(Path::new("."))
            .and_then(|here| here.file(Path::new(&new.name)))
            .map_err(|_| trouble(format!("{shown} changed while Lore was writing."), AGAIN))?;
        if open.metadata().ok().and_then(|m| id_of(&m)) != temporary.id {
            return Err(trouble(
                format!("{shown} changed while Lore was writing."),
                AGAIN,
            ));
        }
        let rights = changed_at(&open).map_err(failed)?;
        (Some(open), rights)
    } else {
        (None, (0, 0, 0, Vec::new()))
    };
    #[cfg(not(unix))]
    let (kept_file, made_rights): (Option<File>, Changed) = (None, (0, 0, 0, Vec::new()));
    // The identity of the file that gets the second name, looked up anew.
    let from_id = || file_id(Path::new(&new.name));
    let not_linked = |e: io::Error| match e.kind() {
        _ if Path::new(file).symlink_metadata().is_ok() => exists(),
        ErrorKind::StorageFull => failed(e),
        _ => is_unprotected(),
    };
    before(Step::Link, &shown).map_err(not_linked)?;
    // Only a folder that is moved between this look and the link is missed.
    if !stands_in(&folder) {
        let inside = folder.strip_prefix(&root).unwrap_or(&folder);
        return Err(exchanged(&folder, &folder_name(&root, inside)));
    }
    if let Source::Like(_, seen) = source {
        if !new.is_original_as_copied() {
            return Err(seen.rights_changed());
        }
    }
    fs::hard_link(&new.name, file).map_err(not_linked)?;
    let id = temporary.id;
    let linked = Created::at(Path::new(file), expected);
    if linked.id != id {
        // Another program has put a file there. If it was put where the first
        // name leads, that name still holds it, so only the duplicate link goes.
        let linked_id = linked.id;
        linked.keep();
        if linked_id == from_id() {
            remove_as_judged(Path::new(file), &|f| {
                is_file_id(f, linked_id) && from_id() == linked_id
            });
        }
        return Err(trouble(
            format!("{shown} changed while Lore was writing."),
            AGAIN,
        ));
    }
    if let Source::Like(_, seen) = source {
        let keep_both = || {
            // The new name keeps the edited file; only the temporary name goes
            // while the new name still points to that inode.
            let temp_id = temporary.id;
            temporary.keep();
            new._created.keep();
            remove_as_judged(Path::new(&new.name), &|f| {
                is_file_id(f, temp_id) && is_file_id(Path::new(file), temp_id)
            });
            trouble(
                format!(
                    "{shown} changed while Lore was writing. Both are kept: {} and {shown}.",
                    seen.name
                ),
                "Compare them and keep what you need.",
            )
        };
        if !new.is_original_as_copied() {
            if !linked.discard() {
                return Err(keep_both());
            }
            return Err(seen.rights_changed());
        }
        let is_unchanged = kept_file.as_ref().is_some_and(|open| {
            read_open_bytes(open, expected.len() as u64).is_some_and(|bytes| bytes == expected)
                && changed_at(open).is_ok_and(|now| now == made_rights)
        });
        if !is_unchanged {
            linked.keep();
            return Err(keep_both());
        }
    }
    linked.keep();
    write_folder_through();
    made.0.clear(); // They stay.
    Ok(Made {
        id: temporary.id,
        rights: made_rights,
        file: kept_file,
    })
}

/// Makes the folder `path`, given from the folder `root`, with those above it.
/// One that is there stays as it is.
pub fn make_folder(root: &Path, path: &Path) -> Result<(), Stopped> {
    let make = || {
        let shown = format!("{}/", slashed(path));
        let failed = |e: io::Error| could_not_write(&shown, &e);
        let root = root.canonicalize().map_err(failed)?;
        let names = names_in(&root, path)?;
        let top = hold(&root).map_err(failed)?;
        let _pinned = Pinned::into(&top).map_err(failed)?;
        let mut made = MadeFolders(Vec::new());
        enter(&root, top, &names, &shown, &mut made)?;
        made.0.clear(); // They stay.
        Ok(())
    };
    make().map_err(nothing_written)
}

/// Whether a new file can be written into the folder `inside` of `root`, which
/// is there. Found out with a file that goes again at once.
///
/// Nothing is made before the folder is known to lie inside `root`. A link may
/// lead to another folder of the collection, so the place is looked up first;
/// the file is then made in that folder as opened from `root`, one part after
/// the other without following a link, whatever takes its path meanwhile.
pub fn may_write_into(root: &Path, inside: &Path) -> Result<(), Stopped> {
    may_write_into_with(root, inside, &|_, _| Ok(()))
}

fn may_write_into_with(root: &Path, inside: &Path, before: Before) -> Result<(), Stopped> {
    let may = || {
        let shown = folder_name(root, inside);
        let failed = |e: io::Error| could_not_write(&shown, &e);
        let root = root.canonicalize().map_err(failed)?;
        names_in(&root, inside)?;
        let place = root.join(inside).canonicalize().map_err(failed)?;
        let Ok(below) = place.strip_prefix(&root) else {
            return Err(lies_outside(&root, &shown));
        };
        let folder = Folder::open(&root).and_then(|root| root.folder(below));
        let folder = folder.map_err(|_| exchanged(&place, &shown))?;
        before(Step::Try, &shown).map_err(failed)?;
        match probe(&folder) {
            Ok(()) => Ok(()),
            Err(e) if is_refused(&e) => Err(cannot_be_written(&root, &place)),
            Err(e) => Err(failed(e)),
        }
    };
    may().map_err(nothing_written)
}

/// Makes a file in the open folder and removes it again.
#[cfg(unix)]
fn probe(folder: &Folder) -> io::Result<()> {
    use rustix::fs::{openat, unlinkat, AtFlags, Mode, OFlags};
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let (name, file) =
        with_free_name(|name| Ok(openat(folder, name, flags, Mode::RUSR | Mode::WUSR)?))?;
    // Only the file that was made, still readable and empty, goes.
    let made = File::from(file).metadata().map(|meta| id_of(&meta))?;
    let is_empty_own = || -> Option<bool> {
        let open = folder.file(Path::new(&name)).ok()?;
        let id = id_of(&open.metadata().ok()?);
        let bytes = read_bounded(&open, 0).ok()?;
        Some(id == made && bytes.is_empty())
    };
    if is_empty_own() == Some(true) {
        unlinkat(folder, &name, AtFlags::empty())?;
    }
    Ok(())
}

/// Whether the document has an access list or attributes of its user, which
/// a new file would not have.
#[cfg(target_os = "linux")]
fn has_own_attributes(file: &File) -> io::Result<bool> {
    let mut names = vec![0u8; 64 * 1024];
    let length = match rustix::fs::flistxattr(file, &mut names[..]) {
        Ok(length) => length,
        Err(rustix::io::Errno::NOTSUP) => return Ok(false),
        // More names than fit are certainly some of the user's.
        Err(rustix::io::Errno::RANGE) => return Ok(true),
        Err(e) => return Err(e.into()),
    };
    let mut names = names[..length].split(|byte| *byte == 0);
    Ok(names.any(|name| name.starts_with(b"system.posix_acl") || name.starts_with(b"user.")))
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn has_own_attributes(_: &File) -> io::Result<bool> {
    Ok(false)
}

/// Takes from a new file the access list that the default list of its folder
/// gave it. The rights that are set later would make its entries count.
#[cfg(target_os = "linux")]
fn without_access_list(file: &File) -> io::Result<()> {
    use rustix::io::Errno;
    match rustix::fs::fremovexattr(file, "system.posix_acl_access") {
        Ok(()) | Err(Errno::NODATA | Errno::NOTSUP) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn without_access_list(_: &File) -> io::Result<()> {
    Ok(())
}

/// Elsewhere Lore has no handle of a folder, and goes by its path.
#[cfg(not(unix))]
fn probe(folder: &Folder) -> io::Result<()> {
    let _pinned = Pinned::into(folder)?;
    Temporary::new(folder.path(), false).map(drop)
}

/// Whether a file can get the name `new` in one step, which nothing else can
/// have taken by then. `inside` is the folder of that name, or the nearest one
/// above it that is there. The file is `old`, or one that is made there.
/// Found out with a second name that goes again at once.
pub(crate) fn may_link(
    root: &Path,
    inside: &Path,
    old: Option<&Seen>,
    new: &str,
    before: Before,
) -> Result<(), Stopped> {
    let may = || {
        let failed = |e: io::Error| could_not_write(new, &e);
        if let Some(seen) = old.filter(|_| cfg!(target_os = "macos")) {
            // A copy has the access list of the file. If it cannot go, the old
            // name of the file could not go either.
            let _pinned = seen.pin()?;
            let owner = {
                let own = Temporary::new(&seen.folder, true).map_err(failed)?;
                owner_of(own.open().map_err(failed)?).map_err(failed)?
            };
            let copy = seen.attributes_copied(&seen.folder, owner);
            if let Some(Err(kept)) = copy.map(|copy| copy.can_go()) {
                return Err(seen.is_locked("move", &seen.beside_all(&kept)));
            }
        }
        let folder = root.join(inside);
        let held = hold(root).and_then(|root| below(&root, inside));
        let _pinned = held.and_then(|held| Pinned::into(&held)).map_err(failed)?;
        let mut made = Temporary::new(&folder, true).map_err(failed)?;
        made.close();
        let link = |second: &OsStr| match old {
            Some(seen) => seen
                .held()
                .and_then(|held| link_from(&held, &seen.file, second)),
            None => fs::hard_link(&made.name, second),
        };
        let linked = before(Step::Link, new).and_then(|()| with_free_name(link));
        match linked {
            Ok((second, ())) => {
                let id = old.map_or(made._created.id, |seen| seen.id);
                if !remove_trial_link(Path::new(&second), id) {
                    return Err(trouble(
                        format!(
                            "Could not remove the trial link {}. It stays.",
                            slashed(&inside.join(&second))
                        ),
                        "Remove it by hand.",
                    ));
                }
                Ok(())
            }
            Err(e) => match (e.kind(), old) {
                (ErrorKind::CrossesDevices, Some(seen)) => Err(trouble(
                    format!(
                        "{} and {new} would lie on two disks, and Lore moves a file only on its \
                         own.",
                        seen.name
                    ),
                    "Give a name on the same disk.",
                )),
                (ErrorKind::StorageFull, _) => Err(failed(e)),
                _ => Err(is_unprotected()),
            },
        }
    };
    may().map_err(nothing_written)
}

fn is_unprotected() -> Trouble {
    let cause = "This disk cannot protect a new file from being overwritten.";
    trouble(cause.to_string(), "")
}

/// Whether the document can be given a new content, also by its disk.
pub fn may_replace(seen: &Seen) -> Result<(), Stopped> {
    may_be_exchanged(seen, "replace")
}

/// Whether each document can be given its new content, and whether all of them
/// are still what was read. For a run that replaces many documents one after
/// the other: a file of Lore's own lies beside only one of them at a time.
pub(crate) fn may_replace_all(changes: &[Replacement], before: Before) -> Result<(), Stopped> {
    may_replace_all_for(Platform::current(), changes, before)
}

fn may_replace_all_for(
    platform: Platform,
    changes: &[Replacement],
    before: Before,
) -> Result<(), Stopped> {
    check_write_support(platform, WriteKind::EditExisting)?;
    for change in changes {
        let may = || {
            change.seen.may_be_written()?;
            let mut new = change.make(before)?;
            change.fill(&mut new, before)?;
            change.try_exchange(&new, "replace", before)
        };
        may().map_err(nothing_written)?;
    }
    for Replacement { seen, .. } in changes {
        let compare = || {
            let happened = before(Step::Compare, &seen.name);
            happened.map_err(|e| could_not_write(&seen.name, &e))?;
            let _pinned = seen.pin()?;
            seen.compare()
        };
        compare().map_err(nothing_written)?;
    }
    Ok(())
}

/// Whether the file can lose its name, also by its disk.
pub(crate) fn may_move(seen: &Seen) -> Result<(), Stopped> {
    may_be_exchanged(seen, "move")
}

fn may_be_exchanged(seen: &Seen, what: &str) -> Result<(), Stopped> {
    let kind = if what == "move" {
        WriteKind::MoveOrRemove
    } else {
        WriteKind::EditExisting
    };
    check_write_support(Platform::current(), kind)?;
    seen.may_be_written().map_err(nothing_written)?;
    let as_it_is = Replacement {
        seen: seen.clone(),
        content: seen.content.clone(),
    };
    let nothing: Before = &|_, _| Ok(());
    let tried = as_it_is.make(nothing).and_then(|mut new| {
        as_it_is.fill(&mut new, nothing)?;
        as_it_is.try_exchange(&new, what, nothing)
    });
    tried.map_err(nothing_written)
}

#[derive(Clone, Debug)]
struct OwnStaging {
    name: OsString,
    id: FileId,
    content: Vec<u8>,
}

struct OwnFileState {
    id: FileId,
    content: Vec<u8>,
    staging: Option<OwnStaging>,
}

/// The files of Lore's own that this program wrote or read, each by its real
/// path and as it was then. Only such a file is renewed or removed.
static OWN: Mutex<BTreeMap<PathBuf, OwnFileState>> = Mutex::new(BTreeMap::new());

fn own_files() -> MutexGuard<'static, BTreeMap<PathBuf, OwnFileState>> {
    OWN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn place_of_own(root: &Path, name: &str) -> io::Result<PathBuf> {
    Ok(root.canonicalize()?.join(name))
}

/// Remembers what this program read in a file of Lore's own, optionally with
/// its verified journal staging partner. The identity `id` was taken before the
/// file was read, so that a file which came in between is not taken for the one
/// that was read.
pub(crate) fn has_read_own_with_staging(
    root: &Path,
    name: &str,
    id: FileId,
    content: &[u8],
    staging: Option<(OsString, FileId, Vec<u8>)>,
) {
    if let Ok(place) = place_of_own(root, name) {
        let staging = staging.map(|(name, id, content)| OwnStaging { name, id, content });
        own_files().insert(
            place,
            OwnFileState {
                id,
                content: content.to_vec(),
                staging,
            },
        );
    }
}

#[cfg(test)]
pub(crate) fn has_read_own(root: &Path, name: &str, id: FileId, content: &[u8]) {
    has_read_own_with_staging(root, name, id, content, None);
}

/// Whether `(path, id)` is currently held as the active journal staging file
/// for `name` in `root`, so [`Record::clear`] keeps it for reuse and final
/// removal in [`remove`].
pub(crate) fn is_active_staging(root: &Path, name: &str, path: &str, id: FileId) -> bool {
    let Ok(place) = place_of_own(root, name) else {
        return false;
    };
    let own = own_files();
    own.get(&place)
        .and_then(|state| state.staging.as_ref())
        .is_some_and(|staged| staged.name == OsStr::new(path) && staged.id == id)
}

/// Reads an existing journal staging file in `root` without following links,
/// verifying its identity and content before reusing it on a resumed run.
pub(crate) fn read_reusable_staging(
    root: &Path,
    path: &str,
    expected_id: FileId,
    is_valid: &dyn Fn(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    expected_id?;
    let root = root.canonicalize().ok()?;
    let open = Folder::open(&root).ok()?.file(Path::new(path)).ok()?;
    let meta = open.metadata().ok()?;
    if !meta.is_file() || id_of(&meta) != expected_id {
        return None;
    }
    let bytes = read_bounded(&open, MAX_CONTROL_BYTES).ok()?;
    is_valid(&bytes).then_some(bytes)
}

/// [`create`] for a file of Lore's own in the folder `root`.
#[cfg(test)]
pub(crate) fn create_own(
    root: &Path,
    name: &str,
    content: &[u8],
    before: Before,
) -> Result<(), Stopped> {
    let made = put_with(root, Path::new(name), Source::Text(content), None, before);
    has_read_own_with_staging(root, name, made.map_err(nothing_written)?.id, content, None);
    Ok(())
}

/// Checks a serialized journal against `limit`.
fn check_journal_size(name: &str, len: usize, limit: u64) -> Result<(), Trouble> {
    if len as u64 > limit {
        return Err(trouble(
            format!(
                "{name} ({}) is larger than the {} limit.",
                format_limit(len as u64),
                format_limit(limit)
            ),
            "",
        ));
    }
    Ok(())
}

/// Creates an unnamed temporary file in the current folder, fills it with
/// `content`, and flushes it to disk. Returns `Ok(None)` when the filesystem
/// does not support `O_TMPFILE`.
#[cfg(target_os = "linux")]
fn create_unnamed_filled(content: &[u8]) -> io::Result<Option<File>> {
    use rustix::fs::{openat, Mode, OFlags, CWD};
    let flags = OFlags::WRONLY | OFlags::TMPFILE | OFlags::CLOEXEC;
    let fd = match openat(CWD, ".", flags, Mode::from_raw_mode(0o666)) {
        Ok(fd) => fd,
        Err(
            rustix::io::Errno::OPNOTSUPP
            | rustix::io::Errno::INVAL
            | rustix::io::Errno::ISDIR
            | rustix::io::Errno::NOENT
            | rustix::io::Errno::ACCES,
        ) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut file = File::from(fd);
    file.write_all(content)?;
    write_through(&file)?;
    Ok(Some(file))
}

/// Publishes an unnamed `O_TMPFILE` into the current folder at `target`.
#[cfg(target_os = "linux")]
fn link_unnamed(file: &File, target: &OsStr) -> io::Result<()> {
    use rustix::fs::{linkat, AtFlags, CWD};
    use std::os::fd::AsRawFd;
    let proc_fd = format!("/proc/self/fd/{}", file.as_raw_fd());
    Ok(linkat(
        CWD,
        proc_fd.as_str(),
        CWD,
        target,
        AtFlags::SYMLINK_FOLLOW,
    )?)
}

/// Creates the unfinished-run journal `name` in `root`.
///
/// On Linux with `O_TMPFILE`, the bytes stay unnamed until complete and are
/// linked straight to `name`, leaving no temporary name behind. Elsewhere on
/// macOS and Linux, a staging partner is created and recorded inside the
/// journal so every subsequent renewal overwrites that recorded inode and swaps
/// it into place via atomic exchange.
pub(crate) fn create_own_journal(
    root: &Path,
    name: &str,
    limit: u64,
    use_staging: bool,
    before: Before,
    make_json: &dyn Fn(Option<Noted>) -> String,
) -> Result<Option<Noted>, Stopped> {
    create_own_journal_inner(root, name, limit, use_staging, before, make_json)
        .map_err(nothing_written)
}

fn create_own_journal_inner(
    root: &Path,
    name: &str,
    limit: u64,
    use_staging: bool,
    before: Before,
    make_json: &dyn Fn(Option<Noted>) -> String,
) -> Result<Option<Noted>, Trouble> {
    write_support_trouble(Platform::current(), WriteKind::NewDocument)?;
    let path = Path::new(name);
    let shown = slashed(path);
    let failed = |e: io::Error| could_not_write(&shown, &e);
    let whole = std::path::absolute(root.join(path)).map_err(failed)?;
    let root_canon = root.canonicalize().map_err(failed)?;
    let mut names = names_in(&root_canon, path)?;
    let Some(file) = names.pop() else {
        return Err(trouble("A new file needs a name.".to_string(), ""));
    };
    let top = hold(&root_canon).map_err(failed)?;
    let _pinned = Pinned::into(&top).map_err(failed)?;
    let mut made = MadeFolders(Vec::new());
    let (folder, _held) = enter(&root_canon, top, &names, &shown, &mut made)?;
    if let Some(next) = way_of_codeflow(&whole, &folder.join(file)) {
        return Err(of_codeflow(&shown, next));
    }
    free_of_capitals(file, None, &shown)?;
    let exists = || trouble(format!("{shown} exists."), "Give another name.");
    if Path::new(file).symlink_metadata().is_ok() {
        return Err(exists());
    }
    let refused = |e: io::Error| {
        if is_refused(&e) {
            cannot_be_written(&root_canon, &folder)
        } else {
            failed(e)
        }
    };
    let not_linked = |e: io::Error| match e.kind() {
        _ if Path::new(file).symlink_metadata().is_ok() => exists(),
        ErrorKind::StorageFull => failed(e),
        _ => is_unprotected(),
    };

    #[cfg(target_os = "linux")]
    {
        let json = make_json(None);
        check_journal_size(name, json.len(), limit)?;
        before(Step::Fill, &shown).map_err(failed)?;
        if let Some(unnamed) = create_unnamed_filled(json.as_bytes()).map_err(refused)? {
            #[cfg(feature = "test-stops")]
            test_stop("journal-begin-after-temp");
            let id = unnamed.metadata().ok().and_then(|m| id_of(&m));
            before(Step::Link, &shown).map_err(not_linked)?;
            if !stands_in(&folder) {
                let inside = folder.strip_prefix(&root_canon).unwrap_or(&folder);
                return Err(exchanged(&folder, &folder_name(&root_canon, inside)));
            }
            link_unnamed(&unnamed, file).map_err(not_linked)?;
            let linked = Created::at(Path::new(file), json.as_bytes());
            if linked.id != id {
                linked.keep();
                return Err(trouble(
                    format!("{shown} changed while Lore was writing."),
                    AGAIN,
                ));
            }
            linked.keep();
            write_folder_through();
            made.0.clear();
            has_read_own_with_staging(&root_canon, name, id, json.as_bytes(), None);
            return Ok(None);
        }
    }

    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    let (mut staging, staging_noted) = if use_staging {
        let mut s = Temporary::new(&folder, false).map_err(refused)?;
        s.close();
        let noted = Noted {
            path: s.name.to_string_lossy().into_owned(),
            id: s._created.id,
            whole: None,
        };
        (Some(s), Some(noted))
    } else {
        (None, None)
    };
    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    let (mut staging, staging_noted): (Option<Temporary>, Option<Noted>) = {
        let _ = use_staging;
        (None, None)
    };

    let json = make_json(staging_noted.clone());
    check_journal_size(name, json.len(), limit)?;
    let mut new = Temporary::new(&folder, false).map_err(refused)?;
    let mut temporary = Created {
        path: PathBuf::from(&new.name),
        id: new._created.id,
        content: new._created.content.clone(),
        is_kept: Cell::new(false),
        removal_name: None,
    };
    before(Step::Fill, &shown).map_err(failed)?;
    new.fill(json.as_bytes()).map_err(failed)?;
    temporary.set_content(json.as_bytes());
    new.close();
    before(Step::Link, &shown).map_err(not_linked)?;
    if !stands_in(&folder) {
        let inside = folder.strip_prefix(&root_canon).unwrap_or(&folder);
        return Err(exchanged(&folder, &folder_name(&root_canon, inside)));
    }
    match in_one_step::rename_to_free(Path::new(&new.name), Path::new(file)) {
        Ok(()) => {
            temporary.keep();
            new._created.keep();
        }
        Err(e) if e.kind() == ErrorKind::Unsupported => {
            fs::hard_link(&new.name, file).map_err(not_linked)?;
        }
        Err(e) => return Err(not_linked(e)),
    }
    let linked = Created::at(Path::new(file), json.as_bytes());
    if linked.id != temporary.id {
        let linked_id = linked.id;
        linked.keep();
        if linked_id == file_id(Path::new(&new.name)) {
            remove_as_judged(Path::new(file), &|f| {
                is_file_id(f, linked_id) && file_id(Path::new(&new.name)) == linked_id
            });
        }
        return Err(trouble(
            format!("{shown} changed while Lore was writing."),
            AGAIN,
        ));
    }
    linked.keep();
    let own_staging = staging.take().map(|s| {
        s._created.keep();
        (s.name, s._created.id, Vec::new())
    });
    write_folder_through();
    made.0.clear();
    has_read_own_with_staging(
        &root_canon,
        name,
        temporary.id,
        json.as_bytes(),
        own_staging,
    );
    Ok(staging_noted)
}

/// Checks, in its folder, that a file of Lore's own is still what this program
/// wrote or read last.
fn compare_own(place: &Path, name: &str) -> Result<(), Trouble> {
    let file = Path::new(name);
    let own = own_files();
    let is_same = own
        .get(place)
        .is_some_and(|state| holds(file, state.id, &state.content));
    let changed = || trouble(format!("{name} changed while Lore was writing."), AGAIN);
    is_same.then_some(()).ok_or_else(changed)
}

/// Gives a file of Lore's own in the folder `root` a new content in one step:
/// a stop leaves the old or the new one, and never none. Fails if it is not
/// the one that this program wrote or read last. Whoever puts another file
/// there between that look and the exchange loses it, so this is not for
/// documents.
pub fn renew(root: &Path, name: &str, content: &[u8]) -> Result<(), Stopped> {
    renew_for(Platform::current(), root, name, content)
}

fn renew_for(platform: Platform, root: &Path, name: &str, content: &[u8]) -> Result<(), Stopped> {
    check_write_support(platform, WriteKind::EditExisting)?;
    let renew = || {
        let failed = |e: io::Error| could_not_write(name, &e);
        let place = place_of_own(root, name).map_err(failed)?;
        let _pinned = Pinned::into(&hold(root).map_err(failed)?).map_err(failed)?;
        renew_here(place, name, content)
    };
    renew().map_err(nothing_written)
}

/// Renews the journal `name` in `root`, returning the active staging entry
/// embedded in the renewed journal (if any).
pub(crate) fn renew_journal(
    root: &Path,
    name: &str,
    limit: u64,
    make_json: &dyn Fn(Option<Noted>) -> String,
) -> Result<Option<Noted>, Stopped> {
    check_write_support(Platform::current(), WriteKind::EditExisting)?;
    let renew = || {
        let failed = |e: io::Error| could_not_write(name, &e);
        let place = place_of_own(root, name).map_err(failed)?;
        let _pinned = Pinned::into(&hold(root).map_err(failed)?).map_err(failed)?;
        renew_journal_here(place, name, limit, "journal-renew-after-temp", make_json)
    };
    renew().map_err(nothing_written)
}

/// Renews the journal `place` (`name` in the current folder).
///
/// On Linux with `O_TMPFILE`, writes the new JSON to an unnamed inode, syncs,
/// links it to a free temporary name (born complete and recognizable by retry),
/// and renames it over `name`. Elsewhere when a pre-recorded staging partner is
/// held in `OWN`, overwrites that recorded inode in place and swaps it with
/// `name` via `in_one_step::exchange`, so no unrecorded temporary file is ever
/// created during renewal.
fn renew_journal_here(
    place: PathBuf,
    name: &str,
    limit: u64,
    stop_point: &str,
    make_json: &dyn Fn(Option<Noted>) -> String,
) -> Result<Option<Noted>, Trouble> {
    let failed = |e: io::Error| could_not_write(name, &e);
    #[cfg(not(feature = "test-stops"))]
    let _ = stop_point;

    #[cfg(target_os = "linux")]
    {
        let json = make_json(None);
        check_journal_size(name, json.len(), limit)?;
        if let Some(unnamed) = create_unnamed_filled(json.as_bytes()).map_err(failed)? {
            #[cfg(feature = "test-stops")]
            test_stop(stop_point);
            let id = unnamed.metadata().ok().and_then(|m| id_of(&m));
            compare_own(&place, name)?;
            let (temp, ()) = with_free_name(|temp| link_unnamed(&unnamed, temp)).map_err(failed)?;
            let created = Created::at(Path::new(&temp), json.as_bytes());
            fs::rename(&temp, name).map_err(failed)?;
            created.keep();
            let old_staging = {
                let mut own = own_files();
                let prev = own.get(&place).and_then(|s| s.staging.clone());
                own.insert(
                    place,
                    OwnFileState {
                        id,
                        content: json.into_bytes(),
                        staging: None,
                    },
                );
                prev
            };
            if let Some(staged) = old_staging {
                remove_as_judged(Path::new(&staged.name), &|f| {
                    holds(f, staged.id, &staged.content)
                });
            }
            write_folder_through();
            return Ok(None);
        }
    }

    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    {
        let snapshot = {
            let own = own_files();
            own.get(&place)
                .and_then(|s| Some((s.id, s.content.clone(), s.staging.clone()?)))
        };
        if let Some((cur_id, cur_content, staged)) = snapshot {
            use rustix::fs::{openat, Mode, OFlags, CWD};
            use std::io::Seek;
            let flags = OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            if let Ok(fd) = openat(CWD, &staged.name, flags, Mode::empty()) {
                let mut file = File::from(fd);
                let verified = file
                    .metadata()
                    .ok()
                    .is_some_and(|m| m.is_file() && id_of(&m) == staged.id)
                    && read_bounded(&file, MAX_CONTROL_BYTES)
                        .is_ok_and(|bytes| bytes == staged.content);
                if verified {
                    let next_noted = Noted {
                        path: staged.name.to_string_lossy().into_owned(),
                        id: cur_id,
                        whole: None,
                    };
                    let json = make_json(Some(next_noted.clone()));
                    check_journal_size(name, json.len(), limit)?;
                    file.set_len(0).map_err(failed)?;
                    file.seek(io::SeekFrom::Start(0)).map_err(failed)?;
                    #[cfg(feature = "test-stops")]
                    test_stop(stop_point);
                    file.write_all(json.as_bytes()).map_err(failed)?;
                    write_through(&file).map_err(failed)?;
                    if let Some(state) = own_files().get_mut(&place) {
                        if let Some(s) = state.staging.as_mut() {
                            s.content = json.as_bytes().to_vec();
                        }
                    }
                    compare_own(&place, name)?;
                    match in_one_step::exchange(&staged.name, name) {
                        Ok(()) => {
                            own_files().insert(
                                place,
                                OwnFileState {
                                    id: staged.id,
                                    content: json.into_bytes(),
                                    staging: Some(OwnStaging {
                                        name: staged.name,
                                        id: cur_id,
                                        content: cur_content,
                                    }),
                                },
                            );
                            write_folder_through();
                            return Ok(Some(next_noted));
                        }
                        Err(e) if e.kind() == ErrorKind::Unsupported => {
                            // Disk lacks atomic exchange: fall through to rename.
                        }
                        Err(e) => return Err(failed(e)),
                    }
                }
            }
        }
    }

    let json = make_json(None);
    check_journal_size(name, json.len(), limit)?;
    renew_here(place, name, json.as_bytes())?;
    Ok(None)
}

/// [`renew`] for the file `place`, which has `name` in the current folder.
fn renew_here(place: PathBuf, name: &str, content: &[u8]) -> Result<(), Trouble> {
    let failed = |e: io::Error| could_not_write(name, &e);
    let folder = place.parent().unwrap_or(&place);
    let mut new = Temporary::new(folder, false).map_err(failed)?;
    new.fill(content).map_err(failed)?;
    new.close();
    compare_own(&place, name)?;
    fs::rename(&new.name, name).map_err(failed)?;
    new._created.keep();
    let old_staging = {
        let mut own = own_files();
        let prev = own.get(&place).and_then(|s| s.staging.clone());
        own.insert(
            place,
            OwnFileState {
                id: new._created.id,
                content: content.to_vec(),
                staging: None,
            },
        );
        prev
    };
    if let Some(staged) = old_staging {
        remove_as_judged(Path::new(&staged.name), &|f| {
            holds(f, staged.id, &staged.content)
        });
    }
    write_folder_through();
    Ok(())
}

/// Removes the idle journal staging partner on a clean error stop so no
/// temporary file sits beside `.lore-unfinished.json` while the run waits.
/// On `SIGKILL` this does not run, and the journal already records the staging
/// partner's identity so retry recognises and removes it.
pub(crate) fn release_staging(root: &Path, name: &str) {
    let Ok(place) = place_of_own(root, name) else {
        return;
    };
    let staged = own_files()
        .get_mut(&place)
        .and_then(|state| state.staging.take());
    let Some(staged) = staged else {
        return;
    };
    let Ok(top) = hold(root) else {
        return;
    };
    let Ok(_pinned) = Pinned::into(&top) else {
        return;
    };
    remove_as_judged(Path::new(&staged.name), &|file| {
        holds(file, staged.id, &staged.content)
    });
    write_folder_through();
}

/// Removes a file of Lore's own from the folder `root`, if it is the one that
/// this program wrote or read last. One that is gone already is no trouble.
pub fn remove(root: &Path, name: &str) -> Result<(), Stopped> {
    remove_for(Platform::current(), root, name)
}

fn remove_for(platform: Platform, root: &Path, name: &str) -> Result<(), Stopped> {
    check_write_support(platform, WriteKind::MoveOrRemove)?;
    let remove = || {
        let kept = |kind| trouble(format!("Could not remove {name}: {kind}."), AGAIN);
        let failed = |e: io::Error| kept(e.kind());
        let place = place_of_own(root, name).map_err(failed)?;
        let _pinned = Pinned::into(&hold(root).map_err(failed)?).map_err(failed)?;
        let staged = own_files().get(&place).and_then(|s| s.staging.clone());
        if let Some(staged) = staged {
            remove_as_judged(Path::new(&staged.name), &|file| {
                holds(file, staged.id, &staged.content)
            });
        }
        let is_there = || Path::new(name).symlink_metadata().is_ok();
        if is_there() {
            compare_own(&place, name)?;
            let is_own = |file: &Path| {
                let own = own_files();
                own.get(&place)
                    .is_some_and(|state| holds(file, state.id, &state.content))
            };
            if remove_as_judged(Path::new(name), &is_own).is_some() {
                let cause = format!("{name} changed while Lore was writing.");
                return Err(trouble(cause, AGAIN));
            }
            if is_there() {
                return Err(kept(ErrorKind::PermissionDenied));
            }
        }
        own_files().remove(&place);
        write_folder_through();
        Ok(())
    };
    remove().map_err(nothing_written)
}

/// The names in `path`, which must stay inside `root`.
fn names_in<'a>(root: &Path, path: &'a Path) -> Result<Vec<&'a OsStr>, Trouble> {
    let mut names = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => names.push(name),
            Component::CurDir => {}
            _ => return Err(lies_outside(root, &slashed(path))),
        }
    }
    Ok(names)
}

fn lies_outside(root: &Path, shown: &str) -> Trouble {
    let root = folder_name(root, Path::new(""));
    trouble(format!("{shown} lies outside {root}."), "")
}

/// Goes from `root`, the current folder and held as `top`, into one folder
/// after the other and makes those that are missing. Each one is opened in the
/// one above it, and a link on the way is refused: no record of a command
/// promises to follow one to a new file. Returns where it stands then, and
/// that folder, held.
fn enter(
    root: &Path,
    top: Folder,
    names: &[&OsStr],
    shown: &str,
    made: &mut MadeFolders,
) -> Result<(PathBuf, Folder), Trouble> {
    enter_for(Platform::current(), root, top, names, shown, made)
}

#[cfg(test)]
type EnterHook = Box<dyn FnMut(&Path, &OsStr)>;

#[cfg(test)]
thread_local! {
    static BEFORE_ENTER: std::cell::RefCell<Option<EnterHook>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn run_enter_hook(parent: &Path, name: &OsStr) {
    BEFORE_ENTER.with(|cell| {
        if let Some(hook) = cell.borrow_mut().as_mut() {
            hook(parent, name);
        }
    });
}

fn enter_for(
    platform: Platform,
    root: &Path,
    top: Folder,
    names: &[&OsStr],
    shown: &str,
    made: &mut MadeFolders,
) -> Result<(PathBuf, Folder), Trouble> {
    let failed = |e: io::Error| could_not_write(shown, &e);
    let mut folder = top;
    for name in names {
        free_of_capitals(name, None, shown)?;
        #[cfg(test)]
        run_enter_hook(folder.path(), name);
        if platform == Platform::Unix {
            let new = match fs::create_dir(name) {
                Ok(()) => folder_id(Path::new(name)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => None,
                Err(e) if is_refused(&e) => return Err(cannot_be_written(root, folder.path())),
                Err(e) => return Err(failed(e)),
            };
            if new.is_some() {
                made.0.push((name.into(), new));
            }
        }
        let next = match folder.folder(Path::new(name)) {
            Ok(next) => next,
            Err(NotOpened::Unreadable(e))
                if platform != Platform::Unix && e.kind() == ErrorKind::NotFound =>
            {
                let at = folder.path().join(name);
                let inside = at.strip_prefix(root).unwrap_or(&at);
                return Err(trouble(
                    format!(
                        "{} does not exist, and Lore cannot create missing folders safely on \
                         this platform in 0.1.0.",
                        folder_name(root, inside)
                    ),
                    "Create the folder first, then run again.",
                ));
            }
            Err(NotOpened::Exchanged)
                if Path::new(name)
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_symlink()) =>
            {
                let at = folder.path().join(name);
                let leads = at.canonicalize().map_err(failed)?;
                if !leads.starts_with(root) {
                    return Err(lies_outside(root, shown));
                }
                let inside = at.strip_prefix(root).unwrap_or(&at);
                let cause = format!("{} is a link.", folder_name(root, inside));
                return Err(trouble(cause, "Name the folder that it leads to."));
            }
            Err(NotOpened::Unreadable(e)) => return Err(failed(e)),
            Err(_) => return Err(failed(ErrorKind::NotADirectory.into())),
        };
        go_into(&next).map_err(failed)?;
        folder = next;
    }
    Ok((folder.path().to_path_buf(), folder))
}

/// Opens the folder `path` as it is named now; from then on it counts, whatever
/// takes its path.
fn hold(path: &Path) -> io::Result<Folder> {
    let path = path.canonicalize()?;
    Folder::open(&path).map_err(not_held)
}

/// Opens the folder `inside` of the folder `root`, each part in the one above
/// it, and refuses a link on the way.
fn hold_below(root: &Path, inside: &Path) -> io::Result<Folder> {
    below(&hold(root)?, inside)
}

fn below(root: &Folder, inside: &Path) -> io::Result<Folder> {
    root.folder(inside).map_err(not_held)
}

fn not_held(error: NotOpened) -> io::Error {
    match error {
        NotOpened::Unreadable(e) => e,
        NotOpened::Exchanged => ErrorKind::NotADirectory.into(),
        NotOpened::NoFile => ErrorKind::NotFound.into(),
    }
}

/// Gives the file `name` of the open folder `from` the second name `to` in the
/// current folder. A link is not followed.
#[cfg(unix)]
fn link_from(from: &Folder, name: &OsStr, to: &OsStr) -> io::Result<()> {
    use rustix::fs::{linkat, AtFlags, CWD};
    Ok(linkat(from, name, CWD, to, AtFlags::empty())?)
}

#[cfg(not(unix))]
fn link_from(from: &Folder, name: &OsStr, to: &OsStr) -> io::Result<()> {
    fs::hard_link(from.path().join(name), to)
}

/// The identity of the folder `path`. A link is not followed.
fn folder_id(path: &Path) -> FileId {
    let is_folder = path.symlink_metadata().is_ok_and(|m| m.is_dir());
    is_folder.then(|| file_id(path)).flatten()
}

fn cannot_be_written(root: &Path, folder: &Path) -> Trouble {
    let inside = folder.strip_prefix(root).unwrap_or(folder);
    let folder = folder_name(root, inside);
    trouble(format!("{folder} cannot be written."), "")
}

/// Refuses a name that differs from one in the current folder only in
/// capitals or in how a letter such as ü is stored: on many disks the two are
/// one file.
/// The file `old` does not count, because it goes.
fn free_of_capitals(name: &OsStr, old: Option<&OsStr>, shown: &str) -> Result<(), Trouble> {
    match spelling_except(Path::new("."), name, old) {
        None => Ok(()),
        Some((other, differ)) => Err(trouble(
            format!("{shown}: {other} exists {differ}."),
            "Give another name.",
        )),
    }
}

/// The name in `folder` that many disks take for `name`, and how it differs.
pub fn other_spelling(folder: &Path, name: &OsStr) -> Option<(String, &'static str)> {
    spelling_except(folder, name, None)
}

/// [`other_spelling`], without looking at the file `old`.
pub(crate) fn spelling_except(
    folder: &Path,
    name: &OsStr,
    old: Option<&OsStr>,
) -> Option<(String, &'static str)> {
    let lower = name.to_string_lossy().to_lowercase();
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut others = entries.map(|entry| entry.file_name());
    let other = others.find(|other| {
        other != name
            && Some(&**other) != old
            && same_name(&other.to_string_lossy().to_lowercase(), &lower)
    })?;
    let other = other.to_string_lossy().into_owned();
    // Printed, the two forms of a letter look the same.
    let differ = if same_name(&other, &name.to_string_lossy()) {
        "in another spelling of the same letters"
    } else {
        "(capitals differ)"
    };
    Some((other, differ))
}

/// The exact path of a document, counted from the root of the collection.
fn tree_path(inside: &Path) -> TreePath {
    let names: Vec<_> = inside.iter().map(OsStr::as_encoded_bytes).collect();
    TreePath::from_bytes(names.join(&b'/'))
}

fn slashed(path: &Path) -> String {
    let mut out = String::new();
    for part in path.components() {
        match part {
            Component::Prefix(prefix) => out.push_str(&prefix.as_os_str().to_string_lossy()),
            Component::RootDir => out.push('/'),
            Component::CurDir => {
                if !out.is_empty() && !out.ends_with('/') {
                    out.push('/');
                }
                out.push('.');
            }
            Component::ParentDir => {
                if !out.is_empty() && !out.ends_with('/') {
                    out.push('/');
                }
                out.push_str("..");
            }
            Component::Normal(name) => {
                if !out.is_empty() && !out.ends_with('/') {
                    out.push('/');
                }
                out.push_str(&name.to_string_lossy());
            }
        }
    }
    out
}

/// A folder of the collection as the user reads it, as `guides/`. The root
/// goes by its own name.
fn folder_name(root: &Path, inside: &Path) -> String {
    if inside.as_os_str().is_empty() {
        let name = root.file_name().map(OsStr::to_string_lossy);
        format!("{}/", name.unwrap_or_default())
    } else {
        format!("{}/", slashed(inside))
    }
}

/// The current folder belongs to the whole program, so one holds it at a time.
static CURRENT_FOLDER: Mutex<()> = Mutex::new(());

/// The program stands in a folder, whatever happens to its path. Dropping this
/// goes back.
struct Pinned {
    back: PathBuf,
    _alone: MutexGuard<'static, ()>,
}

impl Pinned {
    /// Goes into the open folder itself, whatever has its path by now.
    fn into(folder: &Folder) -> io::Result<Pinned> {
        let alone = CURRENT_FOLDER.lock();
        let pinned = Pinned {
            back: env::current_dir()?,
            _alone: alone.unwrap_or_else(PoisonError::into_inner),
        };
        go_into(folder)?;
        Ok(pinned)
    }
}

/// Makes the open folder the current one.
#[cfg(unix)]
fn go_into(folder: &Folder) -> io::Result<()> {
    Ok(rustix::process::fchdir(folder)?)
}

/// Elsewhere Lore has no handle of a folder, and goes by its path.
#[cfg(not(unix))]
fn go_into(folder: &Folder) -> io::Result<()> {
    env::set_current_dir(folder.path())
}

impl Drop for Pinned {
    fn drop(&mut self) {
        let _ = env::set_current_dir(&self.back);
    }
}

/// A name that this run gave to a file. Dropping it removes the name only if
/// the file can still be read as `id` with the exact `content` that Lore wrote.
struct Created {
    path: PathBuf,
    id: FileId,
    content: Vec<u8>,
    is_kept: Cell<bool>,
    removal_name: Option<OsString>,
}

impl Created {
    fn at(path: &Path, content: &[u8]) -> Created {
        Created {
            path: path.to_path_buf(),
            id: file_id(path),
            content: content.to_vec(),
            is_kept: Cell::new(false),
            removal_name: None,
        }
    }

    fn set_content(&mut self, content: &[u8]) {
        self.content = content.to_vec();
    }

    /// Leaves the file where it is.
    fn keep(&self) -> PathBuf {
        self.is_kept.set(true);
        self.path.clone()
    }

    /// Removes the file if it still holds what Lore wrote, and says whether it
    /// is gone.
    fn discard(self) -> bool {
        if self.is_kept.get() {
            return false;
        }
        self.is_kept.set(true);
        remove_if_exact_with(
            &self.path,
            self.id,
            &self.content,
            self.removal_name.as_deref(),
        )
    }
}

impl Drop for Created {
    fn drop(&mut self) {
        if !self.is_kept.get() {
            remove_if_exact_with(
                &self.path,
                self.id,
                &self.content,
                self.removal_name.as_deref(),
            );
        }
    }
}

/// The folders that this run made, the inner ones last, each with its name in
/// the folder above it. Dropping this in the innermost one removes those that
/// are empty. It goes up from there, so that it finds them wherever they lie,
/// and never goes through a path that leads elsewhere by then.
struct MadeFolders(Vec<(OsString, FileId)>);

impl Drop for MadeFolders {
    fn drop(&mut self) {
        while let Some((name, id)) = self.0.pop() {
            let is_inside = file_id(Path::new(".")) == id;
            if is_inside && env::set_current_dir("..").is_err() {
                return;
            }
            if folder_id(Path::new(&name)) == id {
                let _ = fs::remove_dir(name);
            }
        }
    }
}

/// Calls `make` with one name after the other for a file that goes again, until
/// one is free. `make` must fail if the name exists.
fn with_free_name<T>(make: impl Fn(&OsStr) -> io::Result<T>) -> io::Result<(OsString, T)> {
    let mut n = 0;
    loop {
        let name = OsString::from(format!(".lore-{}-{n}.tmp", std::process::id()));
        match make(&name) {
            Ok(made) => return Ok((name, made)),
            // Another document of this run, or a run that was cut off.
            Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 100_000 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// The first temporary name in `folder` that nothing holds yet, from `from` on.
fn free_name_in(folder: &Path, from: usize) -> io::Result<(usize, OsString)> {
    let mut n = from;
    loop {
        let name = OsString::from(format!(".lore-{}-{n}.tmp", std::process::id()));
        match folder.join(&name).symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok((n, name)),
            Ok(_) if n < 100_000 => n += 1,
            Ok(_) => return Err(ErrorKind::AlreadyExists.into()),
            Err(e) => return Err(e),
        }
    }
}

/// The user that owns `file`, on macOS where clones check it.
fn owner_of(file: &File) -> io::Result<u32> {
    #[cfg(target_vendor = "apple")]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(file.metadata()?.uid())
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let _ = file;
        Ok(0)
    }
}

/// New content under a name of its own, beside its place.
struct Temporary {
    name: OsString,
    _created: Created,
    file: Option<File>,
    /// The open document that this is a copy of, and its rights as they were
    /// right before the copy.
    original: Option<(File, Changed)>,
}

/// What of a file other than its content a copy must carry: its rights, owner
/// and group, and its extended attributes, which on Linux hold its access
/// list. Compared by themselves, as a link or a rename that Lore makes
/// changes the time of the last change too.
type Changed = (u32, u32, u32, Vec<(Vec<u8>, Vec<u8>)>);

#[cfg(unix)]
fn changed_at(file: &File) -> io::Result<Changed> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    Ok((meta.mode(), meta.uid(), meta.gid(), attributes_of(file)?))
}

#[cfg(not(unix))]
fn changed_at(_: &File) -> io::Result<Changed> {
    Ok((0, 0, 0, Vec::new()))
}

/// The extended attributes of the open file, each with its value, by name.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
fn attributes_of(file: &File) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    use rustix::fs::{fgetxattr, flistxattr};
    use rustix::io::Errno;
    use std::os::unix::ffi::OsStrExt;
    let mut names = vec![0u8; 64 * 1024];
    let length = match flistxattr(file, &mut names[..]) {
        Ok(length) => length,
        Err(Errno::NOTSUP) => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut found = Vec::new();
    for name in names[..length].split(|byte| *byte == 0) {
        if name.is_empty() {
            continue;
        }
        let mut value = vec![0u8; 64 * 1024];
        let read = fgetxattr(file, OsStr::from_bytes(name), &mut value[..]);
        let length = match read {
            Ok(length) => length,
            // Gone in between: what is compared later shows it.
            Err(Errno::NODATA) => continue,
            Err(e) => return Err(e.into()),
        };
        value.truncate(length);
        found.push((name.to_vec(), value));
    }
    found.sort();
    Ok(found)
}

#[cfg(all(unix, not(any(target_os = "linux", target_vendor = "apple"))))]
fn attributes_of(_: &File) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    Ok(Vec::new())
}

fn give_permissions(file: &File, permissions: fs::Permissions) -> io::Result<()> {
    file.set_permissions(permissions)
}

#[cfg(unix)]
fn narrow_private(file: &File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    give_permissions(file, fs::Permissions::from_mode(0o600))?;
    #[cfg(target_os = "linux")]
    {
        without_access_list(file)?;
        give_permissions(file, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn narrow_private(_: &File) -> io::Result<()> {
    Ok(())
}

/// Gives `file` the group `gid`, if it has another one.
#[cfg(unix)]
fn same_group_gid(file: &File, gid: u32) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if file.metadata()?.gid() == gid {
        return Ok(());
    }
    let group = rustix::fs::Gid::from_raw(gid);
    Ok(rustix::fs::fchown(file, None, Some(group))?)
}

#[cfg(not(unix))]
fn same_group_gid(_: &File, _: u32) -> io::Result<()> {
    Ok(())
}

/// Gives the new file `file` the group of `like`, if it has another one.
#[cfg(unix)]
fn same_group(file: &File, like: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    same_group_gid(file, like.gid())
}

#[cfg(not(unix))]
fn same_group(_: &File, _: &fs::Metadata) -> io::Result<()> {
    Ok(())
}

impl Temporary {
    fn open(&self) -> io::Result<&File> {
        self.file.as_ref().ok_or_else(|| ErrorKind::Other.into())
    }

    /// Closes the open write handle on non-Unix systems so Windows can remove
    /// the temporary name after creating a new document. On Unix the handle
    /// stays open so the inode cannot be reused while cleanup holds the name.
    fn close(&mut self) {
        #[cfg(not(unix))]
        {
            self.file = None;
        }
    }

    /// Makes the file in the current folder, which is `folder`.
    fn new(folder: &Path, is_private: bool) -> io::Result<Temporary> {
        #[cfg(not(unix))]
        if is_private {
            return Err(ErrorKind::Unsupported.into());
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if is_private {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        }
        let (name, file) = with_free_name(|name| options.open(name))?;
        let _created = Created::at(&folder.join(&name), b"");
        Ok(Temporary {
            file: Some(file),
            name,
            _created,
            original: None,
        })
    }

    /// A new file for the content of `source`, the open document, in the
    /// current folder, which is `folder`. `own` is a file of this run. `None`
    /// if the access list or other attributes of the document could not come
    /// along: then nothing may be replaced.
    ///
    /// On macOS the new file is a clone of the document, which brings its
    /// access list and its other attributes along. It is made under a free
    /// name and then opened without following a link, so it counts only if it
    /// is a regular file with this one name, of the owner of `own`. A disk
    /// that cannot clone cannot carry an access list either. On Linux the file
    /// is new and gets the rights of the document later, through the open
    /// file; a document with an access list or attributes of its user is
    /// refused there, as they would be lost.
    ///
    /// The moment is taken before the copy, so that a change of the rights of
    /// the document meanwhile shows later, in `is_original_as_copied`.
    fn copy_of(
        folder: &Path,
        source: File,
        source_content: &[u8],
        owner: u32,
        clone: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<Option<Temporary>> {
        let changed = changed_at(&source)?;
        #[cfg(target_vendor = "apple")]
        {
            use rustix::fs::{fclonefileat, openat, CloneFlags, Mode, OFlags, CWD};
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            // `CLONE_ACL`, from macOS 13 on: without it the access list stays
            // behind.
            let with_access_list = CloneFlags::from_bits_retain(0x0004);
            let cloned = with_free_name(|name| {
                clone()?;
                let flags = CloneFlags::NOOWNERCOPY | with_access_list;
                Ok(fclonefileat(&source, CWD, name, flags)?)
            });
            let (name, ()) = match cloned {
                Ok(cloned) => cloned,
                Err(e)
                    if matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::CrossesDevices) =>
                {
                    return Ok(None)
                }
                Err(e) => return Err(e),
            };
            // Counted from the folder itself, as everything here.
            let _created = Created::at(&folder.join(&name), source_content);
            let flags = OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let file = File::from(openat(CWD, &name, flags, Mode::empty())?);
            let meta = file.metadata()?;
            let is_clone = meta.is_file()
                && meta.nlink() == 1
                && meta.uid() == owner
                && id_of(&meta) == _created.id;
            if !is_clone {
                return Err(ErrorKind::AlreadyExists.into());
            }
            give_permissions(&file, fs::Permissions::from_mode(0o600))?;
            Ok(Some(Temporary {
                file: Some(file),
                name,
                _created,
                original: Some((source, changed)),
            }))
        }
        #[cfg(not(target_vendor = "apple"))]
        {
            let _ = (owner, source_content);
            clone()?;
            if has_own_attributes(&source)? {
                return Ok(None);
            }
            let mut new = Temporary::new(folder, true)?;
            // The document has no access list, so its new file has none
            // either, also if its folder hands one to every new file.
            without_access_list(new.open()?)?;
            new.original = Some((source, changed));
            Ok(Some(new))
        }
    }

    /// Whether the rights, the access list and the attributes of the document
    /// are still those that the copy was made with. A copy made otherwise has
    /// nothing to compare.
    fn is_original_as_copied(&self) -> bool {
        self.original
            .as_ref()
            .is_none_or(|(file, then)| changed_at(file).is_ok_and(|now| now == *then))
    }

    /// Whether the name of the file still leads to it.
    fn is_at_its_name(&self) -> Option<()> {
        let at_name = Path::new(&self.name).symlink_metadata().ok()?;
        let opened = self.file.as_ref()?.metadata().ok()?;
        let is_same = at_name.is_file() && id_of(&at_name) == id_of(&opened);
        is_same.then_some(())
    }

    fn fill(&mut self, content: &[u8]) -> io::Result<()> {
        let mut file = self.open()?;
        file.set_len(0)?;
        file.write_all(content)?;
        write_through(file)?;
        self._created.set_content(content);
        Ok(())
    }

    /// Whether the file, which has the access list of a document by now, may be
    /// moved and removed. A second name that cannot go again shows it. A disk
    /// without hard links has none, and there the answer is yes.
    ///
    /// On failure, keeps both names so nothing is ever written over an inode
    /// shared with a copy, and returns their names in this folder.
    fn can_go(&self) -> Result<(), Vec<OsString>> {
        let Ok((second, ())) = with_free_name(|second| fs::hard_link(&self.name, second)) else {
            return Ok(());
        };
        if remove_trial_link(Path::new(&second), self._created.id) {
            return Ok(());
        }
        self._created.keep();
        Err(vec![self.name.clone(), second])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A folder for one test, removed at its end.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let time = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
            let name = format!("lore-write-{}-{time}-{n}", std::process::id());
            let folder = env::temp_dir().join(name);
            fs::create_dir(&folder).unwrap(); // fails if the folder exists
            Scratch(folder.canonicalize().unwrap())
        }

        /// A folder `affairs` with these documents, each holding `old`.
        fn with(names: &[&str]) -> Scratch {
            let scratch = Scratch::new();
            for name in names {
                scratch.put(name, "old");
            }
            scratch
        }

        fn root(&self) -> PathBuf {
            self.0.join("affairs")
        }

        fn put(&self, name: &str, text: &str) {
            let path = self.root().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn text(&self, name: &str) -> String {
            fs::read_to_string(self.root().join(name)).unwrap()
        }

        /// All files under the root with their texts, hidden ones too.
        fn files(&self) -> Vec<String> {
            fn collect(root: &Path, folder: &Path, found: &mut Vec<String>) {
                for entry in fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    if path.symlink_metadata().unwrap().is_dir() {
                        collect(root, &path, found);
                    } else {
                        let name = slashed(path.strip_prefix(root).unwrap());
                        found.push(format!("{name}={}", fs::read_to_string(&path).unwrap()));
                    }
                }
            }
            let mut found = Vec::new();
            collect(&self.root(), &self.root(), &mut found);
            found.sort();
            found
        }

        /// The name that Lore gave to a file of its own in the root.
        fn hidden(&self) -> Option<String> {
            fs::read_dir(self.root())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .find(|name| name.starts_with(".lore-"))
        }

        /// Gives each of these documents the content `new`.
        fn changes(&self, names: &[&str]) -> Vec<Replacement> {
            let change = |name: &&str| Replacement {
                seen: look(&self.root(), &self.root().join(name)).unwrap(),
                content: b"new".to_vec(),
            };
            names.iter().map(change).collect()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn create_with(
        root: &Path,
        path: &Path,
        content: &[u8],
        before: Before,
    ) -> Result<(), Trouble> {
        put_with(root, path, Source::Text(content), None, before).map(|_| ())
    }

    /// Does `run` right before `step` of the document `name`.
    fn at<'a>(
        step: Step,
        name: &'a str,
        run: impl Fn() -> io::Result<()> + 'a,
    ) -> impl Fn(Step, &str) -> io::Result<()> + 'a {
        move |now, of| {
            if now == step && of == name {
                run()
            } else {
                Ok(())
            }
        }
    }

    /// Many disks refuse such names, so this one looks at the path alone.
    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf_8_keeps_its_exact_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let of = |bytes: &[u8]| tree_path(Path::new(OsStr::from_bytes(bytes)));
        assert_eq!(of(b"bills/a\xff.md").as_bytes(), b"bills/a\xff.md");
        assert_ne!(of(b"bills/a\xff.md"), of(b"bills/a\xfe.md"));
        assert_eq!(of(b"bills/a\xff.md").display(), "bills/a\\xff.md");
        assert_eq!(of("bills/ä.md".as_bytes()), TreePath::from("bills/ä.md"));
    }

    /// Shows only a file that is put there before the guard checks the identity.
    /// One that comes between this check and the removal would be removed.
    #[cfg(unix)]
    #[test]
    fn a_file_put_in_the_place_of_the_old_document_is_not_removed() {
        let scratch = Scratch::with(&["a.md"]);
        let changes = scratch.changes(&["a.md"]);
        let put = std::cell::RefCell::new(String::new());
        let steps = at(Step::Remove, "a.md", || {
            // The old document has the name of the temporary file now.
            let name = scratch.hidden().expect("the old document");
            save(&scratch, &name, "mine", true)?;
            *put.borrow_mut() = name;
            Ok(())
        });
        replace_with(&changes, &steps).unwrap();
        let name = put.borrow();
        assert_eq!(scratch.files(), [&*format!("{name}=mine"), "a.md=new"]);
    }

    /// Somebody puts a link in place of the new file while it is filled. The
    /// file behind the link keeps its text, and the document its old one.
    #[cfg(unix)]
    #[test]
    fn a_link_put_in_place_of_the_new_file_changes_nothing_behind_it() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::with(&["a.md"]);
        let elsewhere = scratch.0.join("elsewhere.md");
        fs::write(&elsewhere, "precious").unwrap();
        let changes = scratch.changes(&["a.md"]);
        let steps = at(Step::Fill, "a.md", || {
            let own = fs::read_dir(scratch.root())?
                .flatten()
                .map(|entry| entry.path());
            for path in own.filter(|path| path.to_string_lossy().contains(".lore-")) {
                fs::remove_file(&path)?;
                symlink(&elsewhere, &path)?;
            }
            Ok(())
        });
        let stopped = replace_with(&changes, &steps).unwrap_err();
        assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "precious");
        assert_eq!(scratch.text("a.md"), "old");
        assert_eq!(
            stopped.message(),
            "a.md changed while Lore was writing. Nothing written. \
             Run the same command again to finish."
        );
    }

    #[cfg(unix)]
    #[test]
    fn documents_are_replaced_and_nothing_else_is_left() {
        let scratch = Scratch::with(&["a.md", "bills/b.md", "c.md"]);
        replace(&scratch.changes(&["a.md", "bills/b.md"])).unwrap();
        assert_eq!(scratch.files(), ["a.md=new", "bills/b.md=new", "c.md=old"]);
    }

    #[cfg(unix)]
    #[test]
    fn no_file_with_a_name_like_those_of_lore_is_lost() {
        let scratch = Scratch::with(&["a.md"]);
        let pid = std::process::id();
        // Files that lie where this run would like to put its own.
        let names = ["0.tmp", "0.try", "1.try", "2.tmp", "2.try"];
        let names = names.map(|end| format!(".lore-{pid}-{end}"));
        for name in &names {
            scratch.put(name, "mine");
        }
        replace(&scratch.changes(&["a.md"])).unwrap();
        for name in &names {
            assert_eq!(scratch.text(name), "mine", "{name}");
        }
        assert_eq!(scratch.text("a.md"), "new");
        let count = scratch.files().len();
        assert_eq!(count, 1 + names.len(), "{:?}", scratch.files());
    }

    #[cfg(unix)]
    #[test]
    fn permissions_are_kept() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::with(&["a.md", "b.md"]);
        for (name, mode) in [("a.md", 0o640), ("b.md", 0o755)] {
            let path = scratch.root().join(name);
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            replace(&scratch.changes(&[name])).unwrap();
            assert_eq!(scratch.text(name), "new");
            let now = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(now & 0o777, mode, "{name}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_access_list_and_other_attributes_are_kept() {
        use std::process::Command;
        let scratch = Scratch::with(&["a.md"]);
        let run = |program: &str, args: &[&str]| {
            let mut command = Command::new(program);
            let done = command.args(args).arg(scratch.root().join("a.md")).output();
            let done = done.unwrap();
            assert!(done.status.success(), "{done:?}");
            String::from_utf8(done.stdout).unwrap()
        };
        run("/bin/chmod", &["+a", "group:staff deny execute"]);
        run("/usr/bin/xattr", &["-w", "org.example.colour", "green"]);
        replace(&scratch.changes(&["a.md"])).unwrap();
        assert_eq!(scratch.files(), ["a.md=new"]);
        let shown = run("/bin/ls", &["-le"]);
        assert!(shown.contains("group:staff deny execute"), "{shown}");
        let colour = run("/usr/bin/xattr", &["-p", "org.example.colour"]);
        assert_eq!(colour, "green\n");
        // A document that nobody may remove cannot be replaced either.
        run("/bin/chmod", &["+a", "group:everyone deny delete"]);
        let changes = scratch.changes(&["a.md"]);
        fs::write(scratch.root().join("b.md"), "old").unwrap();
        let stopped = replace(&[&scratch.changes(&["b.md"])[..], &changes].concat());
        let files = scratch.files();
        run("/bin/chmod", &["-N"]);
        // The copy carries the same list. Nothing is copied over it by its
        // name to make it go: it stays, and the message names it.
        let copy = scratch.hidden().expect("the copy of a.md");
        let unlocked = Command::new("/bin/chmod")
            .arg("-N")
            .arg(scratch.root().join(&copy))
            .status();
        assert!(unlocked.unwrap().success());
        assert_eq!(
            stopped.unwrap_err().message(),
            format!(
                "a.md has an access list that forbids to replace it. Its copy {copy} has \
                 the same list and stays. Nothing written. Change that list, remove the \
                 copy, or leave the document out."
            )
        );
        assert_eq!(files, [&*format!("{copy}=new"), "a.md=new", "b.md=old"]);
    }

    /// A disk that cannot copy the access list of a document, and with it its
    /// other attributes, is refused before anything is replaced.
    #[cfg(target_vendor = "apple")]
    #[test]
    fn a_document_whose_access_list_cannot_come_along_is_refused() {
        use std::process::Command;
        let scratch = Scratch::with(&["a.md"]);
        let listed = Command::new("/bin/chmod")
            .args(["+a", "group:staff deny execute"])
            .arg(scratch.root().join("a.md"))
            .status();
        assert!(listed.unwrap().success());
        let no_clone = at(Step::Clone, "a.md", || Err(ErrorKind::Unsupported.into()));
        let stopped = replace_with(&scratch.changes(&["a.md"]), &no_clone).unwrap_err();
        assert_eq!(
            stopped.message(),
            "Lore cannot carry the access list and the other attributes of a.md over \
             to a new file here, so they would be lost. Nothing written. Keep the \
             collection on another disk, or change the document by hand."
        );
        assert_eq!(scratch.files(), ["a.md=old"]);
    }

    /// On Linux a new file has neither the access list nor the attributes of
    /// the user, so a document with one of them is refused before anything is
    /// replaced. A disk without such attributes leaves nothing to test.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_document_whose_access_list_cannot_come_along_is_refused() {
        let scratch = Scratch::with(&["a.md"]);
        let file = File::open(scratch.root().join("a.md")).unwrap();
        let flags = rustix::fs::XattrFlags::empty();
        if rustix::fs::fsetxattr(&file, "user.colour", b"green", flags).is_err() {
            return;
        }
        let stopped = replace(&scratch.changes(&["a.md"])).unwrap_err();
        assert_eq!(
            stopped.message(),
            "Lore cannot carry the access list and the other attributes of a.md over \
             to a new file here, so they would be lost. Nothing written. Keep the \
             collection on another disk, or change the document by hand."
        );
        assert_eq!(scratch.files(), ["a.md=old"]);
    }

    /// An access list as Linux keeps it: the owner, one named user, the group,
    /// the mask and all others. The named user is `user`.
    #[cfg(target_os = "linux")]
    fn linux_access_list(user: u32) -> Vec<u8> {
        const ALL: u32 = u32::MAX;
        let mut list = 2u32.to_le_bytes().to_vec();
        for (tag, rights, id) in [
            (0x01u16, 6u16, ALL),
            (0x02, 6, user),
            (0x04, 4, ALL),
            (0x10, 6, ALL),
            (0x20, 4, ALL),
        ] {
            list.extend(tag.to_le_bytes());
            list.extend(rights.to_le_bytes());
            list.extend(id.to_le_bytes());
        }
        list
    }

    #[cfg(target_os = "linux")]
    fn give_access_list(path: &Path) -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let file = File::open(path)?;
        let list = linux_access_list(file.metadata()?.uid());
        let flags = rustix::fs::XattrFlags::empty();
        Ok(rustix::fs::fsetxattr(
            &file,
            "system.posix_acl_access",
            &list,
            flags,
        )?)
    }

    #[cfg(target_os = "linux")]
    fn has_access_list(path: &Path) -> bool {
        let mut list = [0u8; 1024];
        File::open(path).is_ok_and(|file| {
            rustix::fs::fgetxattr(&file, "system.posix_acl_access", &mut list[..]).is_ok()
        })
    }

    /// The copy carries the access list of the document as it was. A list
    /// given to the document after the copy would be lost, so the document
    /// stays as it is. A disk without access lists leaves nothing to test.
    /// Only on Linux: macOS shows an access list in no attribute that Lore can
    /// read, which is a named limit.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_access_list_given_after_the_copy_keeps_the_document() {
        let scratch = Scratch::with(&["a.md"]);
        let probe = scratch.0.join("probe");
        fs::write(&probe, "").unwrap();
        if give_access_list(&probe).is_err() {
            eprintln!("skipped: this disk keeps no access lists");
            return;
        }
        let path = scratch.root().join("a.md");
        let listed = at(Step::CompareAgain, "a.md", || give_access_list(&path));
        let stopped = replace_with(&scratch.changes(&["a.md"]), &listed).unwrap_err();
        assert_eq!(
            stopped.message(),
            "The rights or the access list of a.md changed while Lore was writing. \
             Nothing written. Run the same command again to finish."
        );
        assert_eq!(scratch.files(), ["a.md=old"]);
        assert!(has_access_list(&path));
    }

    /// On Linux a folder may have a default access list, which each new file
    /// in it takes. The rights given to the new file would make its entries
    /// count, so a document without a list must come out without one.
    #[cfg_attr(
        not(target_os = "linux"),
        ignore = "only Linux hands the default access list of a folder to a new file"
    )]
    #[test]
    fn the_default_access_list_of_the_folder_does_not_come_along() {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            let scratch = Scratch::with(&["a.md"]);
            let folder = File::open(scratch.root()).unwrap();
            let list = linux_access_list(folder.metadata().unwrap().uid());
            let flags = rustix::fs::XattrFlags::empty();
            let given = rustix::fs::fsetxattr(&folder, "system.posix_acl_default", &list, flags);
            if given.is_err() {
                eprintln!("skipped: this disk keeps no access lists");
                return;
            }
            assert!(!has_access_list(&scratch.root().join("a.md")));
            replace(&scratch.changes(&["a.md"])).unwrap();
            assert_eq!(scratch.files(), ["a.md=new"]);
            assert!(!has_access_list(&scratch.root().join("a.md")));
        }
    }

    #[cfg(unix)]
    #[test]
    fn one_file_or_folder_without_the_right_to_write_stops_all() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::with(&["a.md", "bills/b.md"]);
        for (path, locked, open, message) in [
            (
                "bills/b.md",
                0o444,
                0o644,
                "bills/b.md is read-only. Nothing written. Make it writable or leave it out.",
            ),
            (
                "bills",
                0o555,
                0o755,
                "bills/ cannot be written. Nothing written.",
            ),
        ] {
            let path = scratch.root().join(path);
            let changes = scratch.changes(&["a.md", "bills/b.md"]);
            fs::set_permissions(&path, fs::Permissions::from_mode(locked)).unwrap();
            let stopped = replace(&changes);
            fs::set_permissions(&path, fs::Permissions::from_mode(open)).unwrap();
            let stopped = stopped.unwrap_err();
            assert_eq!(stopped.message(), message);
            assert_eq!(stopped.left, ["a.md", "bills/b.md"]);
            assert_eq!(scratch.files(), ["a.md=old", "bills/b.md=old"]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_full_disk_leaves_every_document_whole() {
        let scratch = Scratch::with(&["a.md", "b.md"]);
        let changes = scratch.changes(&["a.md", "b.md"]);
        let full = at(Step::Fill, "b.md", || Err(ErrorKind::StorageFull.into()));
        let stopped = replace_with(&changes, &full).unwrap_err();
        assert_eq!(
            stopped.message(),
            "Could not write b.md: no space left. Nothing written. \
             Free space, then run the same command again."
        );
        assert_eq!(scratch.files(), ["a.md=old", "b.md=old"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_document_that_changed_before_the_first_write_stops_all() {
        for text in [Some("mine"), None] {
            let scratch = Scratch::with(&["a.md", "b.md"]);
            let changes = scratch.changes(&["a.md", "b.md"]);
            let edit = at(Step::Compare, "a.md", || match text {
                Some(text) => fs::write(scratch.root().join("b.md"), text),
                None => fs::remove_file(scratch.root().join("b.md")),
            });
            let stopped = replace_with(&changes, &edit).unwrap_err();
            assert_eq!(
                stopped.message(),
                "b.md changed while Lore was writing. Nothing written. \
                 Run the same command again to finish."
            );
            assert_eq!(scratch.text("a.md"), "old");
            assert_eq!(scratch.files().len(), 1 + usize::from(text.is_some()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_change_in_the_middle_stops_there_and_the_same_call_finishes() {
        let names = ["a.md", "b.md", "c.md"];
        let scratch = Scratch::with(&names);
        let changes = scratch.changes(&names);
        let edit = at(Step::CompareAgain, "a.md", || {
            fs::write(scratch.root().join("b.md"), "mine")
        });
        let stopped = replace_with(&changes, &edit).unwrap_err();
        assert_eq!(
            stopped.message(),
            "b.md changed while Lore was writing. Done: 1 of 3 files. \
             Run the same command again to finish."
        );
        assert_eq!(stopped.done, ["a.md"]);
        assert_eq!(stopped.left, ["b.md", "c.md"]);
        assert_eq!(scratch.files(), ["a.md=new", "b.md=mine", "c.md=old"]);
        replace(&scratch.changes(&names)).unwrap();
        assert_eq!(scratch.files(), ["a.md=new", "b.md=new", "c.md=new"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_stop_at_any_step_leaves_the_old_or_the_new_document() {
        let names = ["a.md", "b.md"];
        let scratch = Scratch::with(&names);
        let root = scratch.root();
        // What the disk holds before each step is what a stop there leaves.
        let stops = std::cell::RefCell::new(Vec::new());
        let stop = |step: Step, of: &str| {
            let n = stops.borrow().len();
            let copy = scratch.0.join(format!("stop-{n}/affairs"));
            fs::create_dir_all(&copy)?;
            for entry in fs::read_dir(&root)? {
                let path = entry?.path();
                fs::copy(&path, copy.join(path.file_name().unwrap()))?;
            }
            stops.borrow_mut().push((format!("{step:?} {of}"), copy));
            Ok(())
        };
        replace_with(&scratch.changes(&names), &stop).unwrap();
        let stops = stops.into_inner();
        assert!(stops.len() >= 10, "{stops:?}");
        for (at, copy) in stops {
            for name in names {
                let text = fs::read_to_string(copy.join(name)).unwrap_or_default();
                assert!(text == "old" || text == "new", "{at}: {name} is {text:?}");
            }
            // The same call again finishes.
            let change = |name| Replacement {
                seen: look(&copy, &copy.join(name)).unwrap(),
                content: b"new".to_vec(),
            };
            replace(&names.map(change)).unwrap();
            for name in names {
                assert_eq!(fs::read_to_string(copy.join(name)).unwrap(), "new");
            }
        }
    }

    /// Saves `text` as the document `name`, as an editor does: into the file, or
    /// as a new file in its place.
    #[cfg(unix)]
    fn save(scratch: &Scratch, name: &str, text: &str, in_a_new_file: bool) -> io::Result<()> {
        let place = scratch.root().join(name);
        if !in_a_new_file {
            return fs::write(place, text);
        }
        let draft = scratch.0.join("draft");
        fs::write(&draft, text)?;
        fs::rename(draft, place)
    }

    #[cfg(unix)]
    #[test]
    fn a_text_saved_before_the_exchange_stays_where_it_is() {
        for step in [Step::CompareAgain, Step::Exchange] {
            for in_a_new_file in [true, false] {
                let scratch = Scratch::with(&["a.md", "b.md"]);
                let save = at(step, "a.md", || {
                    save(&scratch, "a.md", "mine", in_a_new_file)
                });
                let changes = scratch.changes(&["a.md", "b.md"]);
                let stopped = replace_with(&changes, &save).unwrap_err();
                assert_eq!(
                    stopped.message(),
                    "a.md changed while Lore was writing. Nothing written. \
                     Run the same command again to finish.",
                    "{step:?} {in_a_new_file}"
                );
                assert_eq!(scratch.files(), ["a.md=mine", "b.md=old"]);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_document_removed_before_the_exchange_stays_away() {
        let scratch = Scratch::with(&["a.md"]);
        let remove = at(Step::Exchange, "a.md", || {
            fs::remove_file(scratch.root().join("a.md"))
        });
        let stopped = replace_with(&scratch.changes(&["a.md"]), &remove).unwrap_err();
        assert!(stopped.message().starts_with("a.md changed while Lore"));
        assert_eq!(scratch.files(), [""; 0]);
    }

    /// Saves `first` before the exchange, so that it has to go back, and does
    /// `then` right before that.
    #[cfg(unix)]
    fn while_it_goes_back(
        scratch: &Scratch,
        name: &str,
        then: impl Fn() -> io::Result<()>,
    ) -> Stopped {
        let steps = |step: Step, of: &str| match step {
            Step::Exchange if of == name => save(scratch, name, "first", true),
            Step::PutBack => then(),
            _ => Ok(()),
        };
        replace_with(&scratch.changes(&[name]), &steps).unwrap_err()
    }

    #[cfg(unix)]
    #[test]
    fn two_texts_saved_around_the_exchange_are_both_kept() {
        for in_a_new_file in [true, false] {
            let scratch = Scratch::with(&["bills/a.md"]);
            let name = "bills/a.md";
            for (second, aside) in [("second", ".lore-aside"), ("third", ".lore-aside-2")] {
                let then = || save(&scratch, name, second, in_a_new_file);
                let stopped = while_it_goes_back(&scratch, name, then);
                assert_eq!(
                    stopped.message(),
                    format!(
                        "{name} was saved while Lore wrote. Both are kept: {name} and \
                         {name}{aside}. Nothing written. Compare them and keep what you need."
                    )
                );
                assert_eq!(scratch.text(name), second);
                assert_eq!(scratch.text(&format!("{name}{aside}")), "first");
            }
            assert_eq!(scratch.files().len(), 3, "{:?}", scratch.files());
        }
    }

    /// The old document and `mine` are both there, and Lore names both.
    #[cfg(unix)]
    fn both_are_kept(scratch: &Scratch, steps: Before, case: &str) {
        let stopped = replace_with(&scratch.changes(&["a.md"]), steps).expect_err(case);
        assert_eq!(
            stopped.message(),
            "a.md was saved while Lore wrote. Both are kept: a.md and a.md.lore-aside. \
             Nothing written. Compare them and keep what you need.",
            "{case}"
        );
        let files = scratch.files();
        assert_eq!(files, ["a.md.lore-aside=old", "a.md=mine"], "{case}");
    }

    #[cfg(unix)]
    #[test]
    fn a_document_saved_after_the_exchange_is_kept_with_the_old_one() {
        for in_a_new_file in [true, false] {
            let scratch = Scratch::with(&["a.md"]);
            let steps = at(Step::Look, "a.md", || {
                save(&scratch, "a.md", "mine", in_a_new_file)
            });
            both_are_kept(&scratch, &steps, &format!("new file: {in_a_new_file}"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_new_text_replaced_before_the_exchange_does_not_end_as_done() {
        for step in [Step::Compare, Step::CompareAgain, Step::Exchange] {
            for in_a_new_file in [true, false] {
                let scratch = Scratch::with(&["a.md"]);
                let steps = at(step, "a.md", || {
                    let name = scratch.hidden().expect("the new text");
                    save(&scratch, &name, "mine", in_a_new_file)
                });
                let case = format!("{step:?}, new file: {in_a_new_file}");
                both_are_kept(&scratch, &steps, &case);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_document_removed_after_the_exchange_gets_its_old_text_back() {
        let scratch = Scratch::with(&["a.md"]);
        let steps = at(Step::Look, "a.md", || {
            fs::remove_file(scratch.root().join("a.md"))
        });
        let stopped = replace_with(&scratch.changes(&["a.md"]), &steps).unwrap_err();
        assert_eq!(
            stopped.message(),
            "a.md changed while Lore was writing. Nothing written. \
             Run the same command again to finish."
        );
        assert_eq!(scratch.files(), ["a.md=old"]);
    }

    /// Lore must not name a second file that is not there.
    #[cfg(unix)]
    #[test]
    fn an_old_document_that_somebody_removed_is_not_called_kept() {
        let scratch = Scratch::with(&["a.md"]);
        let steps = at(Step::Look, "a.md", || {
            let name = scratch.hidden().expect("the old document");
            fs::remove_file(scratch.root().join(name))
        });
        let stopped = replace_with(&scratch.changes(&["a.md"]), &steps).unwrap_err();
        assert_eq!(stopped.cause, "a.md changed while Lore was writing.");
        assert_eq!(stopped.done, ["a.md"]);
        assert_eq!(scratch.files(), ["a.md=new"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_text_goes_back_also_if_the_new_document_is_gone() {
        let scratch = Scratch::with(&["a.md"]);
        let then = || fs::remove_file(scratch.root().join("a.md"));
        let stopped = while_it_goes_back(&scratch, "a.md", then);
        assert!(stopped.message().starts_with("a.md changed while Lore"));
        assert_eq!(scratch.files(), ["a.md=first"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_text_that_cannot_go_back_is_kept_beside_the_new_document() {
        let scratch = Scratch::with(&["a.md"]);
        let then = || Err(ErrorKind::PermissionDenied.into());
        let stopped = while_it_goes_back(&scratch, "a.md", then);
        assert_eq!(stopped.done, ["a.md"]);
        assert!(stopped
            .message()
            .contains("Both are kept: a.md and a.md.lore-aside."));
        assert_eq!(scratch.files(), ["a.md.lore-aside=first", "a.md=new"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_disk_that_cannot_exchange_is_refused_before_the_first_write() {
        for kind in [ErrorKind::Unsupported, ErrorKind::InvalidInput] {
            let scratch = Scratch::with(&["a.md", "b.md"]);
            let cannot = at(Step::Try, "b.md", || Err(kind.into()));
            let changes = scratch.changes(&["a.md", "b.md"]);
            let stopped = replace_with(&changes, &cannot).unwrap_err();
            assert_eq!(
                stopped.message(),
                "The disk of b.md cannot exchange two files in one step. A text that another \
                 program saves meanwhile could be lost there. Nothing written. Keep the \
                 collection on another disk, or change the document by hand."
            );
            assert_eq!(scratch.files(), ["a.md=old", "b.md=old"]);
        }
    }

    /// In each round another program saves one text while Lore replaces the
    /// document, every time a little later. Whatever Lore says, it is there.
    #[cfg(unix)]
    #[test]
    fn a_text_saved_at_any_moment_is_there_afterwards() {
        const ROUNDS: u32 = 200;
        let scratch = Scratch::with(&["a.md"]);
        let begun = std::time::Instant::now();
        replace(&scratch.changes(&["a.md"])).unwrap();
        let whole_run = begun.elapsed();
        let (mut written, mut stopped) = (0, 0);
        for n in 0..ROUNDS {
            scratch.put("a.md", "old");
            let changes = scratch.changes(&["a.md"]);
            let done = std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(whole_run * n / ROUNDS);
                    save(&scratch, "a.md", "mine", true).unwrap();
                });
                replace(&changes)
            });
            match done {
                Ok(()) => written += 1,
                Err(_) => stopped += 1,
            }
            let files = scratch.files();
            let is_there = files.iter().any(|file| file.ends_with("=mine"));
            assert!(is_there, "round {n}: {files:?}, {done:?}");
        }
        assert!(stopped > 0, "{written} written, no text came in between");
    }

    #[cfg(unix)]
    #[test]
    fn a_document_that_cannot_be_put_in_place_keeps_its_old_text() {
        let scratch = Scratch::with(&["a.md"]);
        let fails = at(
            Step::Exchange,
            "a.md",
            || Err(ErrorKind::StorageFull.into()),
        );
        let stopped = replace_with(&scratch.changes(&["a.md"]), &fails).unwrap_err();
        assert!(stopped.message().contains("Nothing written."));
        assert_eq!(scratch.files(), ["a.md=old"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_exchanged_for_a_link_stops_the_run() {
        use std::os::unix::fs::symlink;
        // Before the run goes into the folder again, and after that.
        for of in ["a.md", "bills/b.md"] {
            let scratch = Scratch::with(&["a.md", "bills/b.md"]);
            let changes = scratch.changes(&["a.md", "bills/b.md"]);
            let (bills, away) = (scratch.root().join("bills"), scratch.0.join("away"));
            let other = scratch.0.join("other");
            fs::create_dir(&other).unwrap();
            fs::write(other.join("b.md"), "old").unwrap();
            let exchange = at(Step::CompareAgain, of, || {
                fs::rename(&bills, &away)?;
                symlink(&other, &bills)
            });
            let stopped = replace_with(&changes, &exchange).unwrap_err();
            assert_eq!(
                stopped.message(),
                "bills/ is now a link that leads elsewhere. Stopped. Done: 1 of 2 files."
            );
            assert_eq!(stopped.done, ["a.md"]);
            // Nothing is ever written through the link, or outside.
            assert_eq!(fs::read_dir(&other).unwrap().count(), 1);
            assert_eq!(fs::read_to_string(other.join("b.md")).unwrap(), "old");
            assert_eq!(fs::read_to_string(away.join("b.md")).unwrap(), "old");
            if of == "bills/b.md" {
                assert_eq!(fs::read_dir(&away).unwrap().count(), 1, "a file is left");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_may_lead_inside_the_collection_only() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::with(&["bills/a.md"]);
        let root = scratch.root();
        fs::write(scratch.0.join("out.md"), "old").unwrap();
        fs::create_dir(scratch.0.join("out")).unwrap();
        fs::write(scratch.0.join("out/b.md"), "old").unwrap();
        symlink("bills/a.md", root.join("in.md")).unwrap();
        symlink("../out.md", root.join("out.md")).unwrap();
        symlink("../out", root.join("out")).unwrap();

        let changes = scratch.changes(&["in.md"]);
        assert_eq!(changes[0].seen.name, "bills/a.md");
        replace(&changes).unwrap();
        assert_eq!(scratch.text("bills/a.md"), "new");
        assert!(root.join("in.md").symlink_metadata().unwrap().is_symlink());
        for path in ["out.md", "out/b.md", "../out.md"] {
            let path = root.join(path);
            let stopped = look(&root, &path).unwrap_err();
            let message = format!("{} lies outside affairs/. Nothing written.", path.display());
            assert_eq!(stopped.message(), message);
        }
        let new = create(&root, Path::new("out/new.md"), b"new").unwrap_err();
        assert_eq!(
            new.message(),
            "out/new.md lies outside affairs/. Nothing written."
        );
        assert_eq!(fs::read_dir(scratch.0.join("out")).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn what_is_no_document_is_refused() {
        let scratch = Scratch::with(&["bills/a.md"]);
        let root = scratch.root();
        let message = |name: &str| look(&root, &root.join(name)).unwrap_err().message();
        assert!(message("b.md").ends_with("b.md: no such file or folder. Nothing written."));
        assert!(message("bills").ends_with("bills is not a file. Nothing written."));
        let twice = scratch.changes(&["bills/a.md", "bills/a.md"]);
        let stopped = replace(&twice).unwrap_err();
        assert!(stopped.message().contains("named twice. Nothing written."));
        assert_eq!(scratch.files(), ["bills/a.md=old"]);
    }

    #[test]
    fn a_new_document_is_created_with_its_folders() {
        let scratch = Scratch::with(&["a.md"]);
        create(&scratch.root(), Path::new("guides/home/b.md"), b"new").unwrap();
        create(&scratch.root(), Path::new("./guides/c.md"), b"new").unwrap();
        assert_eq!(
            scratch.files(),
            ["a.md=old", "guides/c.md=new", "guides/home/b.md=new"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_new_document_has_the_rights_of_any_new_file() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::with(&["a.md"]);
        create(&scratch.root(), Path::new("b.md"), b"new").unwrap();
        let mode = |name| {
            fs::metadata(scratch.root().join(name))
                .unwrap()
                .permissions()
        };
        assert_eq!(mode("b.md").mode(), mode("a.md").mode());
    }

    #[test]
    fn a_new_document_never_replaces_one() {
        let scratch = Scratch::with(&["a.md"]);
        let root = scratch.root();
        let message = |name: &str, before: Before| {
            let trouble = create_with(&root, Path::new(name), b"new", before).unwrap_err();
            nothing_written(trouble).message()
        };
        let nothing = |_: Step, _: &str| Ok(());
        assert_eq!(
            message("a.md", &nothing),
            "a.md exists. Nothing written. Give another name."
        );
        assert_eq!(
            message("A.md", &nothing),
            "A.md: a.md exists (capitals differ). Nothing written. Give another name."
        );
        for outside in ["../b.md", "/b.md", "x/../b.md"] {
            assert!(message(outside, &nothing).contains("lies outside affairs/."));
        }
        assert!(message("a.md/b.md", &nothing).starts_with("Could not write a.md/b.md"));
        // It appears at the last moment.
        let save = at(Step::Link, "guides/b.md", || {
            fs::write(root.join("guides/b.md"), "mine")
        });
        assert!(message("guides/b.md", &save).starts_with("guides/b.md exists."));
        assert_eq!(scratch.files(), ["a.md=old", "guides/b.md=mine"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_new_text_replaced_before_it_gets_its_name_does_not_end_as_done() {
        let scratch = Scratch::with(&["a.md"]);
        let steps = at(Step::Link, "b.md", || {
            let name = scratch.hidden().expect("the new text");
            save(&scratch, &name, "mine", true)
        });
        let trouble = create_with(&scratch.root(), Path::new("b.md"), b"new", &steps);
        let message = nothing_written(trouble.unwrap_err()).message();
        assert!(message.starts_with("b.md changed while Lore"), "{message}");
        let name = scratch.hidden().expect("the text of the other program");
        assert_eq!(scratch.files(), [format!("{name}=mine"), "a.md=old".into()]);
    }

    #[test]
    fn a_folder_is_made_once_and_inside_only() {
        let scratch = Scratch::with(&["bills/a.md"]);
        let root = scratch.root();
        for _ in 0..2 {
            make_folder(&root, Path::new("guides/home")).unwrap();
            make_folder(&root, Path::new("bills")).unwrap();
        }
        assert!(root.join("guides/home").is_dir());
        assert_eq!(scratch.files(), ["bills/a.md=old"]);
        let message = |name: &str| make_folder(&root, Path::new(name)).unwrap_err().message();
        assert!(message("../out").contains("lies outside affairs/."));
        assert!(message("new/Bills/../x").contains("lies outside affairs/."));
        assert!(message("Bills").contains("bills exists (capitals differ)."));
        assert!(message("bills/a.md").starts_with("Could not write bills/a.md/"));
        assert!(!root.join("new").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_of_lores_own_is_renewed_and_removed() {
        let scratch = Scratch::with(&["a.md"]);
        create_own(&scratch.root(), "own.json", b"old", &|_, _| Ok(())).unwrap();
        renew(&scratch.root(), "own.json", b"new").unwrap();
        assert_eq!(scratch.files(), ["a.md=old", "own.json=new"]);
        remove(&scratch.root(), "own.json").unwrap();
        remove(&scratch.root(), "own.json").unwrap();
        assert_eq!(scratch.files(), ["a.md=old"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_gets_a_new_name_with_its_rights_and_then_the_old_one_goes() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let scratch = Scratch::with(&["a.md", "a.pdf"]);
        let root = scratch.root();
        let rights = fs::Permissions::from_mode(0o640);
        fs::set_permissions(root.join("a.md"), rights).unwrap();
        let [text, paper] = ["a.md", "a.pdf"].map(|name| look(&root, &root.join(name)).unwrap());
        let go: Before = &|_, _| Ok(());
        let copy = Source::Like(b"new", &text);
        let made = put(&root, Path::new("x/b.md"), copy, None, go).unwrap();
        put(&root, Path::new("x/b.pdf"), Source::Same(&paper), None, go).unwrap();
        let meta = |name: &str| fs::metadata(root.join(name)).unwrap();
        assert_eq!(meta("x/b.md").permissions().mode() & 0o777, 0o600);
        assert_eq!(meta("x/b.pdf").ino(), meta("a.pdf").ino());
        for seen in [&text, &paper] {
            take_away(seen, None, None, None, go).unwrap();
        }
        give_rights(&root, Path::new("x/b.md"), &made, b"new", &text, go).unwrap();
        assert_eq!(meta("x/b.md").permissions().mode() & 0o777, 0o640);
        assert_eq!(scratch.files(), ["x/b.md=new", "x/b.pdf=old"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_text_saved_while_a_document_is_taken_away_is_kept() {
        for (step, in_a_new_file) in [
            (Step::TakeAway, false),
            (Step::TakeAway, true),
            (Step::Look, true),
        ] {
            let scratch = Scratch::with(&["a.md"]);
            let (place, draft) = (scratch.root().join("a.md"), scratch.0.join("draft"));
            let seen = look(&scratch.root(), &place).unwrap();
            let save = at(step, "a.md", || {
                if in_a_new_file {
                    fs::write(&draft, "mine")?;
                    fs::rename(&draft, &place)
                } else {
                    fs::write(&place, "mine")
                }
            });
            let taken = take_away(&seen, None, None, None, &save);
            assert_eq!(scratch.files(), ["a.md=mine"]);
            // A file that comes when the old one has its other name is new.
            assert_eq!(taken.is_ok(), step == Step::Look);
        }
    }

    #[test]
    fn only_leftovers_of_a_run_are_cleared() {
        for (name, is_temporary_name) in [
            (".lore-12-0.tmp", true),
            (".lore--0.tmp", false),
            (".lore-12.tmp", false),
            (".lore-a-1.tmp", false),
            ("lore-1-1.tmp", false),
        ] {
            assert_eq!(is_temporary(name), is_temporary_name, "{name}");
        }
        let scratch = Scratch::with(&["a.tmp", "b.tmp"]);
        scratch.put("b.tmp", "mine");
        for name in ["a.tmp", "b.tmp", "gone.tmp", "gone/a.tmp"] {
            clear(&scratch.root(), Path::new(name), &|_, content| {
                content == b"old"
            });
        }
        assert_eq!(scratch.files(), ["b.tmp=mine"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_lore_did_not_write_or_read_is_no_file_of_its_own() {
        let scratch = Scratch::with(&["a.md", "own.json"]);
        let changed = "own.json changed while Lore was writing. Nothing written. \
                       Run the same command again to finish.";
        let refused = || {
            let root = scratch.root();
            for stopped in [renew(&root, "own.json", b"new"), remove(&root, "own.json")] {
                assert_eq!(stopped.unwrap_err().message(), changed);
            }
        };
        refused();
        let id = file_id(&scratch.root().join("own.json"));
        has_read_own(&scratch.root(), "own.json", id, b"old");
        scratch.put("own.json", "mine");
        refused();
        // Another file with the same text is another file.
        scratch.put("next.json", "old");
        let place = scratch.root().join("own.json");
        fs::rename(scratch.root().join("next.json"), &place).unwrap();
        refused();
        assert_eq!(scratch.files(), ["a.md=old", "own.json=old"]);
        fs::remove_file(place).unwrap();
        let stopped = renew(&scratch.root(), "own.json", b"new");
        assert_eq!(stopped.unwrap_err().message(), changed);
        assert_eq!(scratch.files(), ["a.md=old"]);
    }

    #[test]
    fn a_new_document_is_not_written_into_a_folder_that_was_moved_away() {
        let scratch = Scratch::with(&["guides/a.md"]);
        let (guides, away) = (scratch.root().join("guides"), scratch.0.join("away"));
        let name = "guides/b.md";
        let exchange = at(Step::Link, name, || {
            fs::rename(&guides, &away)?;
            fs::create_dir(&guides)
        });
        let trouble = create_with(&scratch.root(), Path::new(name), b"new", &exchange);
        let left: Vec<_> = fs::read_dir(&away).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "written outside the collection: {left:?}");
        assert_eq!(
            nothing_written(trouble.unwrap_err()).message(),
            "guides/ was moved or exchanged while Lore was writing. Stopped. Nothing written."
        );
        assert_eq!(scratch.files(), [""; 0]);
    }

    #[cfg(unix)]
    #[test]
    fn the_right_to_write_is_found_out_without_a_trace() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::with(&["bills/a.md"]);
        let (root, inside) = (scratch.root(), Path::new("bills"));
        may_write_into(&root, inside).unwrap();
        let seen = look(&root, &root.join("bills/a.md")).unwrap();
        may_replace(&seen).unwrap();
        let lock = |mode| {
            fs::set_permissions(root.join("bills"), fs::Permissions::from_mode(mode)).unwrap()
        };
        lock(0o555);
        let refused = may_write_into(&root, inside);
        lock(0o755);
        assert_eq!(
            refused.unwrap_err().message(),
            "bills/ cannot be written. Nothing written."
        );
        assert_eq!(scratch.files(), ["bills/a.md=old"]);
    }

    /// A folder that is a link out of the collection is refused before any
    /// file is made, and one exchanged for such a link while the run looks at
    /// it gets nothing: the try is made in the folder that was opened.
    #[cfg(unix)]
    #[test]
    fn the_right_to_write_is_tried_only_inside_the_collection() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let scratch = Scratch::with(&["bills/a.md"]);
        let root = scratch.root();
        let outside = scratch.0.join("outside");
        fs::create_dir(&outside).unwrap();
        // Read-only, so that a try made there would be refused and show.
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o555)).unwrap();
        symlink(&outside, root.join("out")).unwrap();
        let refused = may_write_into(&root, Path::new("out"));
        let exchange = at(Step::Try, "bills/", || {
            fs::rename(root.join("bills"), root.join("bills-old"))?;
            symlink(&outside, root.join("bills"))
        });
        let tried = may_write_into_with(&root, Path::new("bills"), &exchange);
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            refused.unwrap_err().message(),
            "out/ lies outside affairs/. Nothing written."
        );
        tried.unwrap();
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        assert_eq!(fs::read_dir(root.join("bills-old")).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn only_folders_of_this_run_are_cleaned_up() {
        let scratch = Scratch::with(&["a.md"]);
        let (guides, away) = (scratch.root().join("guides"), scratch.0.join("away"));
        let other = scratch.0.join("other");
        fs::create_dir_all(other.join("home")).unwrap();
        let name = "guides/home/b.md";
        let exchange = at(Step::Link, name, || {
            fs::rename(&guides, &away)?;
            std::os::unix::fs::symlink(&other, &guides)?;
            Err(ErrorKind::StorageFull.into())
        });
        create_with(&scratch.root(), Path::new(name), b"new", &exchange).unwrap_err();
        assert!(
            other.join("home").is_dir(),
            "a folder of others was removed"
        );
        // The one that this run made goes, wherever it lies by then.
        assert_eq!(fs::read_dir(&away).unwrap().count(), 0);
    }

    #[test]
    fn a_letter_stored_in_another_way_is_the_same_name() {
        let (whole, in_two) = ("Geb\u{fc}hr.md", "Gebu\u{308}hr.md");
        for (there, new) in [(whole, in_two), (in_two, whole)] {
            let scratch = Scratch::with(&[there]);
            let stopped = create(&scratch.root(), Path::new(new), b"new").unwrap_err();
            let message = stopped.message();
            assert!(message.contains(" exists in another spelling"), "{message}");
            assert_eq!(scratch.files().len(), 1);
            assert_eq!(scratch.text(there), "old");
        }
    }

    #[test]
    fn a_new_document_that_fails_leaves_no_folder() {
        let scratch = Scratch::with(&["a.md"]);
        let name = "guides/home/b.md";
        for (step, kind, cause) in [
            (Step::Fill, ErrorKind::StorageFull, "no space left"),
            (
                Step::Link,
                ErrorKind::Unsupported,
                "This disk cannot protect a new file from being overwritten.",
            ),
        ] {
            let fails = at(step, name, || Err(kind.into()));
            let trouble =
                create_with(&scratch.root(), Path::new(name), b"new", &fails).unwrap_err();
            assert!(trouble.cause.contains(cause), "{}", trouble.cause);
            assert_eq!(scratch.files(), ["a.md=old"]);
            assert!(!scratch.root().join("guides").exists());
        }
    }
    /// The file that Lore made for a moment in `folder`, if there is one.
    #[cfg(unix)]
    fn temporary_in(folder: &Path) -> io::Result<PathBuf> {
        let names = fs::read_dir(folder)?.flatten();
        let mut found = names.filter(|entry| entry.file_name().to_str().is_some_and(is_temporary));
        let entry = found.next().ok_or(io::Error::from(ErrorKind::NotFound))?;
        Ok(entry.path())
    }

    #[cfg(unix)]
    #[test]
    fn a_save_into_the_old_document_right_before_it_goes_stays() {
        let scratch = Scratch::with(&["bills/a.md"]);
        let folder = scratch.root().join("bills");
        // A program that holds the old document open saves into it after the
        // exchange, right before Lore removes it.
        let save = at(Step::Remove, "bills/a.md", || {
            let old = temporary_in(&folder)?;
            let mut file = OpenOptions::new().append(true).open(old)?;
            file.write_all(b" saved late")
        });
        let stopped = replace_with(&scratch.changes(&["bills/a.md"]), &save).unwrap_err();
        assert_eq!(scratch.text("bills/a.md"), "new");
        assert_eq!(scratch.text("bills/a.md.lore-aside"), "old saved late");
        let message = stopped.message();
        assert!(message.contains("Both are kept"), "{message}");
        assert!(temporary_in(&folder).is_err(), "{:?}", scratch.files());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_given_back_only_in_the_folder_where_it_was() {
        let scratch = Scratch::with(&["bills/aside.md"]);
        let root = scratch.root();
        let other = scratch.0.join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("aside.md"), "other").unwrap();
        fs::rename(root.join("bills"), scratch.0.join("away")).unwrap();
        std::os::unix::fs::symlink(&other, root.join("bills")).unwrap();
        let given = give_back(&root, Path::new("bills/aside.md"), Path::new("bills/a.md"));
        given.unwrap_err();
        assert_eq!(fs::read_to_string(other.join("aside.md")).unwrap(), "other");
        assert!(!other.join("a.md").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_stopped_run_is_cleared_only_in_the_folder_where_it_was() {
        let scratch = Scratch::with(&["bills/a.md"]);
        let root = scratch.root();
        let other = scratch.0.join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join(".lore-1-0.tmp"), "other").unwrap();
        fs::rename(root.join("bills"), scratch.0.join("away")).unwrap();
        std::os::unix::fs::symlink(&other, root.join("bills")).unwrap();
        clear(&root, Path::new("bills/.lore-1-0.tmp"), &|_, _| true);
        assert_eq!(
            fs::read_to_string(other.join(".lore-1-0.tmp")).unwrap(),
            "other"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_new_file_goes_through_no_link_also_inside_the_collection() {
        let scratch = Scratch::with(&["bills/a.md"]);
        let root = scratch.root();
        std::os::unix::fs::symlink("bills", root.join("in")).unwrap();
        let stopped = create(&root, Path::new("in/new.md"), b"new").unwrap_err();
        assert_eq!(
            stopped.message(),
            "in/ is a link. Nothing written. Name the folder that it leads to."
        );
        assert!(!root.join("bills/new.md").exists());
    }

    #[cfg(unix)]
    #[test]
    fn identity_and_bytes_come_from_one_open_file() {
        let scratch = Scratch::with(&["a.md", "b.md"]);
        let (a, b) = (scratch.root().join("a.md"), scratch.root().join("b.md"));
        fs::write(&a, "mine").unwrap();
        let id = file_id(&a);
        // Another file takes the name between the two looks.
        let swap = || fs::rename(&b, &a).unwrap();
        let (now, bytes) = read_once(&a, MAX_OUTPUT_BYTES, &swap).unwrap();
        assert_eq!((now, bytes), (id, b"mine".to_vec()));
        // The file now under that name holds "old", but it is not `id`.
        assert!(!holds(&a, id, b"old"));
    }

    #[cfg(unix)]
    #[test]
    fn a_new_file_takes_its_rights_from_the_document_that_was_read() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::with(&["bills/a.md", "bills/b.md"]);
        let root = scratch.root();
        let mode = |mode| fs::Permissions::from_mode(mode);
        fs::set_permissions(root.join("bills/a.md"), mode(0o640)).unwrap();
        let seen = look(&root, &root.join("bills/a.md")).unwrap();
        // A file that everybody may write takes the name of the document.
        fs::set_permissions(root.join("bills/b.md"), mode(0o666)).unwrap();
        fs::rename(root.join("bills/b.md"), root.join("bills/a.md")).unwrap();
        let like = Source::Like(b"new", &seen);
        let nothing: Before = &|_, _| Ok(());
        let made = put_with(&root, Path::new("bills/c.md"), like, None, nothing);
        assert_eq!(
            made.unwrap_err().cause,
            "bills/a.md changed while Lore was writing."
        );
        assert!(!root.join("bills/c.md").exists());
    }
    #[cfg(unix)]
    #[test]
    fn a_save_into_a_document_right_before_it_is_taken_away_stays() {
        let scratch = Scratch::with(&["bills/a.md"]);
        let root = scratch.root();
        let folder = root.join("bills");
        let seen = look(&root, &folder.join("a.md")).unwrap();
        // A program that holds the document open saves into it after Lore has
        // compared it, right before Lore removes it.
        let save = at(Step::Remove, "bills/a.md", || {
            let mut file = OpenOptions::new()
                .append(true)
                .open(temporary_in(&folder)?)?;
            file.write_all(b" saved late")
        });
        let stopped = take_away(&seen, None, None, None, &save).unwrap_err();
        assert_eq!(stopped.cause, "bills/a.md changed while Lore was writing.");
        assert_eq!(scratch.files(), ["bills/a.md=old saved late"]);
    }

    #[cfg(unix)]
    #[test]
    fn rights_given_right_before_the_exchange_keep_the_document() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::with(&["a.md"]);
        let path = scratch.root().join("a.md");
        let mode = |mode| fs::Permissions::from_mode(mode);
        fs::set_permissions(&path, mode(0o644)).unwrap();
        let narrowed = at(Step::Exchange, "a.md", || {
            fs::set_permissions(&path, mode(0o600))
        });
        let stopped = replace_with(&scratch.changes(&["a.md"]), &narrowed).unwrap_err();
        assert_eq!(
            stopped.message(),
            "The rights or the access list of a.md changed while Lore was writing. \
             Nothing written. Run the same command again to finish."
        );
        assert_eq!(scratch.files(), ["a.md=old"]);
        let now = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(now & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn the_new_file_keeps_the_group_of_the_document() {
        use std::os::unix::fs::MetadataExt;
        let scratch = Scratch::with(&["a.md"]);
        let path = scratch.root().join("a.md");
        let now = fs::metadata(&path).unwrap().gid();
        let groups = rustix::process::getgroups().unwrap_or_default();
        let Some(other) = groups.iter().map(|g| g.as_raw()).find(|g| *g != now) else {
            eprintln!("skipped: this user belongs to one group only");
            return;
        };
        let file = File::open(&path).unwrap();
        let group = rustix::fs::Gid::from_raw(other);
        rustix::fs::fchown(&file, None, Some(group)).unwrap();
        replace(&scratch.changes(&["a.md"])).unwrap();
        assert_eq!(scratch.files(), ["a.md=new"]);
        assert_eq!(fs::metadata(&path).unwrap().gid(), other);
    }

    #[cfg(unix)]
    #[test]
    fn a_source_made_private_during_put_is_not_published_with_broader_rights() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| fs::Permissions::from_mode(m);
        for step in [Step::Fill, Step::Link] {
            let scratch = Scratch::with(&["bills/a.pdf"]);
            let root = scratch.root();
            let path = root.join("bills/a.pdf");
            fs::set_permissions(&path, mode(0o644)).unwrap();
            let seen = look(&root, &path).unwrap();
            let narrow = at(step, "bills/b.pdf", || {
                fs::set_permissions(&path, mode(0o600))
            });
            let stopped = put(
                &root,
                Path::new("bills/b.pdf"),
                Source::Like(b"old", &seen),
                None,
                &narrow,
            )
            .unwrap_err();
            assert_eq!(
                stopped.cause,
                "The rights or the access list of bills/a.pdf changed while Lore was writing.",
                "{step:?}"
            );
            assert!(!root.join("bills/b.pdf").exists(), "{step:?}");
            let now = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(now, 0o600, "{step:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_source_made_private_before_take_away_is_kept_and_copy_stays_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| fs::Permissions::from_mode(m);
        let go: Before = &|_, _| Ok(());
        for step in [Step::TakeAway, Step::Look, Step::Remove] {
            let scratch = Scratch::with(&["bills/a.pdf"]);
            let root = scratch.root();
            let src = root.join("bills/a.pdf");
            let dst = root.join("bills/b.pdf");
            fs::set_permissions(&src, mode(0o644)).unwrap();
            let seen = look(&root, &src).unwrap();
            put(
                &root,
                Path::new("bills/b.pdf"),
                Source::Like(b"old", &seen),
                None,
                go,
            )
            .unwrap();
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600
            );
            let copy = confirm(&root, Path::new("bills/b.pdf"), b"old", go).unwrap();
            let folder = root.join("bills");
            let narrow = at(step, "bills/a.pdf", || {
                let target = if step == Step::TakeAway {
                    src.clone()
                } else {
                    temporary_in(&folder)?
                };
                fs::set_permissions(target, mode(0o600))
            });
            let stopped = take_away(&seen, Some(&copy), None, None, &narrow).unwrap_err();
            assert_eq!(
                stopped.cause,
                "The rights or the access list of bills/a.pdf changed while Lore was writing.",
                "{step:?}"
            );
            assert_eq!(fs::read(&src).unwrap(), b"old", "{step:?}");
            assert_eq!(
                fs::metadata(&src).unwrap().permissions().mode() & 0o777,
                0o600,
                "{step:?}"
            );
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600,
                "{step:?}"
            );
        }
    }

    #[cfg_attr(
        not(target_os = "linux"),
        ignore = "only Linux exposes POSIX access lists through xattrs"
    )]
    #[test]
    fn an_access_list_change_with_same_mode_keeps_copy_owner_only() {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let mode = |m| fs::Permissions::from_mode(m);
            let scratch = Scratch::with(&["bills/a.pdf"]);
            let probe = scratch.0.join("probe");
            fs::write(&probe, "").unwrap();
            if give_access_list(&probe).is_err() {
                eprintln!("skipped: this disk keeps no access lists");
                return;
            }
            let root = scratch.root();
            let src = root.join("bills/a.pdf");
            let dst = root.join("bills/b.pdf");
            fs::set_permissions(&src, mode(0o644)).unwrap();
            let seen = look(&root, &src).unwrap();
            let go: Before = &|_, _| Ok(());
            put(
                &root,
                Path::new("bills/b.pdf"),
                Source::Like(b"old", &seen),
                None,
                go,
            )
            .unwrap();
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600
            );
            let copy = confirm(&root, Path::new("bills/b.pdf"), b"old", go).unwrap();
            // Give `src` an ACL whose mask is 4 (r--) so its mode bits stay 0o644.
            let same_mode_acl = || -> io::Result<()> {
                const ALL: u32 = u32::MAX;
                let file = File::open(&src)?;
                let user = file.metadata()?.uid();
                let mut list = 2u32.to_le_bytes().to_vec();
                for (tag, rights, id) in [
                    (0x01u16, 6u16, ALL),
                    (0x02, 4, user),
                    (0x04, 4, ALL),
                    (0x10, 4, ALL),
                    (0x20, 4, ALL),
                ] {
                    list.extend(tag.to_le_bytes());
                    list.extend(rights.to_le_bytes());
                    list.extend(id.to_le_bytes());
                }
                let flags = rustix::fs::XattrFlags::empty();
                Ok(rustix::fs::fsetxattr(
                    &file,
                    "system.posix_acl_access",
                    &list,
                    flags,
                )?)
            };
            let change_acl = at(Step::TakeAway, "bills/a.pdf", same_mode_acl);
            let stopped = take_away(&seen, Some(&copy), None, None, &change_acl).unwrap_err();
            assert_eq!(
                fs::metadata(&src).unwrap().permissions().mode() & 0o777,
                0o644
            );
            assert!(has_access_list(&src));
            assert_eq!(
                stopped.cause,
                "The rights or the access list of bills/a.pdf changed while Lore was writing."
            );
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert!(!has_access_list(&dst));
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_source_keeps_copy_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| fs::Permissions::from_mode(m);
        let scratch = Scratch::with(&["bills/a.pdf"]);
        let root = scratch.root();
        let src = root.join("bills/a.pdf");
        let dst = root.join("bills/b.pdf");
        fs::set_permissions(&src, mode(0o000)).unwrap();
        let unreadable = File::open(&src).is_err();
        fs::set_permissions(&src, mode(0o644)).unwrap();
        if !unreadable {
            eprintln!("skipped: this user may read mode 000 files");
            return;
        }
        let seen = look(&root, &src).unwrap();
        let go: Before = &|_, _| Ok(());
        put(
            &root,
            Path::new("bills/b.pdf"),
            Source::Like(b"old", &seen),
            None,
            go,
        )
        .unwrap();
        let copy = confirm(&root, Path::new("bills/b.pdf"), b"old", go).unwrap();
        let lock = at(Step::TakeAway, "bills/a.pdf", || {
            fs::set_permissions(&src, mode(0o000))
        });
        take_away(&seen, Some(&copy), None, None, &lock).unwrap_err();
        fs::set_permissions(&src, mode(0o644)).unwrap();
        assert_eq!(fs::read(&src).unwrap(), b"old");
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[cfg(unix)]
    #[test]
    fn rights_changes_verify_open_file_and_report_failures() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| fs::Permissions::from_mode(m);
        let go: Before = &|_, _| Ok(());
        let scratch = Scratch::with(&["bills/a.pdf"]);
        let root = scratch.root();
        let src = root.join("bills/a.pdf");
        let dst = root.join("bills/b.pdf");
        fs::set_permissions(&src, mode(0o644)).unwrap();
        let seen = look(&root, &src).unwrap();
        let made = put(
            &root,
            Path::new("bills/b.pdf"),
            Source::Like(b"old", &seen),
            None,
            go,
        )
        .unwrap();

        // A failing chmod returns an error and never claims it worked.
        let fail = at(Step::Rights, "bills/b.pdf", || {
            Err(ErrorKind::PermissionDenied.into())
        });
        let stopped =
            give_rights(&root, Path::new("bills/b.pdf"), &made, b"old", &seen, &fail).unwrap_err();
        assert!(
            stopped
                .cause
                .contains("Could not set the rights of bills/b.pdf"),
            "{}",
            stopped.cause
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // If somebody changed the copy's rights (e.g. to 0400) before the end,
        // those rights stay as they are and Lore says so.
        fs::set_permissions(&dst, mode(0o400)).unwrap();
        let stopped =
            give_rights(&root, Path::new("bills/b.pdf"), &made, b"old", &seen, go).unwrap_err();
        assert!(
            stopped.cause.contains("Its rights were not changed."),
            "{}",
            stopped.cause
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o400
        );

        fs::set_permissions(&dst, mode(0o644)).unwrap();
        let sum = checksum(b"old");
        let note = make_private_own(&root, Path::new("bills/b.pdf"), made.id, Some(&sum), &fail)
            .expect("a message");
        assert!(
            note.contains("Could not make bills/b.pdf readable for its owner only:")
                && !note.contains("was made readable"),
            "{note}"
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o644
        );

        // An editor exchanging the file for another inode is left alone.
        let editor = root.join("bills/editor.pdf");
        fs::write(&editor, "old").unwrap();
        fs::set_permissions(&editor, mode(0o640)).unwrap();
        fs::rename(&editor, &dst).unwrap();
        let stopped =
            give_rights(&root, Path::new("bills/b.pdf"), &made, b"old", &seen, go).unwrap_err();
        assert!(
            stopped.cause.contains("Its rights were not changed."),
            "{}",
            stopped.cause
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let note = make_private_own(&root, Path::new("bills/b.pdf"), made.id, Some(&sum), go)
            .expect("a message");
        assert_eq!(
            note,
            "bills/b.pdf was left alone because it is not the file Lore wrote."
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_changed_and_made_unreadable_during_put_is_not_removed() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| fs::Permissions::from_mode(m);
        let scratch = Scratch::with(&["bills/a.pdf"]);
        let root = scratch.root();
        let src = root.join("bills/a.pdf");
        let dst = root.join("bills/b.pdf");
        fs::set_permissions(&src, mode(0o000)).unwrap();
        let unreadable = File::open(&src).is_err();
        fs::set_permissions(&src, mode(0o644)).unwrap();
        if !unreadable {
            eprintln!("skipped: this user may read mode 000 files");
            return;
        }
        let seen = look(&root, &src).unwrap();
        let folder = root.join("bills");
        let edit_and_lock = at(Step::Link, "bills/b.pdf", || {
            let temp = temporary_in(&folder)?;
            fs::write(&temp, "edited by user")?;
            fs::set_permissions(&temp, mode(0o000))
        });
        let stopped = put(
            &root,
            Path::new("bills/b.pdf"),
            Source::Like(b"old", &seen),
            None,
            &edit_and_lock,
        )
        .unwrap_err();
        assert!(
            stopped
                .cause
                .contains("Both are kept: bills/a.pdf and bills/b.pdf."),
            "{}",
            stopped.cause
        );
        assert_eq!(fs::read(&src).unwrap(), b"old");
        assert!(dst.exists());
        fs::set_permissions(&dst, mode(0o644)).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"edited by user");
        assert!(temporary_in(&folder).is_err(), "{:?}", scratch.files());

        // Same when the copy is edited and made unreadable before give_rights
        // runs: nothing is lost and its rights stay untouched.
        let scratch = Scratch::with(&["bills/a.pdf"]);
        let root = scratch.root();
        let src = root.join("bills/a.pdf");
        let dst = root.join("bills/b.pdf");
        fs::set_permissions(&src, mode(0o644)).unwrap();
        let seen = look(&root, &src).unwrap();
        let go: Before = &|_, _| Ok(());
        let made = put(
            &root,
            Path::new("bills/b.pdf"),
            Source::Like(b"old", &seen),
            None,
            go,
        )
        .unwrap();
        fs::write(&dst, "edited late").unwrap();
        fs::set_permissions(&dst, mode(0o000)).unwrap();
        let stopped =
            give_rights(&root, Path::new("bills/b.pdf"), &made, b"old", &seen, go).unwrap_err();
        assert!(
            stopped.cause.contains("Its rights were not changed."),
            "{}",
            stopped.cause
        );
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o000
        );
        fs::set_permissions(&dst, mode(0o644)).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"edited late");
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_changed_while_its_trial_link_exists_keeps_its_text() {
        let scratch = Scratch::with(&["a.md"]);
        let root = scratch.root();
        let _pinned = Pinned::into(&hold(&root).unwrap()).unwrap();
        let mut copy = Temporary::new(&root, true).unwrap();
        copy.fill(b"original").unwrap();
        let (trial, ()) = with_free_name(|name| fs::hard_link(&copy.name, name)).unwrap();
        let trial_path = PathBuf::from(&trial);
        fs::write(&copy.name, "changed by editor").unwrap();
        assert!(remove_trial_link(&trial_path, copy._created.id));
        assert!(!trial_path.exists());
        assert_eq!(fs::read_to_string(&copy.name).unwrap(), "changed by editor");
        let copy_name = copy.name.clone();
        drop(copy);
        assert_eq!(fs::read_to_string(&copy_name).unwrap(), "changed by editor");

        // `can_go` removes only its trial link and keeps the edited copy whole.
        let mut copy2 = Temporary::new(&root, true).unwrap();
        copy2.fill(b"original").unwrap();
        fs::write(&copy2.name, "changed before can_go").unwrap();
        assert!(copy2.can_go().is_ok());
        let copy2_name = copy2.name.clone();
        drop(copy2);
        assert_eq!(
            fs::read_to_string(&copy2_name).unwrap(),
            "changed before can_go"
        );
    }

    #[test]
    fn slashed_formats_relative_and_absolute_paths_cleanly() {
        assert_eq!(slashed(Path::new("bills/a.md")), "bills/a.md");
        assert_eq!(slashed(Path::new("/b.md")), "/b.md");
        assert_eq!(slashed(Path::new("../b.md")), "../b.md");
        assert_eq!(slashed(Path::new("./guides/c.md")), "./guides/c.md");
        assert_eq!(slashed(Path::new("")), "");
        #[cfg(windows)]
        {
            assert_eq!(slashed(Path::new(r"C:\docs\a.md")), "C:/docs/a.md");
            assert_eq!(slashed(Path::new(r"bills\a.md")), "bills/a.md");
        }
    }

    fn tree_snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        fn collect(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let rel = path.strip_prefix(base).unwrap().to_path_buf();
                if path.is_dir() {
                    out.insert(rel, None);
                    collect(base, &path, out);
                } else {
                    out.insert(rel, Some(fs::read(&path).unwrap()));
                }
            }
        }
        let mut out = BTreeMap::new();
        collect(root, root, &mut out);
        out
    }

    #[test]
    fn check_write_support_decides_by_platform_and_kind() {
        for kind in [
            WriteKind::NewDocument,
            WriteKind::EditExisting,
            WriteKind::MoveOrRemove,
            WriteKind::IndexOutput,
        ] {
            assert!(check_write_support(Platform::Unix, kind).is_ok());
        }
        assert!(check_write_support(Platform::Windows, WriteKind::NewDocument).is_ok());
        for kind in [
            WriteKind::EditExisting,
            WriteKind::MoveOrRemove,
            WriteKind::IndexOutput,
        ] {
            let msg = check_write_support(Platform::Windows, kind)
                .unwrap_err()
                .message();
            assert!(
                msg.contains("not supported on Windows in Lore 0.1.0"),
                "{msg}"
            );
            assert!(msg.contains("concurrent save"), "{msg}");
            assert!(msg.contains("access rights"), "{msg}");
            assert!(
                msg.contains("reading, checking, and creating new documents work"),
                "{msg}"
            );
        }
        assert!(check_write_support(Platform::Other, WriteKind::NewDocument).is_ok());
        assert!(check_write_support(Platform::Other, WriteKind::EditExisting).is_err());
    }

    #[test]
    fn windows_refusal_leaves_folder_untouched() {
        let scratch = Scratch::with(&["a.md", "bills/b.md"]);
        let root = scratch.root();
        let changes = scratch.changes(&["a.md", "bills/b.md"]);
        let seen = look(&root, &root.join("a.md")).unwrap();
        let nothing: Before = &|_, _| Ok(());
        let before = tree_snapshot(&scratch.0);

        let err = replace_with_record_for(Platform::Windows, &changes, None, nothing).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = may_replace_all_for(Platform::Windows, &changes, nothing).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = take_away_for(Platform::Windows, &seen, None, None, None, nothing).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = may_take_away_for(Platform::Windows, &seen, nothing).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = respell_for(Platform::Windows, &seen, "A.md", nothing).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = renew_for(Platform::Windows, &root, "own.json", b"new").unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = remove_for(Platform::Windows, &root, "own.json").unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));
    }

    #[test]
    fn enter_for_refuses_missing_folder_on_windows_without_creating_it() {
        let scratch = Scratch::with(&["notes/a.md"]);
        let root = scratch.root();
        let before = tree_snapshot(&scratch.0);

        // Missing folder: refused before `create_dir`, nothing written.
        {
            let top = hold(&root).unwrap();
            let _pinned = Pinned::into(&top).unwrap();
            let mut made = MadeFolders(Vec::new());
            let err = enter_for(
                Platform::Windows,
                &root,
                top,
                &[OsStr::new("missing"), OsStr::new("sub")],
                "missing/sub/doc.md",
                &mut made,
            )
            .unwrap_err();
            assert!(
                err.cause
                    .contains("cannot create missing folders safely on this platform in 0.1.0"),
                "{}",
                err.cause
            );
            assert!(made.0.is_empty());
        }
        assert!(!root.join("missing").exists());
        assert_eq!(before, tree_snapshot(&scratch.0));

        // Existing folder: still opens cleanly on Windows so `lore new` works.
        {
            let top = hold(&root).unwrap();
            let _pinned = Pinned::into(&top).unwrap();
            let mut made = MadeFolders(Vec::new());
            let (inside, _folder) = enter_for(
                Platform::Windows,
                &root,
                top,
                &[OsStr::new("notes")],
                "notes/fresh.md",
                &mut made,
            )
            .unwrap();
            assert_eq!(inside, root.join("notes"));
            assert!(made.0.is_empty());
        }

        // Folder exists when `enter_for` starts, then disappears inside
        // `enter_for` via a test-only hook (where an earlier `exists()` check
        // would already have passed). Outside Unix, `enter_for` never calls
        // `create_dir`, so it refuses and does not recreate the removed folder.
        struct ResetEnterHook;
        impl Drop for ResetEnterHook {
            fn drop(&mut self) {
                BEFORE_ENTER.with(|cell| *cell.borrow_mut() = None);
            }
        }
        let ephemeral = root.join("ephemeral");
        fs::create_dir(&ephemeral).unwrap();
        assert!(ephemeral.is_dir());
        let removed = std::rc::Rc::new(Cell::new(false));
        let removed_flag = std::rc::Rc::clone(&removed);
        BEFORE_ENTER.with(|cell| {
            *cell.borrow_mut() = Some(Box::new(move |parent, name| {
                if name == OsStr::new("ephemeral") {
                    fs::remove_dir(parent.join(name)).unwrap();
                    removed_flag.set(true);
                }
            }));
        });
        let _reset = ResetEnterHook;
        {
            let top = hold(&root).unwrap();
            let _pinned = Pinned::into(&top).unwrap();
            let mut made = MadeFolders(Vec::new());
            let err = enter_for(
                Platform::Windows,
                &root,
                top,
                &[OsStr::new("ephemeral")],
                "ephemeral/fresh.md",
                &mut made,
            )
            .unwrap_err();
            assert!(
                err.cause.contains("ephemeral/")
                    && err
                        .cause
                        .contains("cannot create missing folders safely on this platform in 0.1.0"),
                "{}",
                err.cause
            );
            assert!(made.0.is_empty());
        }
        assert!(removed.get(), "test hook did not run");
        assert!(!ephemeral.exists());
        assert_eq!(before, tree_snapshot(&scratch.0));
    }

    #[cfg(windows)]
    #[test]
    fn windows_replace_and_remove_refuse_without_touching_disk() {
        let scratch = Scratch::with(&["a.md"]);
        let root = scratch.root();
        let seen = look(&root, &root.join("a.md")).unwrap();
        let nothing: Before = &|_, _| Ok(());
        let before = tree_snapshot(&scratch.0);

        let err = replace(&scratch.changes(&["a.md"])).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = may_take_away(&seen, nothing).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = take_away(&seen, None, None, None, nothing).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));

        let err = respell(&seen, "A.md", nothing).unwrap_err();
        assert!(err
            .message()
            .contains("not supported on Windows in Lore 0.1.0"));
        assert_eq!(before, tree_snapshot(&scratch.0));
    }
}
