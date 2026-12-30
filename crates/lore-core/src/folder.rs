//! A folder that Lore holds open. Everything in a collection is listed and
//! read through it: each part of a path is opened from the one above it and no
//! link is followed. Whoever exchanges a folder for a link meanwhile, and puts
//! it back, brings no name and no text from elsewhere into an answer.

use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

/// The largest existing output or document that Lore reads back into memory
/// when no smaller `max_file_bytes` applies: 64 MiB.
pub const MAX_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;

/// The largest settings file (`lore.yaml` or an extended file) that Lore
/// reads: 4 MiB.
pub const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

/// The largest control or auxiliary file (preview, unfinished record,
/// `.gitignore`, `AGENTS.md`, skill, or Git hook) that Lore reads: 16 MiB.
pub const MAX_CONTROL_BYTES: u64 = 16 * 1024 * 1024;
/// Why a bounded read of an open file stopped.
#[derive(Debug)]
pub enum ReadBounded {
    /// The path or open handle is not a regular file (e.g. a directory,
    /// named pipe, or device).
    NotRegular,
    /// The file exceeds `limit` bytes, either by its metadata length or while
    /// reading.
    TooLarge {
        size: u64,
        limit: u64,
    },
    Io(io::Error),
}

/// A number of bytes in the largest binary unit that needs no fraction.
pub fn format_limit(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    match bytes {
        0 => "0 bytes".to_string(),
        _ if bytes.is_multiple_of(MIB) => format!("{} MiB", bytes / MIB),
        _ if bytes.is_multiple_of(KIB) => format!("{} KiB", bytes / KIB),
        _ => format!("{bytes} bytes"),
    }
}

/// Reads from `reader` into `bytes`, refusing if `reported_len` or the total
/// bytes read exceed `limit`.
///
/// Checks `reported_len > limit` first so an already-oversized file is
/// rejected without reading any bytes, then reads through
/// `take(remaining.saturating_add(1))`: if a file grows after its metadata
/// length was read, at most one extra probe byte past `limit` is read to
/// detect the overflow and return [`ReadBounded::TooLarge`].
pub fn read_bounded_from_reader<R: Read>(
    reader: R,
    bytes: &mut Vec<u8>,
    reported_len: u64,
    limit: u64,
) -> Result<(), ReadBounded> {
    if reported_len > limit {
        return Err(ReadBounded::TooLarge {
            size: reported_len,
            limit,
        });
    }
    let already = bytes.len() as u64;
    if already > limit {
        return Err(ReadBounded::TooLarge {
            size: already,
            limit,
        });
    }
    let remaining = limit - already;
    reader
        .take(remaining.saturating_add(1))
        .read_to_end(bytes)
        .map_err(ReadBounded::Io)?;
    if bytes.len() as u64 > limit {
        return Err(ReadBounded::TooLarge {
            size: bytes.len() as u64,
            limit,
        });
    }
    Ok(())
}

/// Reads the rest of an open `file` into `bytes`, refusing if the file's
/// metadata length or the total bytes read exceed `limit`.
///
/// Checks `file.metadata()?.len() > limit` first so a huge file is rejected
/// before allocating, then delegates to [`read_bounded_from_reader`], which
/// reads at most one extra probe byte past `limit` to detect a file that grows
/// while being read.
pub fn read_bounded_into(file: &File, bytes: &mut Vec<u8>, limit: u64) -> Result<(), ReadBounded> {
    let meta = file.metadata().map_err(ReadBounded::Io)?;
    if !meta.is_file() {
        return Err(ReadBounded::NotRegular);
    }
    read_bounded_from_reader(file, bytes, meta.len(), limit)
}
/// Reads an open `file` from its current position, refusing if it exceeds
/// `limit` bytes.
pub fn read_bounded(file: &File, limit: u64) -> Result<Vec<u8>, ReadBounded> {
    let mut bytes = Vec::new();
    read_bounded_into(file, &mut bytes, limit)?;
    Ok(bytes)
}

/// Opens `path` read-only without blocking on a named pipe on Unix. Callers
/// must still check `file.metadata()?.is_file()` before reading.
pub fn open_regular_nonblock(path: &Path) -> io::Result<File> {
    system::open_regular_nonblock(path)
}

/// Opens an existing directory at `path` read-only without blocking on Unix.
pub fn open_dir_nonblock(path: &Path) -> io::Result<File> {
    system::open_dir_nonblock(path)
}

/// Opens the regular file at `path` (non-blocking on Unix so a pipe race never
/// hangs) and reads it with [`read_bounded`].
pub fn read_path_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, ReadBounded> {
    let meta = path.metadata().map_err(ReadBounded::Io)?;
    if !meta.is_file() {
        return Err(ReadBounded::NotRegular);
    }
    if meta.len() > limit {
        return Err(ReadBounded::TooLarge {
            size: meta.len(),
            limit,
        });
    }
    let file = open_regular_nonblock(path).map_err(ReadBounded::Io)?;
    read_bounded(&file, limit)
}
/// What a folder holds under a name. A link is not followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    Link,
    Other,
}

/// Why something could not be opened.
#[derive(Debug)]
pub enum NotOpened {
    /// It is no regular file. Opening a named pipe would wait for a writer.
    NoFile,
    /// A link stands in the path where none was, or a file where a folder was.
    Exchanged,
    Unreadable(io::Error),
}

/// Why the system refused something, in words for a message.
pub fn cause(kind: io::ErrorKind) -> String {
    match kind {
        io::ErrorKind::NotFound => "no such file or folder".to_string(),
        kind => kind.to_string(),
    }
}

/// An open folder.
#[derive(Debug)]
pub struct Folder {
    path: PathBuf,
    handle: system::Handle,
}

impl Folder {
    /// Opens the folder at `path`, a path without links as `canonicalize`
    /// gives it. What stands there now counts from here on, whatever takes
    /// its place.
    pub fn open(path: &Path) -> Result<Folder, NotOpened> {
        Ok(Folder {
            path: path.to_path_buf(),
            handle: system::open(path)?,
        })
    }

    /// The path that the folder was opened by.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opens the folder at `inside`, a path without links that counts from
    /// this folder.
    pub fn folder(&self, inside: &Path) -> Result<Folder, NotOpened> {
        let mut folder = Folder {
            path: self.path.clone(),
            handle: system::again(&self.handle)?,
        };
        for name in names(inside)? {
            folder.path.push(name);
            folder.handle = system::folder(&folder.handle, name, &folder.path)?;
        }
        Ok(folder)
    }

    /// Opens the regular file at `inside`, as [`Folder::folder`] does.
    pub fn file(&self, inside: &Path) -> Result<File, NotOpened> {
        let folder = self.folder(inside.parent().unwrap_or(Path::new("")))?;
        let name = names(inside)?.pop().ok_or(NotOpened::NoFile)?;
        system::file(&folder.handle, name, &folder.path.join(name))
    }

    /// The identity of the regular file at `inside`, if one is there. A link
    /// is not followed.
    pub fn file_id(&self, inside: &Path) -> FileId {
        let file = self.file(inside).ok()?;
        file.metadata().ok().and_then(|meta| id_of(&meta))
    }

    /// When the file at `inside` came to its place, in seconds since 1970, as
    /// far as the file system knows. The file is not opened.
    pub fn came(&self, inside: &Path) -> Option<i64> {
        let folder = self.folder(inside.parent()?).ok()?;
        let name = names(inside).ok()?.pop()?;
        system::came(&folder.handle, name, &folder.path.join(name))
    }

    /// The number of the folder.
    pub fn id(&self) -> FileId {
        system::meta(&self.handle)
            .ok()
            .and_then(|meta| id_of(&meta))
    }

    /// The names in the folder, in no order.
    pub fn entries(&self) -> io::Result<Vec<(OsString, Kind)>> {
        system::entries(&self.handle)
    }
}

/// The open folder, for the crate that writes: what it makes there lands in
/// this folder, whatever has taken its path since.
#[cfg(unix)]
impl std::os::fd::AsFd for Folder {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.handle.as_fd()
    }
}

/// The device and inode of a file or folder, equal for two hard links. Not
/// every system has them.
pub type FileId = Option<(u64, u64)>;

#[cfg(unix)]
pub fn id_of(meta: &Metadata) -> FileId {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
pub fn id_of(_: &Metadata) -> FileId {
    None
}

fn names(inside: &Path) -> Result<Vec<&OsStr>, NotOpened> {
    let name = |part| match part {
        Component::Normal(name) => Ok(name),
        _ => Err(NotOpened::Unreadable(io::ErrorKind::InvalidInput.into())),
    };
    inside.components().map(name).collect()
}

#[cfg(unix)]
mod system {
    use super::{File, Kind, Metadata, NotOpened, OsStr, OsString, Path};
    use rustix::fs::{openat, statat, AtFlags, Dir, FileType, Mode, OFlags, CWD};
    use rustix::io::{retry_on_intr, Errno};
    use std::io;
    use std::os::fd::{AsFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    pub type Handle = OwnedFd;

    fn refused(error: Errno) -> NotOpened {
        match error {
            Errno::LOOP | Errno::NOTDIR => NotOpened::Exchanged,
            error => NotOpened::Unreadable(error.into()),
        }
    }

    fn open_at(above: impl AsFd, name: &OsStr, flags: OFlags) -> Result<OwnedFd, NotOpened> {
        let flags = flags | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        retry_on_intr(|| openat(above.as_fd(), name, flags, Mode::empty())).map_err(refused)
    }

    pub fn open_regular_nonblock(path: &Path) -> io::Result<File> {
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = retry_on_intr(|| openat(CWD, path.as_os_str(), flags, Mode::empty()))?;
        Ok(File::from(fd))
    }

    pub fn open_dir_nonblock(path: &Path) -> io::Result<File> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = retry_on_intr(|| openat(CWD, path.as_os_str(), flags, Mode::empty()))?;
        Ok(File::from(fd))
    }

    pub fn open(path: &Path) -> Result<Handle, NotOpened> {
        open_at(CWD, path.as_os_str(), OFlags::DIRECTORY)
    }

    pub fn again(handle: &Handle) -> Result<Handle, NotOpened> {
        handle.try_clone().map_err(NotOpened::Unreadable)
    }

    pub fn meta(handle: &Handle) -> io::Result<Metadata> {
        File::from(handle.try_clone()?).metadata()
    }

    pub fn folder(above: &Handle, name: &OsStr, _path: &Path) -> Result<Handle, NotOpened> {
        open_at(above, name, OFlags::DIRECTORY)
    }

    pub fn file(above: &Handle, name: &OsStr, _path: &Path) -> Result<File, NotOpened> {
        // Asked first, as opening a device may already do something.
        match kind(above, name).map_err(refused)? {
            Kind::File => {}
            Kind::Link => return Err(NotOpened::Exchanged),
            Kind::Folder | Kind::Other => return Err(NotOpened::NoFile),
        }
        // A pipe that has come in between does not wait for a writer.
        let file = File::from(open_at(above, name, OFlags::NONBLOCK)?);
        match file.metadata() {
            Ok(meta) if meta.is_file() => Ok(file),
            Ok(_) => Err(NotOpened::NoFile),
            Err(e) => Err(NotOpened::Unreadable(e)),
        }
    }

    /// When the entry of the file last changed, which a move and a copy do. A
    /// later change of the file does so too, and then it counts from there.
    pub fn came(above: &Handle, name: &OsStr, _path: &Path) -> Option<i64> {
        let stat = statat(above, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
        // Not every system gives the time as the same kind of number.
        #[allow(clippy::unnecessary_cast)]
        Some(stat.st_ctime as i64)
    }

    fn kind(above: &Handle, name: &OsStr) -> Result<Kind, Errno> {
        let stat = statat(above, name, AtFlags::SYMLINK_NOFOLLOW)?;
        Ok(kind_of(FileType::from_raw_mode(stat.st_mode)))
    }

    fn kind_of(file_type: FileType) -> Kind {
        match file_type {
            FileType::Directory => Kind::Folder,
            FileType::RegularFile => Kind::File,
            FileType::Symlink => Kind::Link,
            _ => Kind::Other,
        }
    }

    pub fn entries(handle: &Handle) -> io::Result<Vec<(OsString, Kind)>> {
        let mut found = Vec::new();
        for entry in Dir::read_from(handle)? {
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name == "." || name == ".." {
                continue;
            }
            let kind = match entry.file_type() {
                // Some disks do not say it in the list.
                FileType::Unknown => match kind(handle, name) {
                    Ok(kind) => kind,
                    Err(_) => continue,
                },
                file_type => kind_of(file_type),
            };
            found.push((name.to_os_string(), kind));
        }
        Ok(found)
    }
}

/// Elsewhere Lore has no handle of a folder. It opens by the path and looks
/// afterwards whether a link has come into it, so a moment stays open there.
#[cfg(not(unix))]
mod system {
    use super::{File, Kind, Metadata, NotOpened, OsStr, OsString, Path};
    use std::path::PathBuf;
    use std::{fs, io};

    pub type Handle = PathBuf;

    pub fn open_regular_nonblock(path: &Path) -> io::Result<File> {
        File::open(path)
    }

    pub fn open_dir_nonblock(path: &Path) -> io::Result<File> {
        File::open(path)
    }

    fn without_links(path: &Path) -> Result<(), NotOpened> {
        match fs::canonicalize(path) {
            Ok(real) if real == path => Ok(()),
            Ok(_) => Err(NotOpened::Exchanged),
            Err(e) => Err(NotOpened::Unreadable(e)),
        }
    }

    pub fn open(path: &Path) -> Result<Handle, NotOpened> {
        without_links(path)?;
        Ok(path.to_path_buf())
    }

    pub fn again(handle: &Handle) -> Result<Handle, NotOpened> {
        Ok(handle.clone())
    }

    pub fn meta(handle: &Handle) -> io::Result<Metadata> {
        fs::metadata(handle)
    }

    pub fn folder(_above: &Handle, _name: &OsStr, path: &Path) -> Result<Handle, NotOpened> {
        open(path)
    }

    pub fn file(_above: &Handle, _name: &OsStr, path: &Path) -> Result<File, NotOpened> {
        let meta = path.symlink_metadata().map_err(NotOpened::Unreadable)?;
        if meta.is_symlink() {
            return Err(NotOpened::Exchanged);
        }
        if !meta.is_file() {
            return Err(NotOpened::NoFile);
        }
        let file = File::open(path).map_err(NotOpened::Unreadable)?;
        without_links(path)?;
        Ok(file)
    }

    /// Here no time tells of a move. A copy sets the time of creation.
    pub fn came(_above: &Handle, _name: &OsStr, path: &Path) -> Option<i64> {
        let meta = path.symlink_metadata().ok()?;
        let times = [meta.created().ok(), meta.modified().ok()];
        let last = times.into_iter().flatten().max()?;
        let since = last.duration_since(std::time::UNIX_EPOCH).ok()?;
        i64::try_from(since.as_secs()).ok()
    }

    pub fn entries(handle: &Handle) -> io::Result<Vec<(OsString, Kind)>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(handle)? {
            let entry = entry?;
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let kind = if file_type.is_dir() {
                Kind::Folder
            } else if file_type.is_file() {
                Kind::File
            } else if file_type.is_symlink() {
                Kind::Link
            } else {
                Kind::Other
            };
            found.push((entry.file_name(), kind));
        }
        Ok(found)
    }
}
