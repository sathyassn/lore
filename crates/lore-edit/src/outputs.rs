//! Writes the files of `lore index`. No other code of the command line
//! creates, changes or removes a file, and `tests/standalone.rs` checks that.
//!
//! The folder of each output is opened once and held: every file is made, put
//! in place and removed in that folder, whatever takes its path meanwhile. A
//! new output gets its name by a hard link, which never replaces a file. An
//! existing one is exchanged with its new content in one step, and what came
//! out is compared with what was read; a text saved meanwhile goes back. No
//! name of an output holds a file before its content is complete.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use lore_core::folder::{self, format_limit, id_of, read_bounded, ReadBounded, MAX_OUTPUT_BYTES};
use lore_core::index::{resolve_location, show_target};
use lore_core::privacy::show_native_path;
use lore_core::{ArtifactKind, Paths};

use crate::write::{check_write_support, Platform, WriteKind};

pub const ONE_FILE: &str = "--output and --manifest must be different files";

/// Whether two paths lead to one place or to one existing file. It does not
/// compare spellings: whether two new names are one file is only known once
/// one of them exists.
pub fn is_same_file(a: &Path, b: &Path) -> bool {
    let place = |p: &Path| resolve_location(p).unwrap_or_else(|| p.to_path_buf());
    place(a) == place(b) || file_id(a).is_some_and(|id| file_id(b) == Some(id))
}

pub type FileId = folder::FileId;

/// The identity of an existing file.
pub fn file_id(path: &Path) -> FileId {
    fs::metadata(path).ok().and_then(|meta| id_of(&meta))
}

/// The folders of the outputs, opened at the first look, before the tree is
/// read. Each output is written through the folder opened for it then,
/// whatever takes its path meanwhile.
pub struct Outputs(Vec<Start>, Paths);

/// The nearest folder above an output that existed at the first look, and
/// the folders below it that are still to make.
struct Start {
    folder: Held,
    missing: Vec<OsString>,
    path: PathBuf,
    mode: Paths,
}

impl Outputs {
    /// Opens, for each output, the nearest folder above it that exists. It
    /// creates nothing.
    ///
    /// `projects` are the folders that an output may lie below, such as the
    /// collection or the current folder; they may lie behind a link
    /// themselves, and the path may spell them another way. Below the deepest
    /// one above the path, each folder is opened in the one above it, and a
    /// link there is refused with its name. Elsewhere the folder is opened as
    /// it is named. `mode` decides whether paths in error messages are shown
    /// or redacted.
    pub fn open(projects: &[&Path], paths: &[&Path], mode: Paths) -> Result<Outputs, String> {
        Outputs::open_with(projects, paths, mode, &|_, _| Ok(()))
    }

    fn open_with(
        projects: &[&Path],
        paths: &[&Path],
        mode: Paths,
        before: Before,
    ) -> Result<Outputs, String> {
        // Each project is known by the identity of its folder.
        let ids: Vec<FileId> = projects
            .iter()
            .filter_map(|project| Held::open(project).ok()?.id())
            .map(Some)
            .collect();
        let mut starts = Vec::with_capacity(paths.len());
        for path in paths {
            starts.push(Start::open(&ids, path, mode, before)?);
        }
        Ok(Outputs(starts, mode))
    }

    /// Looks at each output through the folder opened for it, in the same
    /// order: its identity and its content, or nothing where it is missing. A
    /// link, a folder or another special file there is an error.
    pub fn look(&self) -> Result<Vec<Found>, String> {
        self.0.iter().map(Start::look).collect()
    }

    /// Looks at each output once more through its open folder, and says which
    /// ones must still be written. An output counts as up to date only if it
    /// still has the same identity and bytes as at the first look and says the
    /// same as `rendered`.
    pub fn changed(
        &self,
        rendered: &[(ArtifactKind, &str)],
        existed: &[Option<FileId>],
        olds: &[Option<Vec<u8>>],
    ) -> Result<Vec<bool>, String> {
        let now = self.look()?;
        let changes = rendered
            .iter()
            .zip(existed)
            .zip(olds)
            .zip(now)
            .map(|((((kind, text), id), old), current)| {
                let is_same = match (old, current) {
                    (Some(old), Some((now_id, now_bytes))) => {
                        Some(now_id) == *id
                            && now_bytes == *old
                            && kind.says_the_same(&now_bytes, text)
                    }
                    _ => false,
                };
                !is_same
            })
            .collect();
        Ok(changes)
    }

    /// Keeps the outputs where `which` holds true, in the same order; the
    /// others are let go, such as the ones that would not change.
    pub fn only(self, which: &[bool]) -> Outputs {
        let kept = self
            .0
            .into_iter()
            .zip(which)
            .filter(|(_, keep)| **keep)
            .map(|(start, _)| start)
            .collect();
        Outputs(kept, self.1)
    }
}

/// The identity and the content of an existing output.
pub type Found = Option<(FileId, Vec<u8>)>;

impl Start {
    fn look(&self) -> Result<Found, String> {
        let Some(name) = self.path.file_name() else {
            return Err(not_a_regular_file(self.mode, &self.path));
        };
        if !self.missing.is_empty() {
            return Ok(None);
        }
        let failed = |e: io::Error| {
            format!(
                "cannot read output {}: {}",
                show_path(self.mode, &self.path),
                folder::cause(e.kind())
            )
        };
        read_at(&self.folder, name, &self.path, self.mode, failed)
    }

    fn open(
        projects: &[FileId],
        path: &Path,
        mode: Paths,
        before: Before,
    ) -> Result<Start, String> {
        let parent = path.parent().unwrap_or(Path::new(""));
        let named = |folder: &Path| -> PathBuf {
            match folder.as_os_str().is_empty() {
                true => PathBuf::from("."),
                false => folder.to_path_buf(),
            }
        };
        // A project is known by the identity of its folder, however the path
        // spells it. Each folder above the output is opened once, from the
        // top, and compared as it is open; that open folder is the one used,
        // whatever a link on the way leads to afterwards. For each project
        // the highest folder that is it counts, so a link below it that
        // leads back into the project is still refused; of these the
        // deepest, which is the last one found.
        let mut found = vec![false; projects.len()];
        let mut start: Option<(&Path, Held)> = None;
        let above: Vec<&Path> = parent.ancestors().collect();
        for folder in above.into_iter().rev() {
            let Ok(held) = Held::open(&named(folder)) else {
                continue;
            };
            let id = held.id();
            let project = projects
                .iter()
                .position(|project| id.is_some() && *project == id);
            if let Some(n) = project.filter(|&n| !found[n]) {
                found[n] = true;
                start = Some((folder, held));
                let _ = before(Moment::Project, folder);
            }
        }
        match start {
            Some((folder, held)) => {
                let below = parent.strip_prefix(folder).unwrap_or(Path::new(""));
                Start::open_below(held, &named(folder), below, path, mode)
            }
            None => Start::open_as_named(path, mode),
        }
    }

    /// From the open folder of `project`, opens each folder of `below` in the
    /// one above it, without following a link.
    fn open_below(
        mut folder: Held,
        project: &Path,
        below: &Path,
        path: &Path,
        mode: Paths,
    ) -> Result<Start, String> {
        use std::path::Component;
        let cannot = |e: &io::Error| cannot_write(mode, path, e);
        // The current folder is not named in a message.
        let mut walked = PathBuf::new();
        if project != Path::new(".") {
            walked.push(project);
        }
        let parts: Vec<OsString> = below
            .components()
            .filter(|part| *part != Component::CurDir)
            .map(|part| part.as_os_str().to_os_string())
            .collect();
        let mut missing = Vec::new();
        for (n, name) in parts.iter().enumerate() {
            walked.push(name);
            match folder.child(name) {
                Ok(child) => folder = child,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    missing = parts[n..].to_vec();
                    break;
                }
                Err(_) if folder.is_link(name) => {
                    return Err(format!(
                        "refusing to write through symbolic link {}",
                        show_path(mode, &walked)
                    ))
                }
                Err(e) => return Err(cannot(&e)),
            }
        }
        Ok(Start {
            folder,
            missing,
            path: path.to_path_buf(),
            mode,
        })
    }

    /// Opens the nearest folder above `path` that exists, as it is named.
    fn open_as_named(path: &Path, mode: Paths) -> Result<Start, String> {
        let cannot = |e: &io::Error| cannot_write(mode, path, e);
        let mut above = path.parent().unwrap_or(Path::new(""));
        let mut missing = Vec::new();
        loop {
            let folder = if above.as_os_str().is_empty() {
                Path::new(".")
            } else {
                above
            };
            match Held::open(folder) {
                Ok(folder) => {
                    missing.reverse();
                    return Ok(Start {
                        folder,
                        missing,
                        path: path.to_path_buf(),
                        mode,
                    });
                }
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    let Some(name) = above.file_name() else {
                        return Err(cannot(&e));
                    };
                    missing.push(name.to_os_string());
                    above = above.parent().unwrap_or(Path::new(""));
                }
                Err(e) => return Err(cannot(&e)),
            }
        }
    }
}

/// Writes generated index artifacts requested via `--output` or `--manifest`,
/// through the folders that `outputs` opened for them, in the same order.
/// Never called by `lore check`, stdout mode, or `lore index --check`.
///
/// `existed` holds the identity of each output that existed before the tree
/// was read. Right before such an output is replaced, `check` gets the bytes
/// that it holds now, read through its open folder, and refuses one that may
/// not be replaced. Exactly these bytes must come out of the exchange.
pub fn write_outputs(
    outputs: Outputs,
    rendered: &[(ArtifactKind, PathBuf, String)],
    existed: &[Option<FileId>],
    check: Check,
) -> Result<(), String> {
    write_outputs_with(outputs, rendered, existed, check, &|_, _| Ok(()))
}

/// A moment right before a step. The tests let something happen there; an
/// error stands for a step that fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moment {
    /// Bytes are written into the temporary output file.
    Write,
    /// A new output gets its name.
    Link,
    /// An existing output and its new content are exchanged.
    Exchange,
    /// What came out of the exchange, and what stands in place, are looked at.
    Look,
    /// A new output that is also the other output loses its name again.
    TakeBack,
    /// That output, moved aside and compared, is removed.
    Remove,
    /// The folder of a project is open and known; the outputs below it are
    /// opened from it.
    Project,
    /// A new output is complete and gets the group of the old one.
    Keep,
}

type Before<'a> = &'a dyn Fn(Moment, &Path) -> io::Result<()>;

/// Refuses an output that may not be replaced, given the bytes it holds now.
type Check<'a> = &'a dyn Fn(ArtifactKind, &Path, &[u8]) -> Result<(), String>;

fn write_outputs_with(
    outputs: Outputs,
    rendered: &[(ArtifactKind, PathBuf, String)],
    existed: &[Option<FileId>],
    check: Check,
    before: Before,
) -> Result<(), String> {
    write_outputs_for(
        Platform::current(),
        outputs,
        rendered,
        existed,
        check,
        before,
    )
}

fn write_outputs_for(
    platform: Platform,
    outputs: Outputs,
    rendered: &[(ArtifactKind, PathBuf, String)],
    existed: &[Option<FileId>],
    check: Check,
    before: Before,
) -> Result<(), String> {
    write_outputs_with_limit(
        platform,
        outputs,
        rendered,
        existed,
        MAX_OUTPUT_BYTES,
        check,
        before,
    )
}

fn write_outputs_with_limit(
    platform: Platform,
    outputs: Outputs,
    rendered: &[(ArtifactKind, PathBuf, String)],
    existed: &[Option<FileId>],
    limit: u64,
    check: Check,
    before: Before,
) -> Result<(), String> {
    check_write_support(platform, WriteKind::IndexOutput).map_err(|stopped| stopped.message())?;
    let mode = outputs.1;
    let is_same = outputs.0.len() == rendered.len()
        && outputs
            .0
            .iter()
            .zip(rendered)
            .all(|(start, (_, path, _))| start.path == *path);
    if !is_same {
        return Err("the outputs are not the ones that were opened".to_string());
    }
    for (_, path, content) in rendered {
        if content.len() as u64 > limit {
            return Err(format!(
                "cannot write output {}: larger than {}. Nothing written.",
                show_path(mode, path),
                format_limit(limit)
            ));
        }
    }
    // Every folder is there before anything is written.
    let mut places = Vec::with_capacity(rendered.len());
    for start in outputs.0 {
        places.push(Place::make(start)?);
    }
    // Every output is complete before the first one is put in place.
    let mut complete = Vec::with_capacity(rendered.len());
    for (place, (_, _, content)) in places.iter().zip(rendered) {
        complete.push(Unplaced::write(place, content, before)?);
    }
    for (n, output) in complete.iter().enumerate() {
        let (kind, _, _) = &rendered[n];
        let place = &places[n];
        let earlier = |error| after_earlier(n, error);
        match (place.kind()?, existed[n]) {
            (None, _) => {
                output.place_new(before).map_err(earlier)?;
                // Two new names that the disk takes for one file.
                for later in &places[n + 1..] {
                    if later.folder.id() == place.folder.id() && later.id() == output.id {
                        let _ = before(Moment::TakeBack, &place.path);
                        return Err(match output.take_back(before) {
                            None => ONE_FILE.to_string(),
                            Some(kept) => format!(
                                "{ONE_FILE}; {} was saved while lore index ran and is kept",
                                show_path(mode, &kept)
                            ),
                        });
                    }
                }
            }
            (Some(_), None) => return Err(earlier(replaced(mode, &place.path))),
            (Some(_), Some(id)) => output.replace(*kind, id, check, before).map_err(earlier)?,
        }
    }
    Ok(())
}

/// The place of an output: its folder, held open, and its name there.
struct Place {
    folder: Held,
    name: OsString,
    path: PathBuf,
    mode: Paths,
}

impl Place {
    /// Makes the folders that are missing below the folder opened at the
    /// start, each one in the one above it, and holds the last one open.
    fn make(start: Start) -> Result<Place, String> {
        let Start {
            mut folder,
            missing,
            path,
            mode,
        } = start;
        let Some(name) = path.file_name() else {
            return Err(not_a_regular_file(mode, &path));
        };
        let name = name.to_os_string();
        for below in &missing {
            folder = folder.folder(below).map_err(|e| {
                let parent = path.parent().unwrap_or(Path::new(""));
                format!(
                    "cannot create output directory {}: {}",
                    show_path(mode, parent),
                    lore_core::folder::cause(e.kind())
                )
            })?;
        }
        Ok(Place {
            folder,
            name,
            path,
            mode,
        })
    }

    /// What is at the place now: nothing, a regular file (`true`), or
    /// something else. A link is not followed.
    fn kind(&self) -> Result<Option<bool>, String> {
        let kind = self.folder.kind(&self.name);
        kind.map_err(|e| cannot_write(self.mode, &self.path, &e))
    }

    /// The identity of the file at the place, if there is one.
    fn id(&self) -> FileId {
        let file = self.folder.open_file(&self.name, false).ok()?;
        file.metadata().ok().and_then(|meta| id_of(&meta))
    }

    /// The regular file at the place, its identity and its content.
    fn read(&self) -> Result<(FileId, Vec<u8>), String> {
        let failed = |e: io::Error| cannot_write(self.mode, &self.path, &e);
        let found = read_at(&self.folder, &self.name, &self.path, self.mode, failed)?;
        found.ok_or_else(|| not_a_regular_file(self.mode, &self.path))
    }

    /// The permissions of the regular file `id` at the place, and what else
    /// of it a new file must keep. Moving a file into place asks nothing of
    /// the file it replaces, so this checks what writing into that file would
    /// have checked.
    fn writable(&self, id: FileId) -> Result<(fs::Permissions, Kept), String> {
        let failed = |e: io::Error| cannot_write(self.mode, &self.path, &e);
        if self.kind()? != Some(true) {
            return Err(not_a_regular_file(self.mode, &self.path));
        }
        let file = self.folder.open_file(&self.name, true).map_err(failed)?;
        let meta = file.metadata().map_err(failed)?;
        if !meta.is_file() {
            return Err(not_a_regular_file(self.mode, &self.path));
        }
        if id_of(&meta) != id {
            return Err(replaced(self.mode, &self.path));
        }
        let kept = kept_of(&file).map_err(failed)?;
        Ok((meta.permissions(), kept))
    }

    /// The permissions that any new file gets in this folder, found out with
    /// a file that goes again at once.
    fn ordinary_permissions(&self) -> Result<fs::Permissions, String> {
        let failed = |e: io::Error| cannot_write(self.mode, &self.path, &e);
        let (name, file) = free_name(|name| self.folder.create(name, false)).map_err(failed)?;
        let permissions = file.metadata().map(|meta| meta.permissions());
        #[cfg(not(unix))]
        drop(file);
        let _ = self.folder.unlink(&name);
        permissions.map_err(failed)
    }
}

/// The regular file `name` in `folder`, its identity and its content; nothing
/// if the name is free. Anything else there is an error.
fn read_at(
    folder: &Held,
    name: &OsStr,
    path: &Path,
    mode: Paths,
    failed: impl Fn(io::Error) -> String,
) -> Result<Found, String> {
    match folder.kind(name).map_err(&failed)? {
        None => return Ok(None),
        Some(false) => return Err(not_a_regular_file(mode, path)),
        Some(true) => {}
    }
    let file = folder.open_file(name, false).map_err(&failed)?;
    let meta = file.metadata().map_err(&failed)?;
    if !meta.is_file() {
        return Err(not_a_regular_file(mode, path));
    }
    let content = read_bounded(&file, MAX_OUTPUT_BYTES).map_err(|e| match e {
        ReadBounded::NotRegular => not_a_regular_file(mode, path),
        ReadBounded::TooLarge { limit, .. } => format!(
            "cannot read output {}: larger than {}. Nothing written.",
            show_path(mode, path),
            format_limit(limit)
        ),
        ReadBounded::Io(e) => failed(e),
    })?;
    Ok(Some((id_of(&meta), content)))
}

/// A finished output under a name of its own in the folder of its place. Only
/// its owner may read it until it takes the permissions of its place.
/// Dropping it removes that name, unless another file has it by now.
struct Unplaced<'a> {
    file: std::cell::RefCell<Option<fs::File>>,
    name: OsString,
    id: FileId,
    place: &'a Place,
    /// What Lore wrote into it.
    written: Vec<u8>,
    /// Set when its name holds a text of another program, which stays.
    is_kept: std::cell::Cell<bool>,
}

impl<'a> Unplaced<'a> {
    fn write(place: &'a Place, content: &str, before: Before) -> Result<Unplaced<'a>, String> {
        let failed = |e: io::Error| cannot_write(place.mode, &place.path, &e);
        let (name, file) = free_name(|name| place.folder.create(name, true)).map_err(failed)?;
        let id = file.metadata().ok().and_then(|meta| id_of(&meta));
        // Put the drop guard in place before the first write so any write or
        // flush failure removes the temporary file.
        let output = Unplaced {
            file: std::cell::RefCell::new(Some(file)),
            name,
            id,
            place,
            written: content.as_bytes().to_vec(),
            is_kept: std::cell::Cell::new(false),
        };
        before(Moment::Write, &place.path).map_err(failed)?;
        {
            let guard = output.file.borrow();
            let mut file = guard
                .as_ref()
                .ok_or_else(|| failed(ErrorKind::Other.into()))?;
            file.write_all(content.as_bytes()).map_err(failed)?;
            file.sync_all().map_err(failed)?;
        }
        Ok(output)
    }

    #[cfg(not(unix))]
    fn close(&self) {
        self.file.borrow_mut().take();
    }

    /// The identity of the file that has the name of this one now.
    fn id_at(&self, name: &OsStr) -> FileId {
        let file = self.place.folder.open_file(name, false).ok()?;
        let meta = file.metadata().ok()?;
        meta.is_file().then(|| id_of(&meta)).flatten()
    }

    /// Puts the output where no file is. A hard link fails if one appeared,
    /// and dropping this then leaves the output its only name.
    fn place_new(&self, before: Before) -> Result<(), String> {
        let place = self.place;
        let given = place.ordinary_permissions();
        given.and_then(|p| self.set_permissions(p))?;
        #[cfg(not(unix))]
        self.close();
        let linked = before(Moment::Link, &place.path)
            .and_then(|()| place.folder.link(&self.name, &place.name));
        match linked {
            Ok(()) => Ok(()),
            Err(_) if place.kind().ok().flatten().is_some() => {
                Err(replaced(place.mode, &place.path))
            }
            // A move would overwrite a file that appears right now.
            Err(e) => Err(format!(
                "{}; a new output needs a disk with hard links, so that no file is overwritten",
                cannot_write(place.mode, &place.path, &e)
            )),
        }
    }

    /// Takes back the name that [`Unplaced::place_new`] gave. The file is
    /// first moved aside and compared there, so a program that saves at the
    /// place meanwhile makes a new file there, which stays. Says where a text
    /// saved into this output is kept; nothing if none is.
    fn take_back(&self, before: Before) -> Option<PathBuf> {
        let place = self.place;
        let folder = &place.folder;
        let aside = match free_name(|name| folder.move_new(&place.name, name)) {
            Ok((name, ())) => name,
            // None has the name by now.
            Err(e) if e.kind() == ErrorKind::NotFound => return None,
            Err(_) => return Some(place.path.clone()),
        };
        let failed = |e: io::Error| cannot_write(place.mode, &place.path, &e);
        let (is_this, is_as_written) =
            match read_at(folder, &aside, &place.path, place.mode, failed) {
                Ok(Some((id, content))) => (id == self.id, content == self.written),
                _ => (false, false),
            };
        let _ = before(Moment::Remove, &place.path);
        if is_this && is_as_written && folder.unlink(&aside).is_ok() {
            return None;
        }
        // A text saved into it, or another file that had the name: it goes
        // back, unless a file has the name by now.
        match folder.move_new(&aside, &place.name) {
            Ok(()) if is_this => Some(place.path.clone()),
            Ok(()) => None,
            Err(_) => Some(place.path.with_file_name(&aside)),
        }
    }

    /// Exchanges the output with the file `id` at its place. This has worked
    /// only if what came out holds the bytes that `check` was given; if not,
    /// it goes back, or both are kept.
    fn replace(
        &self,
        kind: ArtifactKind,
        id: FileId,
        check: Check,
        before: Before,
    ) -> Result<(), String> {
        let place = self.place;
        let path = &place.path;
        let mode = place.mode;
        let (found, content) = place.read()?;
        if found != id {
            return Err(replaced(mode, path));
        }
        check(kind, path, &content)?;
        // The owner may have closed it to others meanwhile.
        let (permissions, old) = place.writable(id)?;
        // The new file keeps the owner and the group of the old one, or the
        // old one stays as it is. Until that holds, only its owner may read
        // it; its rights come last, right before the exchange. An access list
        // is not copied: the group bits can be its mask, so with one the new
        // file could be readable by others for a moment. The old output, and
        // the new file while it is still private, must have none.
        let failed = |e: io::Error| cannot_write(mode, path, &e);
        before(Moment::Keep, path).map_err(failed)?;
        if old.3.is_some() {
            return Err(has_access_list(mode, path));
        }
        {
            let guard = self.file.borrow();
            let file = guard
                .as_ref()
                .ok_or_else(|| failed(ErrorKind::Other.into()))?;
            if kept_of(file).map_err(failed)?.3.is_some() {
                return Err(given_access_list(mode, path));
            }
            let _ = same_group(file, old.2);
            let now = kept_of(file).map_err(failed)?;
            if (now.1, now.2) != (old.1, old.2) {
                return Err(not_kept(mode, path));
            }
        }
        self.set_permissions(permissions)?;
        let matches_old = {
            let guard = self.file.borrow();
            let file = guard
                .as_ref()
                .ok_or_else(|| failed(ErrorKind::Other.into()))?;
            kept_of(file).map_err(failed)? == old
        };
        if !matches_old {
            #[cfg(unix)]
            let _ = self.set_permissions(private());
            return Err(not_kept(mode, path));
        }
        before(Moment::Exchange, path)
            .and_then(|()| place.folder.exchange(&self.name, &place.name))
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => replaced(mode, path),
                ErrorKind::Unsupported | ErrorKind::InvalidInput => format!(
                    "{}; the disk cannot exchange two files in one step, so a text \
                     saved meanwhile could be lost",
                    cannot_write(mode, path, &e)
                ),
                _ => cannot_write(mode, path, &e),
            })?;
        let holds = |name: &OsStr, content: &[u8]| {
            // Never read more than `MAX_OUTPUT_BYTES` (plus one probe byte)
            // during rollback comparison; if comparison is impossible, return
            // `false` so both files stay preserved on disk.
            if content.len() as u64 > MAX_OUTPUT_BYTES {
                return false;
            }
            place
                .folder
                .open_file(name, false)
                .ok()
                .and_then(|file| read_bounded(&file, content.len() as u64).ok())
                .is_some_and(|now| now == content)
        };
        // Rights, owner, group or access list given after the check count as
        // a change too: the old file goes back.
        let is_kept_as_read = |name: &OsStr| {
            let file = place.folder.open_file(name, false);
            file.and_then(|file| kept_of(&file))
                .is_ok_and(|now| now == old)
        };
        let is_as_read =
            |name: &OsStr| self.id_at(name) == id && holds(name, &content) && is_kept_as_read(name);
        // Both sides count: what came out must be the old output as it was
        // read, and the place must hold the new one. Only then does the old
        // one go.
        let _ = before(Moment::Look, path);
        let is_new_in_place = || self.id_at(&place.name) == self.id;
        let came_out = self.id_at(&self.name);
        let is_old_out = is_as_read(&self.name);
        if is_old_out && is_new_in_place() {
            let _ = place.folder.unlink(&self.name);
            return Ok(());
        }
        // Somebody saved there meanwhile: what came out goes back, if the
        // place still holds the new output. Then both sides are looked at
        // again. The new output goes only if it holds what Lore wrote: a
        // program may have saved into it while it had the name.
        if !is_old_out
            && is_new_in_place()
            && place.folder.exchange(&self.name, &place.name).is_ok()
            && self.id_at(&place.name) == came_out
            && self.id_at(&self.name) == self.id
            && holds(&self.name, &self.written)
        {
            return Err(replaced(mode, path));
        }
        // Anything else: nothing more is moved or removed.
        let kept = place.path.with_file_name(&self.name);
        self.is_kept.set(true);
        Err(format!(
            "{} Nothing written; both files are kept: {} and {}. Run again.",
            changed(mode, path),
            show_path(mode, path),
            show_path(mode, &kept)
        ))
    }

    fn set_permissions(&self, permissions: fs::Permissions) -> Result<(), String> {
        let guard = self.file.borrow();
        let file = guard.as_ref().ok_or_else(|| {
            cannot_write(self.place.mode, &self.place.path, &ErrorKind::Other.into())
        })?;
        let given = file.set_permissions(permissions);
        given.map_err(|e| cannot_write(self.place.mode, &self.place.path, &e))
    }
}

impl Drop for Unplaced<'_> {
    fn drop(&mut self) {
        #[cfg(not(unix))]
        self.close();
        if !self.is_kept.get() && self.id_at(&self.name) == self.id {
            let _ = self.place.folder.unlink(&self.name);
        }
    }
}

/// Calls `make` with one name after the other until one is free. `make` must
/// fail if the name exists.
fn free_name<T>(make: impl Fn(&OsStr) -> io::Result<T>) -> io::Result<(OsString, T)> {
    let mut n = 0;
    loop {
        let name = OsString::from(format!(".lore-index-{}-{n}.tmp", std::process::id()));
        match make(&name) {
            Ok(made) => return Ok((name, made)),
            // An interrupted run with the same process number left it.
            Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// An open folder. Each name counts from it, and no link is followed.
#[cfg(unix)]
struct Held(std::os::fd::OwnedFd);

#[cfg(unix)]
impl Held {
    fn open(path: &Path) -> io::Result<Held> {
        use rustix::fs::{openat, Mode, OFlags, CWD};
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        Ok(Held(openat(CWD, path, flags, Mode::empty())?))
    }

    fn id(&self) -> FileId {
        let folder = fs::File::from(self.0.try_clone().ok()?);
        folder.metadata().ok().and_then(|meta| id_of(&meta))
    }

    /// The existing folder `name` in this one, opened without following a
    /// link.
    fn child(&self, name: &OsStr) -> io::Result<Held> {
        use rustix::fs::{openat, Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        Ok(Held(openat(&self.0, name, flags, Mode::empty())?))
    }

    fn is_link(&self, name: &OsStr) -> bool {
        use rustix::fs::{statat, AtFlags, FileType};
        statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::Symlink)
    }

    /// The folder `name` in this one, made if it is missing, and opened
    /// without following a link.
    fn folder(&self, name: &OsStr) -> io::Result<Held> {
        use rustix::fs::{mkdirat, openat, Mode, OFlags};
        match mkdirat(&self.0, name, Mode::RWXU | Mode::RWXG | Mode::RWXO) {
            Ok(()) | Err(rustix::io::Errno::EXIST) => {}
            Err(e) => return Err(e.into()),
        }
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        Ok(Held(openat(&self.0, name, flags, Mode::empty())?))
    }

    fn kind(&self, name: &OsStr) -> io::Result<Option<bool>> {
        use rustix::fs::{statat, AtFlags, FileType};
        match statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => Ok(Some(
                FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile,
            )),
            Err(rustix::io::Errno::NOENT) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Opens a file without following a link, and without waiting for the
    /// writer of a pipe.
    fn open_file(&self, name: &OsStr, to_write: bool) -> io::Result<fs::File> {
        use rustix::fs::{openat, Mode, OFlags};
        let access = if to_write {
            OFlags::WRONLY
        } else {
            OFlags::RDONLY
        };
        let flags = access | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        Ok(fs::File::from(openat(&self.0, name, flags, Mode::empty())?))
    }

    /// Makes a new file; fails if the name exists, also as a link.
    fn create(&self, name: &OsStr, is_private: bool) -> io::Result<fs::File> {
        use rustix::fs::{openat, Mode, OFlags};
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
        let mut mode = Mode::RUSR | Mode::WUSR;
        if !is_private {
            mode |= Mode::RGRP | Mode::WGRP | Mode::ROTH | Mode::WOTH;
        }
        let flags = flags | OFlags::CLOEXEC;
        Ok(fs::File::from(openat(&self.0, name, flags, mode)?))
    }

    /// Gives the file `from` the name `to` as well; fails if `to` exists.
    fn link(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        use rustix::fs::{linkat, AtFlags};
        Ok(linkat(&self.0, from, &self.0, to, AtFlags::empty())?)
    }

    /// Each of the two files gets the name of the other one, in one step.
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    fn exchange(&self, one: &OsStr, other: &OsStr) -> io::Result<()> {
        use rustix::fs::{renameat_with, RenameFlags};
        Ok(renameat_with(
            &self.0,
            one,
            &self.0,
            other,
            RenameFlags::EXCHANGE,
        )?)
    }

    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    fn exchange(&self, _one: &OsStr, _other: &OsStr) -> io::Result<()> {
        Err(ErrorKind::Unsupported.into())
    }

    /// Gives the file `from` the name `to` instead; fails if `to` exists.
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    fn move_new(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        use rustix::fs::{renameat_with, RenameFlags};
        Ok(renameat_with(
            &self.0,
            from,
            &self.0,
            to,
            RenameFlags::NOREPLACE,
        )?)
    }

    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    fn move_new(&self, _from: &OsStr, _to: &OsStr) -> io::Result<()> {
        Err(ErrorKind::Unsupported.into())
    }

    fn unlink(&self, name: &OsStr) -> io::Result<()> {
        use rustix::fs::{unlinkat, AtFlags};
        Ok(unlinkat(&self.0, name, AtFlags::empty())?)
    }
}

/// Elsewhere Lore has no handle of a folder and goes by its path. It can make
/// new outputs there, and refuses to replace one, as it has no exchange.
#[cfg(not(unix))]
struct Held(PathBuf);

#[cfg(not(unix))]
impl Held {
    fn open(path: &Path) -> io::Result<Held> {
        let path = path.canonicalize()?;
        if !path.is_dir() {
            return Err(ErrorKind::NotADirectory.into());
        }
        Ok(Held(path))
    }

    fn id(&self) -> FileId {
        file_id(&self.0)
    }

    fn child(&self, name: &OsStr) -> io::Result<Held> {
        let path = self.0.join(name);
        if path.symlink_metadata()?.is_symlink() {
            return Err(ErrorKind::InvalidInput.into());
        }
        Held::open(&path)
    }

    fn is_link(&self, name: &OsStr) -> bool {
        let meta = self.0.join(name).symlink_metadata();
        meta.is_ok_and(|meta| meta.is_symlink())
    }

    fn folder(&self, name: &OsStr) -> io::Result<Held> {
        let path = self.0.join(name);
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        if path.symlink_metadata()?.is_symlink() {
            return Err(ErrorKind::InvalidInput.into());
        }
        Held::open(&path)
    }

    fn kind(&self, name: &OsStr) -> io::Result<Option<bool>> {
        match self.0.join(name).symlink_metadata() {
            Ok(meta) => Ok(Some(meta.is_file())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn open_file(&self, name: &OsStr, to_write: bool) -> io::Result<fs::File> {
        let path = self.0.join(name);
        if path.symlink_metadata()?.is_symlink() {
            return Err(ErrorKind::InvalidInput.into());
        }
        fs::OpenOptions::new()
            .read(!to_write)
            .write(to_write)
            .open(path)
    }

    fn create(&self, name: &OsStr, is_private: bool) -> io::Result<fs::File> {
        if is_private {
            return Err(ErrorKind::Unsupported.into());
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true).open(self.0.join(name))
    }

    fn link(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        fs::hard_link(self.0.join(from), self.0.join(to))
    }

    fn exchange(&self, _one: &OsStr, _other: &OsStr) -> io::Result<()> {
        Err(ErrorKind::Unsupported.into())
    }

    fn move_new(&self, _from: &OsStr, _to: &OsStr) -> io::Result<()> {
        Err(ErrorKind::Unsupported.into())
    }

    fn unlink(&self, name: &OsStr) -> io::Result<()> {
        fs::remove_file(self.0.join(name))
    }
}

fn show_path(mode: Paths, path: &Path) -> String {
    match mode {
        Paths::Revealed => show_native_path(Paths::Revealed, path),
        Paths::Redacted => show_target(Paths::Redacted, path),
    }
}

fn not_a_regular_file(mode: Paths, path: &Path) -> String {
    format!("output {} is not a regular file", show_path(mode, path))
}

fn replaced(mode: Paths, place: &Path) -> String {
    format!("{} {NOTHING_WRITTEN}", changed(mode, place))
}

fn changed(mode: Paths, place: &Path) -> String {
    format!("{} changed since this run began.", show_path(mode, place))
}

const NOTHING_WRITTEN: &str = "Nothing written. Run again.";

/// Says so when the output before this one is in its place already.
fn after_earlier(n: usize, error: String) -> String {
    match error.strip_suffix(NOTHING_WRITTEN) {
        Some(start) if n > 0 && start.ends_with("changed since this run began. ") => {
            format!("{start}Only the file before it was written. Run again.")
        }
        _ => error,
    }
}

/// The rights of a new file that only its owner may read and write.
#[cfg(unix)]
fn private() -> fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    fs::Permissions::from_mode(0o600)
}

fn has_access_list(mode: Paths, path: &Path) -> String {
    format!(
        "{} has an access list, and Lore does not replace such an output. Nothing \
         written. Remove the access list or the output, then run again.",
        show_path(mode, path)
    )
}

fn given_access_list(mode: Paths, path: &Path) -> String {
    let folder = path.parent().unwrap_or(Path::new("."));
    format!(
        "{} gives every new file an access list, and Lore does not replace an output \
         there. Nothing written. Remove the default access list of the folder or the \
         output, then run again.",
        show_path(mode, folder)
    )
}

fn not_kept(mode: Paths, path: &Path) -> String {
    format!(
        "{} has an owner, group or access list that Lore cannot give a new file. \
         Nothing written. Write it by hand, or give it rights Lore can keep.",
        show_path(mode, path)
    )
}

/// What of a file besides its content a new output in its place keeps: its
/// rights, its owner and group, and on Linux its access list. A file has an
/// access list only when it says more than its rights.
type Kept = (u32, u32, u32, Option<Vec<u8>>);

#[cfg(unix)]
fn kept_of(file: &fs::File) -> io::Result<Kept> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    Ok((meta.mode(), meta.uid(), meta.gid(), access_list(file)?))
}

#[cfg(not(unix))]
fn kept_of(_: &fs::File) -> io::Result<Kept> {
    Ok((0, 0, 0, None))
}

#[cfg(target_os = "linux")]
fn access_list(file: &fs::File) -> io::Result<Option<Vec<u8>>> {
    use rustix::fs::fgetxattr;
    use rustix::io::Errno;
    let mut value = vec![0u8; 64 * 1024];
    match fgetxattr(file, "system.posix_acl_access", &mut value[..]) {
        Ok(length) => {
            value.truncate(length);
            Ok(Some(value))
        }
        Err(Errno::NODATA) | Err(Errno::NOTSUP) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Elsewhere the access list is not read: a named limit.
#[cfg(all(unix, not(target_os = "linux")))]
fn access_list(_: &fs::File) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
}

/// Gives the new file the group `gid`, if it has another one. Whether that
/// worked is seen when the file is compared with the old one.
#[cfg(unix)]
fn same_group(file: &fs::File, gid: u32) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if file.metadata()?.gid() == gid {
        return Ok(());
    }
    let group = rustix::fs::Gid::from_raw(gid);
    Ok(rustix::fs::fchown(file, None, Some(group))?)
}

#[cfg(not(unix))]
fn same_group(_: &fs::File, _: u32) -> io::Result<()> {
    Ok(())
}

fn cannot_write(mode: Paths, path: &Path, error: &io::Error) -> String {
    format!(
        "cannot write output {}: {}",
        show_path(mode, path),
        folder::cause(error.kind())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test, removed at its end.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("lore-{name}-{}-{n}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir(&folder).unwrap(); // fails if the folder exists
            Scratch(folder.canonicalize().unwrap())
        }

        fn names(&self, folder: &str) -> Vec<String> {
            let entries = fs::read_dir(self.0.join(folder)).unwrap();
            let mut names: Vec<_> = entries
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn output(kind: ArtifactKind, path: &Path) -> (ArtifactKind, PathBuf, String) {
        (kind, path.to_path_buf(), "generated\n".to_string())
    }

    fn any(_: ArtifactKind, _: &Path, _: &[u8]) -> Result<(), String> {
        Ok(())
    }

    /// The folders of these outputs, as `lore index` opens them at its first
    /// look.
    fn opened(rendered: &[(ArtifactKind, PathBuf, String)]) -> Outputs {
        let paths: Vec<&Path> = rendered.iter().map(|(_, path, _)| path.as_path()).collect();
        // As in a run, each project folder exists.
        let projects: Vec<&Path> = paths
            .iter()
            .filter_map(|path| path.ancestors().skip(1).find(|folder| folder.is_dir()))
            .collect();
        Outputs::open(&projects, &paths, Paths::Revealed).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_new_output_is_refused_on_a_disk_that_cannot_link() {
        let scratch = Scratch::new("cannot-link");
        let place = scratch.0.join("index.md");
        let cannot_link = |moment, _: &Path| match moment {
            Moment::Link => Err(ErrorKind::Unsupported.into()),
            Moment::Write | Moment::Exchange | Moment::Look | Moment::TakeBack | Moment::Remove => {
                Ok(())
            }
            Moment::Project | Moment::Keep => Ok(()),
        };
        let rendered = [output(ArtifactKind::Markdown, &place)];
        let result = write_outputs_with(opened(&rendered), &rendered, &[None], &any, &cannot_link);
        assert_eq!(scratch.names(""), Vec::<String>::new(), "a file was left");
        assert!(result.unwrap_err().contains("hard links"));
    }

    /// The old output belongs to another group of the user than a new file
    /// gets. The new output keeps that group.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_replaced_output_keeps_the_group_of_the_old_one() {
        use std::os::unix::fs::MetadataExt;
        let scratch = Scratch::new("outputs-group");
        let index = scratch.0.join("index.md");
        fs::write(&index, "old\n").unwrap();
        let ordinary = fs::metadata(&index).unwrap().gid();
        let listed = std::process::Command::new("id").arg("-G").output().unwrap();
        let groups = String::from_utf8(listed.stdout).unwrap();
        let other = groups
            .split_whitespace()
            .filter_map(|group| group.parse::<u32>().ok())
            .find(|group| *group != ordinary);
        let Some(other) = other else {
            eprintln!("the user has one group only; nothing to compare");
            return;
        };
        std::os::unix::fs::chown(&index, None, Some(other)).unwrap();
        let rendered = [output(ArtifactKind::Markdown, &index)];
        let existed = [Some(file_id(&index))];
        let calm = |_, _: &Path| Ok(());
        write_outputs_with(opened(&rendered), &rendered, &existed, &any, &calm).unwrap();
        assert_eq!(fs::read_to_string(&index).unwrap(), "generated\n");
        assert_eq!(fs::metadata(&index).unwrap().gid(), other);
        assert_eq!(scratch.names(""), ["index.md"]);
    }

    /// An output with an access list, or in a folder that gives every new file
    /// one, is not replaced: the old one stays as it was.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_output_with_an_access_list_is_not_replaced() {
        use std::os::unix::fs::MetadataExt;
        use std::process::Command;
        let scratch = Scratch::new("outputs-access-list");
        let uid = fs::metadata(&scratch.0).unwrap().uid();
        let entry = format!("u:{uid}:r");
        let run = |name: &str, args: &[&str], target: &Path| {
            let index = scratch.0.join(name).join("index.md");
            fs::create_dir_all(index.parent().unwrap()).unwrap();
            fs::write(&index, "old\n").unwrap();
            let given = Command::new("setfacl").args(args).arg(target).status();
            if !given.is_ok_and(|status| status.success()) {
                return None;
            }
            let rendered = [output(ArtifactKind::Markdown, &index)];
            let existed = [Some(file_id(&index))];
            let calm = |_, _: &Path| Ok(());
            let result = write_outputs_with(opened(&rendered), &rendered, &existed, &any, &calm);
            assert_eq!(fs::read_to_string(&index).unwrap(), "old\n");
            assert_eq!(scratch.names(name), ["index.md"]);
            Some(result.unwrap_err())
        };
        let own = scratch.0.join("own/index.md");
        match run("own", &["-m", &entry], &own) {
            Some(error) => assert!(error.contains("has an access list"), "{error}"),
            None => eprintln!("setfacl is missing or not allowed here; nothing to compare"),
        }
        let folder = scratch.0.join("given");
        if let Some(error) = run("given", &["-d", "-m", &entry], &folder) {
            assert!(
                error.contains("gives every new file an access list"),
                "{error}"
            );
        }
    }

    /// Until the new output has the group of the old one and is compared,
    /// nobody but its owner may read it.
    #[cfg(unix)]
    #[test]
    fn a_new_output_is_private_until_it_is_compared() {
        use std::cell::Cell;
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("outputs-private");
        let index = scratch.0.join("index.md");
        fs::write(&index, "old\n").unwrap();
        fs::set_permissions(&index, fs::Permissions::from_mode(0o644)).unwrap();
        let seen = Cell::new(None);
        let look = |moment, _: &Path| {
            if moment == Moment::Keep {
                for entry in fs::read_dir(&scratch.0)? {
                    let entry = entry?;
                    if entry.file_name() != "index.md" {
                        seen.set(Some(entry.metadata()?.permissions().mode() & 0o777));
                    }
                }
            }
            Ok(())
        };
        let rendered = [output(ArtifactKind::Markdown, &index)];
        let existed = [Some(file_id(&index))];
        write_outputs_with(opened(&rendered), &rendered, &existed, &any, &look).unwrap();
        assert_eq!(seen.get(), Some(0o600));
        let mode = fs::metadata(&index).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);
        assert_eq!(fs::read_to_string(&index).unwrap(), "generated\n");
    }

    /// While the run goes on, somebody saves the existing output, or looks
    /// whether a new output has its name before its content is complete.
    #[cfg(unix)]
    #[test]
    fn an_output_lands_in_its_opened_folder_and_never_over_a_save() {
        use std::cell::RefCell;
        let scratch = Scratch::new("outputs-meanwhile");
        let generated = "<!-- generated -->\n";

        // A save right before the exchange comes back in place.
        let index = scratch.0.join("index.md");
        fs::write(&index, generated).unwrap();
        let saved = |moment, _: &Path| {
            if moment == Moment::Exchange {
                fs::write(scratch.0.join("draft"), "saved meanwhile\n")?;
                fs::rename(scratch.0.join("draft"), &index)?;
            }
            Ok(())
        };
        let rendered = [output(ArtifactKind::Markdown, &index)];
        let existed = [Some(file_id(&index))];
        let result = write_outputs_with(opened(&rendered), &rendered, &existed, &any, &saved);
        assert_eq!(fs::read_to_string(&index).unwrap(), "saved meanwhile\n");
        assert!(result
            .unwrap_err()
            .contains("changed since this run began. Nothing written."));
        assert_eq!(scratch.names(""), ["index.md"]);

        // No empty file stands at the name before the content is done.
        let manifest = scratch.0.join("manifest.json");
        let seen_early = RefCell::new(Vec::new());
        let looked = |moment, path: &Path| {
            if moment == Moment::Link {
                seen_early
                    .borrow_mut()
                    .push(path.symlink_metadata().is_ok());
            }
            Ok(())
        };
        let rendered = [output(ArtifactKind::Manifest, &manifest)];
        write_outputs_with(opened(&rendered), &rendered, &[None], &any, &looked).unwrap();
        assert_eq!(*seen_early.borrow(), [false]);
    }

    /// Somebody puts a file of their own in place right after the exchange.
    /// The old output that came out is not removed: both are kept and named.
    #[cfg(unix)]
    #[test]
    fn after_the_exchange_both_sides_are_looked_at_before_the_old_output_goes() {
        let scratch = Scratch::new("outputs-both-sides");
        let generated = "<!-- generated -->\n";
        let index = scratch.0.join("index.md");
        fs::write(&index, generated).unwrap();
        let put_in_place = |moment, _: &Path| {
            if moment == Moment::Look {
                fs::write(scratch.0.join("draft"), "of another program\n")?;
                fs::rename(scratch.0.join("draft"), &index)?;
            }
            Ok(())
        };
        let rendered = [output(ArtifactKind::Markdown, &index)];
        let existed = [Some(file_id(&index))];
        let result =
            write_outputs_with(opened(&rendered), &rendered, &existed, &any, &put_in_place);
        let error = result.unwrap_err();
        assert!(error.contains("both files are kept"), "{error}");
        assert_eq!(fs::read_to_string(&index).unwrap(), "of another program\n");
        let names = scratch.names("");
        let kept: Vec<_> = names.iter().filter(|name| name.ends_with(".tmp")).collect();
        assert_eq!(kept.len(), 1, "{names:?}");
        let old = fs::read_to_string(scratch.0.join(kept[0])).unwrap();
        assert_eq!(old, generated);
        assert!(error.contains(kept[0].as_str()), "{error}");
    }

    /// The way back removes the new output only if it holds what Lore wrote.
    /// Here a program saves into the old output before the exchange, and once
    /// more into the new one while it has the name: both saves stay.
    #[cfg(unix)]
    #[test]
    fn the_way_back_keeps_a_save_made_into_the_new_output() {
        let scratch = Scratch::new("outputs-way-back");
        let index = scratch.0.join("index.md");
        fs::write(&index, "<!-- generated -->\n").unwrap();
        let saved = |moment, _: &Path| match moment {
            Moment::Exchange => fs::write(&index, "first save\n"),
            Moment::Look => fs::write(&index, "second save\n"),
            Moment::Write
            | Moment::Link
            | Moment::TakeBack
            | Moment::Remove
            | Moment::Project
            | Moment::Keep => Ok(()),
        };
        let rendered = [output(ArtifactKind::Markdown, &index)];
        let existed = [Some(file_id(&index))];
        let result = write_outputs_with(opened(&rendered), &rendered, &existed, &any, &saved);
        let error = result.unwrap_err();
        assert!(error.contains("both files are kept"), "{error}");
        assert_eq!(fs::read_to_string(&index).unwrap(), "first save\n");
        let names = scratch.names("");
        let kept: Vec<_> = names.iter().filter(|name| name.ends_with(".tmp")).collect();
        assert_eq!(kept.len(), 1, "{names:?}");
        let second = fs::read_to_string(scratch.0.join(kept[0])).unwrap();
        assert_eq!(second, "second save\n");
        assert!(error.contains(kept[0].as_str()), "{error}");
    }

    /// Two outputs that the disk takes for one file: the name goes again, but
    /// not a text that a program saved into the file meanwhile. It stays,
    /// and the message names it.
    #[cfg(unix)]
    #[test]
    fn a_save_into_an_output_that_is_both_outputs_stays() {
        let scratch = Scratch::new("outputs-one-file-saved");
        let index = scratch.0.join("index.md");
        let saved = |moment, _: &Path| match moment {
            Moment::TakeBack => fs::write(&index, "saved meanwhile\n"),
            _ => Ok(()),
        };
        let rendered = [
            output(ArtifactKind::Markdown, &index),
            output(ArtifactKind::Manifest, &index),
        ];
        let result = write_outputs_with(opened(&rendered), &rendered, &[None, None], &any, &saved);
        let error = result.unwrap_err();
        assert!(error.starts_with(ONE_FILE), "{error}");
        assert!(
            error.contains(&show_path(Paths::Revealed, &index)),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&index).unwrap(), "saved meanwhile\n");
        assert_eq!(scratch.names(""), ["index.md"]);
    }

    /// A program that saves at the place between the comparison and the
    /// removal, as editors do with a new file and a rename, keeps its text:
    /// what goes is the output that was compared, under a name of its own.
    #[cfg(unix)]
    #[test]
    fn a_save_between_the_comparison_and_the_removal_stays() {
        let scratch = Scratch::new("outputs-one-file-removal");
        let index = scratch.0.join("index.md");
        let fresh = scratch.0.join("editor.tmp");
        let saved = |moment, _: &Path| match moment {
            Moment::Remove => {
                fs::write(&fresh, "saved meanwhile\n")?;
                fs::rename(&fresh, &index)
            }
            _ => Ok(()),
        };
        let rendered = [
            output(ArtifactKind::Markdown, &index),
            output(ArtifactKind::Manifest, &index),
        ];
        let result = write_outputs_with(opened(&rendered), &rendered, &[None, None], &any, &saved);
        assert_eq!(result.unwrap_err(), ONE_FILE);
        assert_eq!(fs::read_to_string(&index).unwrap(), "saved meanwhile\n");
        assert_eq!(scratch.names(""), ["index.md"]);
    }

    /// The first look goes through the folders opened for the outputs. A
    /// folder exchanged for a link before it changes nothing: the look sees
    /// the output in the folder that was opened, never the file behind the
    /// link.
    #[cfg(unix)]
    #[test]
    fn the_first_look_goes_through_the_opened_folders() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::new("outputs-look");
        fs::create_dir(scratch.0.join("out")).unwrap();
        fs::create_dir(scratch.0.join("elsewhere")).unwrap();
        let index = scratch.0.join("out/index.md");
        let manifest = scratch.0.join("out/new/manifest.json");
        fs::write(&index, "<!-- generated -->\n").unwrap();
        fs::write(scratch.0.join("elsewhere/index.md"), "my notes\n").unwrap();
        let outputs = Outputs::open(&[&scratch.0], &[&index, &manifest], Paths::Revealed).unwrap();
        fs::rename(scratch.0.join("out"), scratch.0.join("out-old")).unwrap();
        symlink(scratch.0.join("elsewhere"), scratch.0.join("out")).unwrap();
        let found = outputs.look().unwrap();
        let opened = scratch.0.join("out-old/index.md");
        let expected = (file_id(&opened), b"<!-- generated -->\n".to_vec());
        assert_eq!(found, [Some(expected), None]);
    }

    /// The folders are opened at the first look. A folder exchanged for a link
    /// after that gets nothing behind the link: the output and a folder still
    /// to make land in the folder that was opened.
    #[cfg(unix)]
    #[test]
    fn outputs_are_written_through_the_folders_opened_at_the_first_look() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::new("outputs-first-look");
        fs::create_dir(scratch.0.join("out")).unwrap();
        fs::create_dir(scratch.0.join("elsewhere")).unwrap();
        let index = scratch.0.join("out/index.md");
        let manifest = scratch.0.join("out/new/manifest.json");
        let rendered = [
            output(ArtifactKind::Markdown, &index),
            output(ArtifactKind::Manifest, &manifest),
        ];
        let outputs = opened(&rendered);
        // Between the first look and the writing.
        fs::rename(scratch.0.join("out"), scratch.0.join("out-old")).unwrap();
        symlink(scratch.0.join("elsewhere"), scratch.0.join("out")).unwrap();
        write_outputs_with(outputs, &rendered, &[None, None], &any, &|_, _| Ok(())).unwrap();
        assert_eq!(scratch.names("elsewhere"), Vec::<String>::new());
        assert_eq!(scratch.names("out-old"), ["index.md", "new"]);
        assert_eq!(scratch.names("out-old/new"), ["manifest.json"]);
    }

    /// The link through which the path names the project is pointed elsewhere
    /// right after the project was found. The outputs still land in the
    /// project: its folder was opened once and is used as it was opened.
    #[cfg(unix)]
    #[test]
    fn a_link_to_the_project_pointed_elsewhere_after_it_was_found_changes_nothing() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::new("outputs-project-link");
        fs::create_dir(scratch.0.join("project")).unwrap();
        fs::create_dir(scratch.0.join("elsewhere")).unwrap();
        let alias = scratch.0.join("alias");
        symlink(scratch.0.join("project"), &alias).unwrap();
        let index = alias.join("out/index.md");
        let rendered = [output(ArtifactKind::Markdown, &index)];
        let pointed = std::cell::Cell::new(false);
        let elsewhere = |moment, _: &Path| {
            if moment == Moment::Project && !pointed.replace(true) {
                fs::remove_file(&alias)?;
                symlink(scratch.0.join("elsewhere"), &alias)?;
            }
            Ok(())
        };
        let project = scratch.0.join("project");
        let outputs = Outputs::open_with(
            &[project.as_path()],
            &[index.as_path()],
            Paths::Revealed,
            &elsewhere,
        );
        let outputs = outputs.unwrap();
        assert!(pointed.get());
        write_outputs_with(outputs, &rendered, &[None], &any, &|_, _| Ok(())).unwrap();
        assert_eq!(scratch.names("elsewhere"), Vec::<String>::new());
        assert_eq!(scratch.names("project/out"), ["index.md"]);
    }

    /// If writing into the temporary output fails before it is placed, the
    /// drop guard removes the temporary file so nothing is left behind.
    #[cfg(unix)]
    #[test]
    fn a_failed_write_into_the_temporary_output_leaves_no_file() {
        let scratch = Scratch::new("outputs-write-guard");
        let place = scratch.0.join("index.md");
        let rendered = [output(ArtifactKind::Markdown, &place)];
        let fail_write = |moment, _: &Path| match moment {
            Moment::Write => Err(ErrorKind::StorageFull.into()),
            _ => Ok(()),
        };
        let result = write_outputs_with(opened(&rendered), &rendered, &[None], &any, &fail_write);
        assert!(result.is_err());
        assert_eq!(
            scratch.names(""),
            Vec::<String>::new(),
            "temporary file leaked on write error"
        );
    }

    fn tree_snapshot(root: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
        fn collect(
            base: &Path,
            dir: &Path,
            out: &mut std::collections::BTreeMap<PathBuf, Option<Vec<u8>>>,
        ) {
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
        let mut out = std::collections::BTreeMap::new();
        collect(root, root, &mut out);
        out
    }

    #[test]
    fn windows_index_output_is_refused_before_any_folder_or_file_is_made() {
        let scratch = Scratch::new("outputs-windows-refusal");
        let existing = scratch.0.join("existing.md");
        fs::write(&existing, "<!-- generated -->\n").unwrap();
        let nested_new = scratch.0.join("missing/index.md");
        let before = tree_snapshot(&scratch.0);

        let new_rendered = [output(ArtifactKind::Markdown, &nested_new)];
        let err = write_outputs_for(
            Platform::Windows,
            opened(&new_rendered),
            &new_rendered,
            &[None],
            &any,
            &|_, _| Ok(()),
        )
        .unwrap_err();
        assert!(
            err.contains("not supported on Windows in Lore 0.1.0"),
            "{err}"
        );
        assert_eq!(before, tree_snapshot(&scratch.0));

        let old_rendered = [output(ArtifactKind::Markdown, &existing)];
        let err = write_outputs_for(
            Platform::Windows,
            opened(&old_rendered),
            &old_rendered,
            &[Some(file_id(&existing))],
            &any,
            &|_, _| Ok(()),
        )
        .unwrap_err();
        assert!(
            err.contains("not supported on Windows in Lore 0.1.0"),
            "{err}"
        );
        assert_eq!(before, tree_snapshot(&scratch.0));
    }

    #[cfg(windows)]
    #[test]
    fn windows_write_outputs_refuses_new_and_existing_outputs() {
        let scratch = Scratch::new("outputs-windows-live");
        let nested_new = scratch.0.join("missing/index.md");
        let before = tree_snapshot(&scratch.0);
        let rendered = [output(ArtifactKind::Markdown, &nested_new)];
        let err = write_outputs(opened(&rendered), &rendered, &[None], &any).unwrap_err();
        assert!(
            err.contains("not supported on Windows in Lore 0.1.0"),
            "{err}"
        );
        assert_eq!(before, tree_snapshot(&scratch.0));
    }

    #[test]
    fn writer_messages_hide_home_user_name_in_output_path() {
        for raw in [
            "/Users/loretestuser/out/index.md",
            "/home/loretestuser/out/index.md",
        ] {
            let path = Path::new(raw);
            let shown = show_path(Paths::Revealed, path);
            assert!(!shown.contains("loretestuser"), "{raw} -> {shown}");
            assert!(shown.contains("[hidden]"), "{raw} -> {shown}");
            let msg = not_a_regular_file(Paths::Revealed, path);
            assert!(!msg.contains("loretestuser"), "{raw} -> {msg}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_oversized_rendered_output_keeps_the_old_one_and_makes_no_folder_or_temp() {
        let scratch = Scratch::new("outputs-oversized-rendered");
        let existing = scratch.0.join("index.md");
        fs::write(&existing, "old good index\n").unwrap();
        let nested = scratch.0.join("missing/sub/manifest.json");
        let rendered = [
            (
                ArtifactKind::Markdown,
                existing.clone(),
                "0123456789abcdef0123456789abcdef".to_string(),
            ),
            (ArtifactKind::Manifest, nested.clone(), "small".to_string()),
        ];
        let err = write_outputs_with_limit(
            Platform::current(),
            opened(&rendered),
            &rendered,
            &[Some(file_id(&existing)), None],
            16,
            &any,
            &|_, _| Ok(()),
        )
        .unwrap_err();
        assert!(err.contains("larger than"), "{err}");
        assert_eq!(fs::read_to_string(&existing).unwrap(), "old good index\n");
        assert!(!scratch.0.join("missing").exists());
        assert_eq!(scratch.names(""), ["index.md"]);
    }
}
