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

/// The device and inode of an existing file, equal for two hard links.
#[cfg(unix)]
fn file_id(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn file_id(_: &Path) -> Option<(u64, u64)> {
    None
}

/// Writes generated index artifacts requested via `--output` or `--manifest`.
/// Never called by `lore check`, stdout mode, or `lore index --check`.
///
/// `check` says whether an output exists, and refuses one that may not be
/// replaced. `existed` holds its answers from before the tree was read; it is
/// asked again right before a file is replaced.
pub fn write_outputs(
    rendered: &[(ArtifactKind, PathBuf, String)],
    existed: &[bool],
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
                if !existed[n] {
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
        if reservation.is_none() && check(*kind, path)? {
            output.replace()?;
        } else {
            drop(reservation);
            output.place_new(*kind)?;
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
        // Moving a file into place asks nothing of the file it replaces, so
        // check here what writing into that file would have checked.
        let old = match fs::metadata(place) {
            Ok(meta) if !meta.is_file() => {
                return Err(format!("output {} is not a regular file", place.display()));
            }
            Ok(meta) => {
                fs::OpenOptions::new()
                    .write(true)
                    .open(place)
                    .map_err(failed)?;
                Some(meta.permissions())
            }
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(failed(e)),
        };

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
    fn place_new(&self, kind: ArtifactKind) -> Result<(), String> {
        match fs::hard_link(&self.temporary.path, &self.place) {
            Ok(()) => Ok(()),
            Err(_) if self.place.symlink_metadata().is_ok() => Err(appeared(kind)),
            // Some disks have no hard links: move it, having just looked.
            Err(_) => self.replace(),
        }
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
