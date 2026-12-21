//! The read-only tree walk.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::report::TreePath;

/// A regular file found by the walk.
#[derive(Debug)]
pub struct File {
    /// The tree-relative path, exact to the byte.
    pub path: TreePath,
    /// The native path the file is opened by. It is never rebuilt from a
    /// displayed path, so a name that is not valid UTF-8 opens the right file.
    pub full: PathBuf,
}

/// Files found under the root, sorted by their exact relative path bytes.
#[derive(Debug, Default)]
pub struct Tree {
    pub files: Vec<File>,
    /// Directories walked into, sorted (the root is the empty path).
    pub dirs: Vec<TreePath>,
    /// Symbolic links seen (not followed).
    pub symlinks: Vec<TreePath>,
    /// Directories that could not be listed, with the reason.
    pub unreadable: Vec<(TreePath, String)>,
}

/// Lists regular files under `root`.
///
/// Symbolic links are never followed during the walk, so a link loop cannot
/// make it run forever, and a link out of the tree cannot pull outside files
/// in. Link targets are still resolved through symbolic links by the link
/// check. Directories named `.git` are skipped.
pub fn walk(root: &Path) -> Tree {
    let mut tree = Tree::default();
    visit(root, &TreePath::default(), &mut tree);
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

fn visit(dir: &Path, prefix: &TreePath, tree: &mut Tree) {
    tree.dirs.push(prefix.clone());
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            tree.unreadable
                .push((display_dir(prefix), e.kind().to_string()));
            return;
        }
    };
    let mut items = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => items.push(entry),
            Err(e) => {
                tree.unreadable
                    .push((display_dir(prefix), e.kind().to_string()));
                return;
            }
        }
    }
    items.sort_by_key(|e| e.file_name());
    for entry in items {
        let name = entry.file_name();
        let rel = child(prefix, &name);
        // `DirEntry::file_type` does not follow symbolic links.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if name != ".git" {
                visit(&entry.path(), &rel, tree);
            }
        } else if kind.is_file() {
            tree.files.push(File {
                path: rel,
                full: entry.path(),
            });
        } else if kind.is_symlink() {
            tree.symlinks.push(rel);
        }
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
