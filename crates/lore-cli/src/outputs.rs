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
#[cfg(unix)]
pub fn file_id(path: &Path) -> FileId {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
pub fn file_id(_: &Path) -> FileId {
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
        match Created::at(path, Remove::IfEmpty) {
            Ok((_, reservation)) => reserved.push(Some(reservation)),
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
        let exists = reservation.is_none() && check(*kind, path)?;
        if exists && writable_file(path)?.is_some() {
            if existed[n] != Some(file_id(path)) {
                return Err(format!(
                    "refusing to overwrite the {} target: it was replaced while lore index ran",
                    kind.as_str()
                ));
            }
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
    id: Option<(u64, u64)>,
    remove: Remove,
}

impl Created {
    fn at(path: &Path, remove: Remove) -> std::io::Result<(fs::File, Created)> {
        let file = fs::File::create_new(path)?;
        let created = Created {
            path: path.to_path_buf(),
            id: file_id(path),
            remove,
        };
        Ok((file, created))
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
/// is one step for the file system, so its place never holds half a file.
struct Unplaced {
    temporary: Created,
    place: PathBuf,
}

impl Unplaced {
    fn write(place: &Path, content: &str) -> Result<Unplaced, String> {
        let failed = |e: std::io::Error| cannot_write(place, &e);
        let old = writable_file(place)?;

        let mut n = 0;
        let (mut file, temporary) = loop {
            let name = format!(".lore-index-{}-{n}.tmp", std::process::id());
            match Created::at(&place.with_file_name(name), Remove::Always) {
                Ok(created) => break created,
                // An interrupted run with the same process number left it.
                Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 100 => n += 1,
                Err(e) => return Err(failed(e)),
            }
        };
        let output = Unplaced {
            temporary,
            place: place.to_path_buf(),
        };
        // Before the content, so a private file is never readable by others.
        if let Some(permissions) = old {
            file.set_permissions(permissions).map_err(failed)?;
        }
        file.write_all(content.as_bytes()).map_err(failed)?;
        file.sync_all().map_err(failed)?;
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

/// The permissions of the file at `place`, if there is one. Moving a file into
/// place asks nothing of the file it replaces, so this checks what writing
/// into that file would have checked.
fn writable_file(place: &Path) -> Result<Option<fs::Permissions>, String> {
    match fs::metadata(place) {
        Ok(meta) if !meta.is_file() => {
            Err(format!("output {} is not a regular file", place.display()))
        }
        Ok(meta) => fs::OpenOptions::new()
            .write(true)
            .open(place)
            .map(|_| Some(meta.permissions()))
            .map_err(|e| cannot_write(place, &e)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(cannot_write(place, &e)),
    }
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
        let name = format!("lore-cannot-link-{}.md", std::process::id());
        let place = std::env::temp_dir().join(name);
        let output = Unplaced::write(&place, "generated\n").unwrap();
        let result = output.place_new(ArtifactKind::Markdown, |_, _| {
            Err(ErrorKind::Unsupported.into())
        });
        assert!(!place.exists(), "the output was moved into place");
        assert!(result.unwrap_err().contains("hard links"));
    }
}
