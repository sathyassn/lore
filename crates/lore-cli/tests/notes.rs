//! Files that are not Markdown and the notes that describe them, and papers in
//! the inbox. Each test carries the number of its case in the list of cases for
//! `lore check`.

mod common;

use std::path::{Path, PathBuf};

use common::{check, doc, lore, scratch, write, CONFIG};
use lore_core::{documents, load_config, Date};

const NOTHING: (i32, Vec<String>) = (0, Vec::new());

/// A collection without orphans, with the lines `settings` in `lore.yaml`.
fn collection(name: &str, settings: &str, docs: &[(&str, &str)]) -> PathBuf {
    let root = scratch(name);
    let common = CONFIG
        .replacen("orphans: stop", "orphans: off", 1)
        .replacen("labels:\n", "labels:\n  resource: {form: path}\n", 1);
    let text = format!("{common}always_optional: [resource]\n{settings}");
    write(&root, "lore.yaml", text);
    for (path, body) in docs {
        write(&root, path, doc(body));
    }
    root
}

/// A note with the label `resource`.
fn note(resource: &str) -> String {
    let labels = format!("resource: {resource}\nsource: synthetic\n");
    doc("").replacen("source: synthetic\n", &labels, 1)
}

/// The exit code and the lines of the report below the totals.
fn report(root: &Path, args: &[&str]) -> (i32, Vec<String>) {
    let out = check(root, args);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
    let lines = out.stdout.lines().skip(1).map(str::to_string);
    (out.code, lines.collect())
}

/// The files that a report names as without a note.
fn without_note(lines: &[String]) -> Vec<&str> {
    let named = lines.iter().filter_map(|line| {
        let (place, _) = line.split_once(": not labelled yet")?;
        place.split_whitespace().nth(1)
    });
    named.collect()
}

#[test]
fn check_9_a_file_without_a_note_is_listed() {
    let root = collection("notes-9", "", &[("a.md", "")]);
    for name in ["scan-0500.pdf", "scan.PDF", "IMG_1.JPG", "sheet.xlsx"] {
        write(&root, &format!("insurance/{name}"), "paper");
    }
    for name in ["drawing.svg", "main.rs", "pdf", ".pdf"] {
        write(&root, &format!("insurance/{name}"), "no paper");
    }
    let (code, lines) = report(&root, &[]);
    assert_eq!(code, 0);
    assert_eq!(
        without_note(&lines),
        [
            "insurance/IMG_1.JPG",
            "insurance/scan-0500.pdf",
            "insurance/scan.PDF",
            "insurance/sheet.xlsx"
        ]
    );
    assert_eq!(
        lines[1],
        "listed  insurance/scan-0500.pdf: not labelled yet. Write a note beside it: \
         insurance/scan-0500.md"
    );
    let hidden = check(&root, &["--hide-paths"]).stdout;
    assert!(!hidden.contains("scan"), "{hidden}");
}

#[test]
fn check_9_the_settings_name_the_kinds_and_may_stop() {
    let docs = [("a.md", "")];
    for (name, settings, code, named) in [
        ("kinds", "note_for: [.SVG]\n", 0, vec!["drawing.svg"]),
        ("none", "note_for: []\n", 0, vec![]),
        ("excluded", "exclude: ['*.pdf']\n", 0, vec![]),
    ] {
        let root = collection(&format!("notes-9-{name}"), settings, &docs);
        write(&root, "drawing.svg", "drawing");
        write(&root, "scan.pdf", "paper");
        let (got, lines) = report(&root, &[]);
        assert_eq!((got, without_note(&lines)), (code, named), "{name}");
    }
    for (switch, code, named) in [("stop", 1, 1), ("list", 0, 1), ("off", 0, 0)] {
        let root = collection(&format!("notes-9-{switch}"), "", &docs);
        write(&root, "scan.pdf", "paper");
        let settings = std::fs::read_to_string(root.join("lore.yaml")).unwrap();
        let to = format!("checks: {{without_note: {switch}, ");
        write(&root, "lore.yaml", settings.replacen("checks: {", &to, 1));
        let (got, lines) = report(&root, &[]);
        assert_eq!((got, lines.len()), (code, named), "{switch}: {lines:?}");
    }
}

#[test]
fn check_9_one_note_for_several_files() {
    let root = collection("notes-9-several", "", &[("Flat.md", "")]);
    write(&root, "car.md", note("[car.pdf, back.jpg]"));
    write(&root, "house.md", note("/papers/deed.pdf"));
    for name in [
        "car.pdf",
        "back.jpg",
        // The same name as a note is enough, without regard to capitals.
        "car.png",
        "flat.pdf",
        "papers/deed.pdf",
        // The note `car.md` lies in another folder.
        "papers/car.pdf",
    ] {
        write(&root, name, "paper");
    }
    let (code, lines) = report(&root, &[]);
    assert_eq!((code, without_note(&lines)), (0, vec!["papers/car.pdf"]));

    let settings = load_config(&root.join("lore.yaml")).unwrap();
    let all = documents::read(&root, &settings).unwrap();
    let notes: Vec<(String, Vec<String>)> = all
        .notes
        .iter()
        .map(|(note, files)| {
            let files = files.iter().map(|file| file.display().into_owned());
            (note.display().into_owned(), files.collect())
        })
        .collect();
    let of = |note: &str, files: &[&str]| {
        let files = files.iter().map(|file| (*file).to_string());
        (note.to_string(), files.collect::<Vec<String>>())
    };
    assert_eq!(
        notes,
        [
            of("Flat.md", &["flat.pdf"]),
            of("car.md", &["car.pdf", "back.jpg", "car.png"]),
            of("house.md", &["papers/deed.pdf"]),
        ]
    );
    assert_eq!(all.without_note, ["papers/car.pdf".into()]);
}

#[test]
fn check_9_a_file_belongs_to_the_note_that_names_it() {
    // `car.md` has the name of the file, but `papers.md` names the file.
    let root = collection("notes-9-named", "", &[("car.md", ""), ("README.md", "")]);
    write(&root, "papers.md", note("car.pdf"));
    write(&root, "car.pdf", "paper");
    // A page without labels is no note.
    write(&root, "README.pdf", "paper");
    let settings = load_config(&root.join("lore.yaml")).unwrap();
    let mut settings = settings;
    settings.without_labels = vec![lore_core::glob::Glob::new("README.md").unwrap()];
    let all = documents::read(&root, &settings).unwrap();
    let notes: Vec<_> = all.notes.keys().map(|note| note.display()).collect();
    assert_eq!(notes, ["papers.md"]);
    assert_eq!(all.without_note, ["README.pdf".into()]);
}

#[test]
fn check_9_a_picture_that_a_document_shows_needs_no_note() {
    let settings = "addresses: [{begins: /img, folder: pictures}]\n";
    let body = "![a](pictures/inline.png) ![b][x] ![[wiki.png]]\n\
                <img src=\"pictures/html.jpg\"> ![c](/img/mapped.png)\n\
                [d](pictures/linked.png) `![e](pictures/code.png)`\n\n\
                [x]: pictures/defined.png\n[y]: pictures/unused.png\n";
    let root = collection("notes-9-pictures", settings, &[("guides/a.md", "")]);
    write(&root, "guide.md", doc(body));
    // A page without labels shows a picture too.
    write(
        &root,
        "guides/README.md",
        doc("![f](../pictures/page.png)\n"),
    );
    for name in [
        "inline.png",
        "defined.png",
        "wiki.png",
        "html.jpg",
        "mapped.png",
        "linked.png",
        "code.png",
        "unused.png",
        "page.png",
    ] {
        write(&root, &format!("pictures/{name}"), "picture");
    }
    let (code, lines) = report(&root, &[]);
    assert_eq!(code, 0);
    assert_eq!(
        without_note(&lines),
        [
            "pictures/code.png",
            "pictures/linked.png",
            "pictures/unused.png"
        ]
    );
}

#[test]
fn check_43_a_paper_in_the_inbox_is_listed_after_seven_days() {
    let today = Date::today_utc().days_since_epoch();
    let root = collection("notes-43", "", &[("a.md", "")]);
    write(&root, "inbox/scan-0390.pdf", "paper");
    write(&root, "inbox/2026/letter.md", "# Letter\n");
    write(&root, "inbox/setup.exe", "program");
    let on = |days: i64| {
        let day = Date::from_days_since_epoch(today + days).to_string();
        let args = ["check".as_ref(), root.as_os_str(), "--as-of".as_ref()];
        let out = lore(args.into_iter().chain([day.as_ref()]));
        let lines: Vec<String> = out.stdout.lines().map(str::to_string).collect();
        (out.code, lines)
    };
    // The labels of `a.md` are too old by then, which is another hint.
    let named = |days: i64| {
        let (code, lines) = on(days);
        assert_eq!(code, 0, "{lines:?}");
        assert!(without_note(&lines).is_empty(), "{lines:?}");
        let text = lines.join("\n");
        assert!(!text.contains("Not labelled yet"), "{text}");
        assert!(!text.contains("setup.exe"), "{text}");
        let papers = lines.into_iter().filter(|line| line.contains("inbox/"));
        papers.collect::<Vec<String>>()
    };
    assert_eq!(named(6), Vec::<String>::new());
    assert_eq!(
        named(12),
        [
            "listed  inbox/2026/letter.md: in the inbox for 12 days. File it in the folder of its \
             type.",
            "listed  inbox/scan-0390.pdf: in the inbox for 12 days. File it in the folder of its \
             type.",
        ]
    );
}

/// The day of the last change of a scan says nothing about the inbox.
#[cfg(unix)]
#[test]
fn check_43_an_old_scan_that_arrives_today_is_new() {
    let root = collection("notes-43-old", "", &[]);
    write(&root, "inbox/scan.pdf", "paper");
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let file = std::fs::File::options()
        .write(true)
        .open(root.join("inbox/scan.pdf"))
        .unwrap();
    file.set_modified(long_ago).unwrap();
    let today = Date::today_utc().to_string();
    let out = lore([
        "check".as_ref(),
        root.as_os_str(),
        "--as-of".as_ref(),
        today.as_ref(),
    ]);
    assert_eq!(out.stdout, "0 documents checked, 0 stop, 0 listed\n");
}

#[test]
fn check_43_the_settings_name_another_inbox() {
    let settings =
        "inbox: incoming\nchecks: {unlabelled: stop, orphans: off, without_note: stop}\n";
    let root = collection("notes-43-other", "", &[]);
    let text = std::fs::read_to_string(root.join("lore.yaml")).unwrap();
    let text = text.replacen("checks: {orphans: off, unlabelled: stop}\n", settings, 1);
    write(&root, "lore.yaml", text);
    write(&root, "incoming/scan.pdf", "paper");
    write(&root, "incoming/letter.md", "# Letter\n");
    assert_eq!(report(&root, &[]), NOTHING);
    // A folder whose name only begins like the inbox is another folder.
    write(&root, "incoming-2/scan.pdf", "paper");
    let (code, lines) = report(&root, &[]);
    assert_eq!(
        (code, without_note(&lines)),
        (1, vec!["incoming-2/scan.pdf"])
    );

    let settings = load_config(&root.join("lore.yaml")).unwrap();
    let all = documents::read(&root, &settings).unwrap();
    let inbox: Vec<_> = all.in_inbox.iter().map(|p| p.path.display()).collect();
    assert_eq!(inbox, ["incoming/letter.md", "incoming/scan.pdf"]);
    // `lore find` counts both kinds of papers without labels.
    assert_eq!((all.unlabelled, all.without_note.len()), (1, 2));
}

/// The dates of the files differ in every copy of a collection, so the index
/// does not hold them.
#[test]
fn check_43_the_index_does_not_depend_on_the_inbox() {
    let today = Date::today_utc().days_since_epoch();
    let root = collection("notes-43-index", "", &[]);
    let fresh = Date::from_days_since_epoch(today).to_string();
    let labels = doc("[me](a.md)\n").replace("2026-06-01", &fresh);
    write(&root, "a.md", labels);
    write(&root, "inbox/scan.pdf", "paper");
    let outputs = ["index-1.md", "index-2.md"].map(|name| {
        let day = if name == "index-1.md" {
            today
        } else {
            today + 12
        };
        let day = Date::from_days_since_epoch(day).to_string();
        let target = scratch(&format!("notes-43-out-{name}")).join(name);
        let args = ["index".as_ref(), root.as_os_str(), "--as-of".as_ref()];
        let more = [day.as_ref(), "--output".as_ref(), target.as_os_str()];
        let out = lore(args.into_iter().chain(more));
        assert_eq!(out.code, 0, "{}", out.stderr);
        let text = std::fs::read_to_string(target).unwrap();
        // The first line holds the day of the run.
        text.split_once('\n').unwrap().1.to_string()
    });
    assert!(outputs[0].contains("scan.pdf"), "{}", outputs[0]);
    assert_eq!(outputs[0], outputs[1]);
}
