//! The read-only tree walk.

use std::fs;
use std::path::Path;

/// Files found under the root, as sorted `/`-separated relative paths.
#[derive(Debug, Default)]
pub struct Tree {
    pub files: Vec<String>,
    /// Directories walked into, as sorted relative paths (the root is `""`).
    pub dirs: Vec<String>,
    /// Symbolic links seen (not followed).
    pub symlinks: Vec<String>,
    /// Directories that could not be listed, with the reason.
    pub unreadable: Vec<(String, String)>,
}

/// Lists regular files under `root`.
///
/// Symbolic links are never followed during the walk, so a link loop cannot
/// make it run forever, and a link out of the tree cannot pull outside files
/// in. Link targets are still resolved through symbolic links by the link
/// check. Directories named `.git` are skipped.
pub fn walk(root: &Path) -> Tree {
    let mut tree = Tree::default();
    visit(root, "", &mut tree);
    tree.files.sort();
    tree.dirs.sort();
    tree.symlinks.sort();
    tree.unreadable.sort();
    tree
}

fn visit(dir: &Path, prefix: &str, tree: &mut Tree) {
    tree.dirs.push(prefix.to_string());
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
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        // `DirEntry::file_type` does not follow symbolic links.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if name != ".git" {
                visit(&entry.path(), &rel, tree);
            }
        } else if kind.is_file() {
            tree.files.push(rel);
        } else if kind.is_symlink() {
            tree.symlinks.push(rel);
        }
    }
}

fn display_dir(prefix: &str) -> String {
    if prefix.is_empty() {
        ".".to_string()
    } else {
        prefix.to_string()
    }
}
