//! Writes the files of `lore index`. No other code of the command line
//! creates, changes or removes a file, and `tests/standalone.rs` checks that.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use lore_core::index::resolve_location;
use lore_core::ArtifactKind;

pub const ONE_FILE: &str = "--output and --manifest must be different files";

/// Whether two paths lead to one place or to one existing file. It does not
/// compare spellings: whether two new names are one file is only known once
/// one of them exists.
pub fn is_same_file(a: &Path, b: &Path) -> bool {
    let place = |p: &Path| resolve_location(p).unwrap_or_else(|| p.to_path_buf());
    place(a) == place(b) || file_id(a).is_some_and(|id| file_id(b) == Some(id))
}

pub type FileId = Option<(u64, u64)>;

/// The device and inode of an existing file, equal for two hard links.
pub fn file_id(path: &Path) -> FileId {
    fs::metadata(path).ok().and_then(|meta| id_of(&meta))
}

#[cfg(unix)]
fn id_of(meta: &fs::Metadata) -> FileId {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn id_of(_: &fs::Metadata) -> FileId {
    None
}

/// Writes generated index artifacts requested via `--output` or `--manifest`.
/// Never called by `lore check`, stdout mode, or `lore index --check`.
///
/// `check` says whether an output exists, and refuses one that may not be
/// replaced. `existed` holds the identity of each output that existed before
/// the tree was read; both are checked again right before a file is replaced.
pub fn write_outputs(
    rendered: &[(ArtifactKind, PathBuf, String)],
    existed: &[Option<FileId>],
    check: &dyn Fn(ArtifactKind, &Path) -> Result<bool, String>,
) -> Result<(), String> {
    // Only the file system knows which new names are one file, so every name
    // is reserved before anything is written.
    let mut reserved = Vec::with_capacity(rendered.len());
    for (n, (kind, path, _)) in rendered.iter().enumerate() {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!(
                        "cannot create output directory {}: {}",
                        parent.display(),
                        e.kind()
                    )
                })?;
            }
        }
        match fs::File::create_new(path) {
            Ok(_) => reserved.push(Some(Created::at(path, Remove::IfEmpty))),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                let mut earlier = rendered[..n].iter();
                if earlier.any(|(_, other, _)| is_same_file(other, path)) {
                    return Err(ONE_FILE.to_string());
                }
                if existed[n].is_none() {
                    return Err(appeared(*kind));
                }
                reserved.push(None);
            }
            Err(e) => return Err(cannot_write(path, &e)),
        }
    }
    // Every output is complete before the first one is moved into place.
    let mut complete = Vec::with_capacity(rendered.len());
    for (_, path, content) in rendered {
        complete.push(Unplaced::write(path, content)?);
    }
    for (n, output) in complete.iter().enumerate() {
        let (kind, path, _) = &rendered[n];
        let reservation = reserved[n].take();
        let target = if reservation.is_some() || check(*kind, path)? {
            writable_file(path)?
        } else {
            None
        };
        let exists = target.is_some() && reservation.is_none();
        // The output stays private if nothing is there to take these from.
        if let Some((id, permissions)) = target {
            match &reservation {
                Some(reservation) if reservation.id != id => return Err(appeared(*kind)),
                None if existed[n] != Some(id) => return Err(replaced(path)),
                _ => {}
            }
            let given = output.file.set_permissions(permissions);
            given.map_err(|e| cannot_write(path, &e))?;
        }
        if exists {
            output.replace()?;
        } else {
            drop(reservation);
            output.place_new(*kind, |from, to| fs::hard_link(from, to))?;
        }
    }
    Ok(())
}

/// When a file this run created may be removed again.
enum Remove {
    Always,
    IfEmpty,
}

/// A new file of this run. Dropping it removes the file, unless another file
/// has taken its name since, or it was filled and only an empty one may go.
struct Created {
    path: PathBuf,
    id: FileId,
    remove: Remove,
}

impl Created {
    fn at(path: &Path, remove: Remove) -> Created {
        Created {
            path: path.to_path_buf(),
            id: file_id(path),
            remove,
        }
    }
}

impl Drop for Created {
    fn drop(&mut self) {
        let removable = match self.remove {
            Remove::Always => true,
            Remove::IfEmpty => fs::metadata(&self.path).is_ok_and(|m| m.len() == 0),
        };
        if removable && file_id(&self.path) == self.id {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A finished output in a temporary file next to its place. Moving it there
/// is one step for the file system, so its place never holds half a file. Only
/// its owner may read it until it takes the permissions of its place.
struct Unplaced {
    file: fs::File,
    temporary: Created,
    place: PathBuf,
}

impl Unplaced {
    fn write(place: &Path, content: &str) -> Result<Unplaced, String> {
        let failed = |e: std::io::Error| cannot_write(place, &e);
        writable_file(place)?;

        let mut n = 0;
        let mut output = loop {
            let name = format!(".lore-index-{}-{n}.tmp", std::process::id());
            let path = place.with_file_name(name);
            match write_options().create_new(true).open(&path) {
                Ok(file) => {
                    break Unplaced {
                        file,
                        temporary: Created::at(&path, Remove::Always),
                        place: place.to_path_buf(),
                    }
                }
                // An interrupted run with the same process number left it.
                Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 100 => n += 1,
                Err(e) => return Err(failed(e)),
            }
        };
        output.file.write_all(content.as_bytes()).map_err(failed)?;
        output.file.sync_all().map_err(failed)?;
        Ok(output)
    }

    fn replace(&self) -> Result<(), String> {
        fs::rename(&self.temporary.path, &self.place).map_err(|e| cannot_write(&self.place, &e))
    }

    /// Puts the output where no file is. A hard link fails if one appeared,
    /// and dropping the temporary file then leaves the output its only name.
    fn place_new(
        &self,
        kind: ArtifactKind,
        link: impl Fn(&Path, &Path) -> std::io::Result<()>,
    ) -> Result<(), String> {
        match link(&self.temporary.path, &self.place) {
            Ok(()) => Ok(()),
            Err(_) if self.place.symlink_metadata().is_ok() => Err(appeared(kind)),
            // A move would overwrite a file that appears right now.
            Err(e) => Err(format!(
                "{}; a new output needs a disk with hard links, so that no file is overwritten",
                cannot_write(&self.place, &e)
            )),
        }
    }
}

/// Opens a file for writing; one that is new is for its owner alone.
fn write_options() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.write(true);
    options
}

/// The identity and permissions of the file at `place`, if there is one. A
/// link is not followed. Moving a file into place asks nothing of the file it
/// replaces, so this checks what writing into that file would have checked.
fn writable_file(place: &Path) -> Result<Option<(FileId, fs::Permissions)>, String> {
    let failed = |e: std::io::Error| cannot_write(place, &e);
    let seen = match place.symlink_metadata() {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return Err(format!("output {} is not a regular file", place.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    let file = write_options().open(place).map_err(failed)?;
    let opened = file.metadata().map_err(failed)?;
    if id_of(&opened) != id_of(&seen) {
        return Err(replaced(place));
    }
    Ok(Some((id_of(&opened), opened.permissions())))
}

fn replaced(place: &Path) -> String {
    format!(
        "refusing to overwrite output {}: it was replaced while lore index ran",
        place.display()
    )
}

fn appeared(kind: ArtifactKind) -> String {
    format!(
        "refusing to overwrite the {} target: it appeared while lore index ran",
        kind.as_str()
    )
}

fn cannot_write(path: &Path, error: &std::io::Error) -> String {
    format!("cannot write output {}: {}", path.display(), error.kind())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_output_is_refused_on_a_disk_that_cannot_link() {
        let time = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let name = format!("lore-cannot-link-{}-{time}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).unwrap(); // fails if the folder exists
        let place = folder.join("index.md");
        let output = Unplaced::write(&place, "generated\n").unwrap();
        let result = output.place_new(ArtifactKind::Markdown, |_, _| {
            Err(ErrorKind::Unsupported.into())
        });
        drop(output);
        let left = fs::read_dir(&folder).unwrap().count();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(left, 0, "a file was left or moved into place");
        assert!(result.unwrap_err().contains("hard links"));
    }
}
