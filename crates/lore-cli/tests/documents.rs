//! How a collection is found and its documents are read, for every command.
//! The numbers in the names are those of the list of cases.

mod common;

use std::path::{Path, PathBuf};

use common::{scratch, write};
use lore_core::documents::{find_collection, find_collection_below, read, Cause, Collection};
use lore_core::privacy::show_native_path;
use lore_core::{Config, Date, Paths, TreePath};

const SETTINGS: &str = "\
labels:
  resource: {form: path}
always_optional: [resource]
exclude: ['drafts/**']
types:
  note: {}
";
const NOTE: &str = "---\ntype: note\ntitle: A\ndate: 2026-06-01\n---\n\n# A\n";

/// A home folder with a collection `docs`, and a note in `docs/a/b`.
fn home_with_collection(name: &str) -> PathBuf {
    let home = scratch(name).canonicalize().unwrap();
    write(&home, "docs/lore.yaml", SETTINGS);
    write(&home, "docs/a/b/note.md", NOTE);
    home
}

fn found(start: &Path, home: &Path) -> Result<PathBuf, String> {
    find_collection_below(start, Some(home)).map_err(|e| e.to_string())
}

fn collection(root: &Path) -> Collection {
    let settings = Config::load(&root.join("lore.yaml"), "lore.yaml", &str::to_string).unwrap();
    read(root, &settings).unwrap()
}

/// `path:line cause reason` of everything that was not read.
fn unread(collection: &Collection) -> Vec<String> {
    let line = |line: Option<usize>| line.map_or(String::new(), |line| format!(":{line}"));
    collection
        .unread
        .iter()
        .map(|u| {
            format!(
                "{}{} {} {}",
                u.path.display(),
                line(u.line),
                u.cause.as_str(),
                u.reason
            )
        })
        .collect()
}

#[test]
fn the_collection_is_found_from_a_folder_below_and_from_a_file() {
    let home = home_with_collection("documents-below");
    let docs = home.join("docs");
    for start in ["docs", "docs/a", "docs/a/b", "docs/a/b/note.md"] {
        assert_eq!(found(&home.join(start), &home), Ok(docs.clone()), "{start}");
    }
    assert_eq!(find_collection(&docs.join("a/b/note.md")).unwrap(), docs);
}

#[test]
fn the_nearest_collection_counts() {
    let home = home_with_collection("documents-nearest");
    write(&home, "docs/a/lore.yaml", SETTINGS);
    assert_eq!(
        found(&home.join("docs/a/b"), &home),
        Ok(home.join("docs/a"))
    );
}

#[test]
fn settings_above_the_home_folder_are_not_used() {
    let top = home_with_collection("documents-above-home");
    let home = top.join("docs/a");
    let error = found(&home.join("b"), &home).unwrap_err();
    assert!(error.contains("lore init"), "{error}");
    // The home folder itself may be a collection.
    let home = top.join("docs");
    assert_eq!(found(&home.join("a/b"), &home), Ok(home.clone()));
}

#[test]
fn a_start_outside_the_home_folder_looks_further_up() {
    let top = home_with_collection("documents-outside-home");
    let home = scratch("documents-elsewhere");
    assert_eq!(found(&top.join("docs/a/b"), &home), Ok(top.join("docs")));
}

#[test]
fn without_settings_the_next_step_is_named() {
    let home = scratch("documents-none").canonicalize().unwrap();
    write(&home, "notes/a.md", NOTE);
    let notes = home.join("notes");
    // Lore hides the user name in the path of a home folder, and the scratch
    // folder may lie in one.
    assert_eq!(
        found(&notes, &home).unwrap_err(),
        format!(
            "no lore.yaml in {} or a folder above it. Make this folder a collection with: lore \
             init",
            show_native_path(Paths::Revealed, &notes)
        )
    );
    let error = found(&home.join("gone"), &home).unwrap_err();
    assert!(error.starts_with("cannot open "), "{error}");
}

#[test]
fn init_3_and_init_4_old_settings_are_named() {
    let home = home_with_collection("documents-old");
    write(&home, "docs/a/lore.json", "{}");
    // The nearest folder with either file decides, so the documents of an old
    // collection never pass under the settings further up.
    let old = show_native_path(Paths::Revealed, &home.join("docs/a"));
    for start in ["docs/a", "docs/a/b"] {
        assert_eq!(
            found(&home.join(start), &home).unwrap_err(),
            format!(
                "{old} holds only lore.json. lore.json is not read any more. Write the settings \
                 into lore.yaml, then remove lore.json."
            )
        );
    }

    write(&home, "docs/lore.json", "{}");
    assert_eq!(
        found(&home.join("docs"), &home).unwrap_err(),
        "Two settings files: lore.yaml and lore.json. Lore reads lore.yaml. Remove lore.json."
    );
}

#[cfg(unix)]
#[test]
fn settings_behind_a_link_out_of_the_collection_are_refused() {
    use std::os::unix::fs::symlink;
    let home = home_with_collection("documents-settings-link");
    write(&home, "other/lore.yaml", SETTINGS);
    write(&home, "docs/settings/own.yaml", SETTINGS);
    std::fs::create_dir(home.join("linked")).unwrap();
    symlink("../other/lore.yaml", home.join("linked/lore.yaml")).unwrap();
    assert_eq!(
        opened(&home.join("linked")).unwrap_err(),
        "lore.yaml is a link that leads out of the collection. Put the file itself there."
    );
    // A link inside the collection is no foreign file.
    std::fs::remove_file(home.join("docs/lore.yaml")).unwrap();
    symlink("settings/own.yaml", home.join("docs/lore.yaml")).unwrap();
    assert!(opened(&home.join("docs/a")).is_ok());
    std::fs::remove_file(home.join("docs/settings/own.yaml")).unwrap();
    assert_eq!(
        opened(&home.join("docs")).unwrap_err(),
        "cannot read lore.yaml: no such file or folder"
    );
}

/// The settings of the collection `folder`, as the commands open them.
fn opened(folder: &Path) -> Result<Config, String> {
    let root = find_collection(folder).map_err(|e| e.to_string())?;
    Config::load_from_collection(&root).map_err(|e| e.to_string())
}

#[cfg(unix)]
#[test]
fn a_link_changed_while_the_settings_are_opened_leads_to_no_foreign_file() {
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicBool, Ordering};
    let home = scratch("documents-settings-swap").canonicalize().unwrap();
    write(&home, "other.yaml", "types:\n  foreign: {}\n");
    write(&home, "docs/own.yaml", "types:\n  own: {}\n");
    let docs = home.join("docs");
    symlink("own.yaml", docs.join("lore.yaml")).unwrap();
    let is_done = AtomicBool::new(false);
    let mut own = 0;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !is_done.load(Ordering::Relaxed) {
                for target in ["../other.yaml", "own.yaml"] {
                    symlink(target, docs.join("next")).unwrap();
                    std::fs::rename(docs.join("next"), docs.join("lore.yaml")).unwrap();
                }
            }
        });
        let mut foreign = 0;
        for _ in 0..1000 {
            // A refusal is right as well: the link did lead out for a while.
            if let Ok(settings) = opened(&docs) {
                own += usize::from(settings.type_rule("own").is_some());
                foreign += usize::from(settings.type_rule("foreign").is_some());
            }
        }
        is_done.store(true, Ordering::Relaxed);
        assert_eq!(foreign, 0, "settings from outside were read");
    });
    assert!(own > 0, "the settings were never read");
}

/// `lore check`, `lore index`, `lore find` and `lore due` read their pages in
/// one of these two ways.
#[cfg(unix)]
#[test]
fn a_link_that_takes_the_place_of_a_document_is_not_followed() {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicBool, Ordering};
    let home = scratch("documents-page-swap").canonicalize().unwrap();
    write(&home, "foreign.md", "---\ntype: foreign\n---\n\n# A\n");
    write(&home, "docs/lore.yaml", SETTINGS);
    let docs = home.join("docs");
    let settings = Config::load_from_collection(&docs).unwrap();
    // Pages before it, so that some time passes between the walk and its turn.
    for n in 0..20 {
        write(&docs, &format!("a/{n}.md"), NOTE);
    }
    write(&docs, "z.md", NOTE);
    let as_of = Date::parse_iso("2026-06-30").unwrap();
    let (mut own, mut foreign, mut named) = (0, 0, 0);
    let changed = "z.md unreadable-file it changed while it was read. Run again.";
    // One reading of the pages and one check, counted alike every time.
    let reading = |own: &mut usize, foreign: &mut usize, named: &mut usize| {
        let all = read(&docs, &settings).unwrap();
        for page in all.documents.iter().filter(|d| d.path.display() == "z.md") {
            *own += usize::from(page.doc_type.as_deref() == Some("note"));
            *foreign += usize::from(page.doc_type.as_deref() == Some("foreign"));
        }
        *named += unread(&all).iter().filter(|said| *said == changed).count();
        let report = lore_core::check(&docs, &settings, as_of).unwrap();
        *foreign += report.to_text(Paths::Revealed).matches("foreign").count();
    };
    // The first reading comes before any exchange, so the page is read.
    reading(&mut own, &mut foreign, &mut named);
    assert!(own > 0, "the page was never read");
    let is_done = AtomicBool::new(false);
    /// Stops the exchanges when the readings end, also by a panic.
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let limit = std::time::Duration::from_secs(60);
    let mut readings = 0;
    std::thread::scope(|scope| {
        let _stop = Stop(&is_done);
        scope.spawn(|| {
            let next = home.join("next");
            while !is_done.load(Ordering::Relaxed) {
                symlink("../foreign.md", &next).unwrap();
                fs::rename(&next, docs.join("z.md")).unwrap();
                fs::write(&next, NOTE).unwrap();
                fs::rename(&next, docs.join("z.md")).unwrap();
            }
        });
        // lore-core has no hook between finding a page and opening it, so no
        // exchange can be held there; the readings go on until one is noticed.
        // Always 100 readings while the page is exchanged, then more until one
        // exchange is noticed, for at most 60 seconds after those.
        for _ in 0..100 {
            reading(&mut own, &mut foreign, &mut named);
            readings += 1;
        }
        let started = std::time::Instant::now();
        while named == 0 && started.elapsed() < limit {
            reading(&mut own, &mut foreign, &mut named);
            readings += 1;
        }
    });
    assert_eq!(foreign, 0, "a page from outside was read");
    assert!(
        named > 0,
        "no exchange was noticed in {readings} readings within {limit:?}"
    );
}

#[test]
fn a_page_without_labels_is_text_from_its_first_line() {
    let root = scratch("documents-without-labels");
    write(&root, "lore.yaml", SETTINGS);
    for text in [
        "---\ntitle: [\n---\n\n# Home\n",
        "---\ntype: note\nresource: a.pdf\n---\n\n# Home\n",
    ] {
        write(&root, "README.md", text);
        let all = collection(&root);
        assert_eq!(unread(&all), Vec::<String>::new());
        let page = &all.documents[0];
        assert_eq!((page.text.as_str(), page.first_line), (text, 1));
        assert_eq!(page.doc_type, None);
        assert!(page.files().is_empty());
    }
}

#[test]
fn a_document_has_its_type_title_labels_text_and_lines() {
    let root = scratch("documents-read");
    write(&root, "lore.yaml", SETTINGS);
    write(
        &root,
        "notes/full.md",
        "\u{feff}---\r\ntype: note\r\ntitle: \"The title\"\r\nresource: [a.pdf, b.pdf]\r\n---\r\n\r\n# Other\r\n",
    );
    write(
        &root,
        "notes/heading.MD",
        "#\n\n## From the heading\n\ntext\n",
    );
    write(&root, "notes/plain.markdown", "text\n");
    write(
        &root,
        "notes/no-type.md",
        "---\ntitle: Wind\ntype:\n---\nx\n",
    );
    write(&root, "README.md", "# Home\n");
    write(&root, "notes/picture.png", [0x89, b'P']);
    write(&root, "drafts/bad.md", [0xff]);

    let all = collection(&root);
    assert_eq!(unread(&all), Vec::<String>::new());
    let seen: Vec<(String, Option<&str>, &str, usize)> = all
        .documents
        .iter()
        .map(|d| {
            let path = d.path.display().into_owned();
            (path, d.doc_type.as_deref(), d.title.as_str(), d.first_line)
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("README.md".into(), None, "Home", 1),
            ("notes/full.md".into(), Some("note"), "The title", 6),
            ("notes/heading.MD".into(), None, "From the heading", 1),
            ("notes/no-type.md".into(), None, "Wind", 5),
            ("notes/plain.markdown".into(), None, "plain", 1),
        ]
    );
    // README.md needs no labels; the three others without a type do.
    assert_eq!(all.unlabelled, 3);

    let full = &all.documents[1];
    assert_eq!(full.text, "\r\n# Other\r\n");
    assert_eq!(full.label("title").unwrap().line, 3);
    assert_eq!(full.files(), ["a.pdf", "b.pdf"]);
    assert!(all.documents[0].files().is_empty());
}

#[test]
fn places_of_links_count_from_the_start_of_the_file() {
    let root = scratch("documents-places");
    write(&root, "lore.yaml", SETTINGS);
    let file = "\u{feff}---\r\ntitle: Größe\r\n---\r\n\r\nSee [b](b.md).\r\n";
    write(&root, "a.md", file);
    let link = &collection(&root).documents[0].body.links[0];
    assert_eq!(link.line, 5);
    assert_eq!(&file[link.place.clone().unwrap()], "b.md");
}

#[test]
fn find_10_what_cannot_be_read_is_named_with_line_and_cause() {
    let root = scratch("documents-unread");
    write(
        &root,
        "lore.yaml",
        format!("{SETTINGS}max_file_bytes: 1024\n"),
    );
    write(&root, "good.md", NOTE);
    write(&root, "colon.md", "---\ntype: note\ntitle [A\n---\n# A\n");
    write(
        &root,
        "double.md",
        "---\ntype: note\ntitle: A\ntitle: B\n---\n",
    );
    write(&root, "divider.md", "---\n\n# List\n\n- one\n");
    write(&root, "divider-twice.md", "---\n\n- one\n\n---\n\nmore\n");
    write(&root, "no-end.md", "---\ntype: note\n\n# A\n");
    write(&root, "latin.md", b"# Caf\xe9\n");
    write(&root, "large.md", "x".repeat(1025));

    let all = collection(&root);
    assert_eq!(all.documents.len(), 1);
    assert_eq!(all.unlabelled, 0);
    let divider = "broken-labels A line --- at the very top begins the labels. Put an empty line \
                   before it.";
    let seen = unread(&all);
    assert!(
        seen[0].starts_with("colon.md:")
            && seen[0].contains(" broken-labels the frontmatter cannot be read ("),
        "{}",
        seen[0]
    );
    assert_eq!(
        seen[1..],
        [
            format!("divider-twice.md:1 {divider}"),
            format!("divider.md:1 {divider}"),
            "double.md:4 broken-labels title stands twice (lines 3 and 4). Remove one.".into(),
            "large.md file-too-large larger than 1 KiB, not read. Raise max_file_bytes or exclude \
             it."
            .into(),
            "latin.md not-utf8 not UTF-8. Save it as UTF-8.".into(),
            "no-end.md:1 broken-labels the labels have no end. Put a line --- below the last one."
                .into(),
        ]
    );
}

#[test]
fn an_index_that_lore_wrote_is_no_document() {
    let root = scratch("documents-generated");
    write(&root, "lore.yaml", SETTINGS);
    let index = common::lore(["index".as_ref(), root.as_os_str()]);
    assert_eq!(index.code, 0, "{}", index.stderr);
    assert!(root.join("index.md").is_file());
    let all = collection(&root);
    assert!(all.documents.is_empty(), "{:?}", all.documents);
}

#[cfg(unix)]
#[test]
fn g14_links_are_not_followed_and_one_that_leaves_is_named() {
    use std::os::unix::fs::symlink;
    let base = scratch("documents-links");
    let root = base.join("docs");
    write(&base, "outside/hidden.md", NOTE);
    write(&root, "lore.yaml", SETTINGS);
    write(&root, "a.md", NOTE);
    symlink(base.join("outside"), root.join("shared")).unwrap();
    symlink("../outside/hidden.md", root.join("file.md")).unwrap();
    symlink("a.md", root.join("inside.md")).unwrap();
    symlink("gone.md", root.join("nowhere.md")).unwrap();
    let all = collection(&root);
    assert_eq!(all.documents.len(), 1);
    assert_eq!(all.outside, ["file.md", "shared"].map(TreePath::from));
    assert!(all.unread.is_empty());
}

#[cfg(unix)]
#[test]
fn a_file_or_folder_without_the_right_to_read_is_named() {
    use std::fs::{set_permissions, Permissions};
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("documents-rights");
    write(&root, "lore.yaml", SETTINGS);
    write(&root, "closed/a.md", NOTE);
    write(&root, "locked.md", NOTE);
    let rights = |name: &str, mode| {
        set_permissions(root.join(name), Permissions::from_mode(mode)).unwrap();
    };
    rights("closed", 0o000);
    rights("locked.md", 0o000);
    // Whoever may read everything, such as root in a container, sees no fault.
    let refused = std::fs::read(root.join("locked.md")).is_err();
    let all = collection(&root);
    rights("closed", 0o755);
    rights("locked.md", 0o644);
    if refused {
        let causes: Vec<(String, Cause)> = all
            .unread
            .iter()
            .map(|u| (u.path.display().into_owned(), u.cause))
            .collect();
        assert_eq!(
            causes,
            [
                ("closed".to_string(), Cause::Folder),
                ("locked.md".to_string(), Cause::File)
            ]
        );
    }
}
