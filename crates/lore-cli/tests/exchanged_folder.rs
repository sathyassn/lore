//! While Lore reads, somebody exchanges a folder of the collection for a link
//! that leads elsewhere, and puts it back. No name and no text from there may
//! come into an answer.

#![cfg(any(target_os = "linux", target_os = "macos"))]

mod common;

use std::io::Read;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::{outside, write, Outside};
use lore_core::folder::{Folder, Kind, NotOpened};
use lore_core::{config::Config, documents, privacy, Paths};
use rustix::fs::{renameat_with, RenameFlags, CWD};

const SETTINGS: &str = "types:\n  note: {folder: guides}\n  foreign: {}\n";
const NOTE: &str = "---\ntype: note\n---\n\n# Note\n";
const FOREIGN: &str = "---\ntype: foreign\n---\n\n# Foreign\n\nask jo@corp.test\n";

/// A collection with the folder `guides`, and beside it the folder `foreign`
/// with files of the same names and one more.
fn collection(name: &str) -> (Outside, PathBuf) {
    let home = outside(name);
    let root = home.join("affairs");
    write(&root, "lore.yaml", SETTINGS);
    for n in 0..20 {
        write(&root, &format!("guides/deep/{n}.md"), NOTE);
        write(&home, &format!("foreign/deep/{n}.md"), FOREIGN);
    }
    write(&home, "foreign/deep/foreign.md", FOREIGN);
    symlink("../foreign", home.join("link")).expect("a link");
    (home, root)
}

/// Calls `look` for `seconds` while the folder `there` is exchanged for the
/// link `link` and back all the time.
fn while_exchanged(seconds: u64, there: &Path, link: &Path, mut look: impl FnMut()) {
    let done = AtomicBool::new(false);
    let exchange =
        || renameat_with(CWD, there, CWD, link, RenameFlags::EXCHANGE).expect("an exchange");
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                exchange();
                exchange();
            }
        });
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_secs(seconds) {
            look();
        }
        done.store(true, Ordering::Relaxed);
    });
}

#[test]
fn an_open_folder_follows_no_link_and_reaches_nothing_above() {
    let home = outside("folder");
    write(&home, "a/b/c.md", "c");
    write(&home, "above.md", "above");
    symlink("b", home.join("a/link")).expect("a link");
    symlink("b/c.md", home.join("a/link.md")).expect("a link");
    assert!(Folder::open(&home.join("a/link")).is_err());
    let folder = Folder::open(&home.join("a")).expect("the folder");
    let mut entries = folder.entries().expect("the names");
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let expected = [
        ("b", Kind::Folder),
        ("link", Kind::Link),
        ("link.md", Kind::Link),
    ];
    assert_eq!(entries, expected.map(|(name, kind)| (name.into(), kind)));

    let file = |path: &str| {
        let mut text = String::new();
        let mut file = folder.file(Path::new(path))?;
        file.read_to_string(&mut text).expect("a text");
        Ok(text)
    };
    assert_eq!(file("b/c.md").expect("the file"), "c");
    for path in ["link/c.md", "link.md", "b/c.md/d"] {
        assert!(matches!(file(path), Err(NotOpened::Exchanged)), "{path}");
    }
    assert!(matches!(file("b"), Err(NotOpened::NoFile)));
    for path in ["../above.md", "/", "gone.md"] {
        assert!(
            matches!(file(path), Err(NotOpened::Unreadable(_))),
            "{path}"
        );
    }
    // The open folder counts, not what has its path now.
    std::fs::rename(home.join("a"), home.join("moved")).expect("a move");
    assert_eq!(file("b/c.md").expect("the file"), "c");
}

#[test]
fn documents_are_read_from_the_folder_itself() {
    let (home, root) = collection("exchanged-documents");
    let settings = Config::load_from_collection(&root).expect("settings");
    let (mut own, mut foreign) = (0, 0);
    while_exchanged(1, &root.join("guides"), &home.join("link"), || {
        let all = documents::read(&root, &settings).expect("the documents");
        for page in &all.documents {
            let is_own = page.doc_type.as_deref() == Some("note");
            own += usize::from(is_own);
            foreign += usize::from(!is_own);
        }
        let named = all.unread.iter().map(|unread| unread.path.display());
        foreign += named.filter(|name| name.contains("foreign")).count();
    });
    assert!(own > 0, "no document was ever read");
    assert_eq!(foreign, 0, "names or texts from outside");
}

#[test]
fn private_data_is_searched_in_the_folder_itself() {
    let (home, root) = collection("exchanged-privacy");
    let settings = Config::load_from_collection(&root).expect("settings");
    let options = privacy::PrivacyOptions::default();
    let (mut searched, mut foreign) = (0, 0);
    while_exchanged(1, &root.join("guides"), &home.join("link"), || {
        let report = privacy::scan(&root, Some(&settings), &options).expect("a report");
        searched += report.documents;
        let said = report.to_text(Paths::Revealed);
        foreign += usize::from(said.contains("foreign") || said.contains("email-address"));
    });
    assert!(searched > 0, "no document was ever searched");
    assert_eq!(foreign, 0, "names or texts from outside");
}

#[test]
fn settings_are_read_from_the_folder_itself() {
    let (home, root) = collection("exchanged-settings");
    write(&root, "guides/lore.yaml", SETTINGS);
    let foreign_settings = format!("{SETTINGS}max_file_bytes: 4242\n");
    write(&home, "foreign/lore.yaml", foreign_settings);
    std::fs::remove_file(root.join("lore.yaml")).expect("the file");
    symlink("guides/lore.yaml", root.join("lore.yaml")).expect("a link");
    let (mut own, mut foreign) = (0, 0);
    // The moment is short here, so this looks longer.
    while_exchanged(6, &root.join("guides"), &home.join("link"), || {
        if let Ok(settings) = Config::load_from_collection(&root) {
            own += 1;
            foreign += usize::from(settings.max_file_bytes == 4242);
        }
    });
    assert!(own > 0, "the settings were never read");
    assert_eq!(foreign, 0, "settings from outside");
}

#[test]
fn a_document_is_changed_in_the_folder_itself() {
    let (home, root) = collection("exchanged-look");
    let path = root.join("guides/deep/7.md");
    let (mut own, mut foreign) = (0, 0);
    while_exchanged(1, &root.join("guides"), &home.join("link"), || {
        if let Ok(seen) = lore_edit::write::look(&root, &path) {
            own += 1;
            foreign += usize::from(seen.content != NOTE.as_bytes());
        }
    });
    assert!(own > 0, "the document was never read");
    assert_eq!(foreign, 0, "a text from outside");
}
