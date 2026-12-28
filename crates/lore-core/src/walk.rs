//! The read-only tree walk.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::folder::{cause, Folder, Kind, NotOpened};
use crate::report::TreePath;

/// A regular file found by the walk.
#[derive(Debug)]
pub struct File {
    /// The tree-relative path, exact to the byte.
    pub path: TreePath,
    /// The native path of the file. It is never rebuilt from a displayed path,
    /// so a name that is not valid UTF-8 is the right one.
    pub full: PathBuf,
    /// The same path, counted from the root.
    inside: PathBuf,
}

/// Files found under the root, sorted by their exact relative path bytes.
#[derive(Debug, Default)]
pub struct Tree {
    /// The root, if it could be opened.
    root: Option<Folder>,
    pub files: Vec<File>,
    /// Directories walked into, sorted (the root is the empty path).
    pub dirs: Vec<TreePath>,
    /// Symbolic links seen (not followed).
    pub symlinks: Vec<TreePath>,
    /// Directories that could not be listed, with the reason.
    pub unreadable: Vec<(TreePath, String)>,
}

impl Tree {
    /// Opens a file that the walk has found, from the folder that it walked.
    pub fn open(&self, file: &File) -> Result<fs::File, NotOpened> {
        match &self.root {
            Some(root) => root.file(&file.inside),
            None => Err(NotOpened::Exchanged),
        }
    }

    /// When a file that the walk has found came to its place, in seconds
    /// since 1970, as [`Folder::came`] says.
    pub fn came(&self, file: &File) -> Option<i64> {
        self.root.as_ref()?.came(&file.inside)
    }
}

/// Lists regular files under `root`, a path without links.
///
/// Symbolic links are never followed during the walk, so a link loop cannot
/// make it run forever, and a link out of the tree cannot pull outside files
/// in. Link targets are still resolved through symbolic links by the link
/// check. Directories named `.git` are skipped.
pub fn walk(root: &Path) -> Tree {
    let mut tree = Tree::default();
    let top = TreePath::default();
    match Folder::open(root) {
        Ok(root) => {
            visit(&root, Path::new(""), &top, &mut tree);
            tree.root = Some(root);
        }
        Err(e) => {
            tree.unreadable.push((display_dir(&top), reason(e)));
            tree.dirs.push(top);
        }
    }
    tree.files.sort_by(|a, b| a.path.cmp(&b.path));
    tree.dirs.sort();
    tree.symlinks.sort();
    tree.unreadable.sort();
    tree
}

/// The relative path of `name` inside the folder at `prefix`, from the
/// name's exact bytes.
pub fn child(prefix: &TreePath, name: &OsStr) -> TreePath {
    let name = name.as_encoded_bytes();
    let mut bytes = Vec::with_capacity(prefix.as_bytes().len() + 1 + name.len());
    if !prefix.as_bytes().is_empty() {
        bytes.extend_from_slice(prefix.as_bytes());
        bytes.push(b'/');
    }
    bytes.extend_from_slice(name);
    TreePath::from_bytes(bytes)
}

/// Lists the folder at `inside`, which is `prefix`, and those in it. Each is
/// opened from the root again, so that a deep tree needs few open folders.
fn visit(root: &Folder, inside: &Path, prefix: &TreePath, tree: &mut Tree) {
    tree.dirs.push(prefix.clone());
    let entries = root.folder(inside).and_then(|folder| {
        let entries = folder.entries();
        entries.map_err(NotOpened::Unreadable)
    });
    let mut entries = match entries {
        Ok(entries) => entries,
        Err(e) => return tree.unreadable.push((display_dir(prefix), reason(e))),
    };
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, kind) in entries {
        let path = child(prefix, &name);
        let inside = inside.join(&name);
        match kind {
            Kind::Folder if name != ".git" => visit(root, &inside, &path, tree),
            Kind::File => tree.files.push(File {
                path,
                full: root.path().join(&inside),
                inside,
            }),
            Kind::Link => tree.symlinks.push(path),
            Kind::Folder | Kind::Other => {}
        }
    }
}

fn reason(error: NotOpened) -> String {
    match error {
        NotOpened::Unreadable(e) => cause(e.kind()),
        NotOpened::NoFile | NotOpened::Exchanged => "it changed meanwhile".to_string(),
    }
}

fn display_dir(prefix: &TreePath) -> TreePath {
    if prefix.as_bytes().is_empty() {
        TreePath::from(".")
    } else {
        prefix.clone()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn child_paths_keep_the_exact_name_bytes() {
        let dir = child(&TreePath::default(), OsStr::new("notes"));
        assert_eq!(dir.as_bytes(), b"notes");
        let ff = child(&dir, OsStr::from_bytes(b"a\xff.md"));
        let fe = child(&dir, OsStr::from_bytes(b"a\xfe.md"));
        assert_eq!(ff.as_bytes(), b"notes/a\xff.md");
        assert_eq!(fe.as_bytes(), b"notes/a\xfe.md");
        // The lossy names, which the walk used before, are the same.
        assert_eq!(
            OsStr::from_bytes(b"a\xff.md").to_string_lossy(),
            OsStr::from_bytes(b"a\xfe.md").to_string_lossy()
        );
        assert_ne!(ff, fe);
    }
}
