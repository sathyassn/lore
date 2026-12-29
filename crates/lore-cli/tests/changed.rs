//! `lore check --changed` and `lore check` for one document. Each test carries
//! the number of its case in the list of cases for `lore check`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{doc, scratch, snapshot, write, AS_OF, CONFIG};

/// Runs `lore check` with `args` in `folder`, with nothing on the search path,
/// so that Lore could start no other program. Gives the exit code, the lines on
/// standard output and standard error.
fn run(folder: &Path, args: &[&str]) -> (i32, Vec<String>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_lore"))
        .args(["check", "--as-of", AS_OF])
        .args(args)
        .current_dir(folder)
        .env("PATH", "")
        .output()
        .expect("lore runs");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    (
        out.status.code().expect("an exit code"),
        text.lines().map(str::to_string).collect(),
        String::from_utf8(out.stderr).expect("UTF-8"),
    )
}

/// `path:line` of each fault.
fn stops(lines: &[String]) -> Vec<&str> {
    let faults = lines.iter().filter_map(|line| line.strip_prefix("stops "));
    faults
        .map(|line| line.trim_start().split(": ").next().expect("a place"))
        .collect()
}

/// A collection without orphans, in which `old.md` had a broken link before.
fn collection(name: &str, docs: &[(&str, &str)]) -> PathBuf {
    let root = scratch(name);
    let settings = CONFIG.replacen("orphans: stop", "orphans: off", 1);
    write(&root, "lore.yaml", settings);
    write(&root, "old.md", doc("[x](never-there.md)\n"));
    for (path, body) in docs {
        write(&root, path, doc(body));
    }
    root
}

#[test]
fn check_5_only_the_named_documents_are_checked() {
    let root = collection(
        "changed-5",
        &[
            ("a.md", "[b](b.md) [x](gone.md)\n"),
            ("b.md", "[a](a.md)\n"),
            ("deep/c.md", "[a](../a.md) [x](gone.md)\n"),
        ],
    );
    let before = snapshot(&root);

    let (code, lines, _) = run(&root, &["--changed", "a.md", "b.md"]);
    assert_eq!((code, stops(&lines)), (1, vec!["a.md:11"]));
    assert_eq!(lines[0], "2 documents checked, 1 stop, 0 listed");

    // The link from b.md to a.md is looked up in the whole collection.
    let (code, lines, _) = run(&root, &["--changed", "b.md"]);
    assert_eq!(code, 0);
    assert_eq!(lines, ["1 document checked, 0 stop, 0 listed"]);

    // Names are seen from the current folder; the collection lies above it.
    let deep = root.join("deep");
    let (code, lines, _) = run(&deep, &["--changed", "c.md", "../b.md"]);
    assert_eq!((code, stops(&lines)), (1, vec!["deep/c.md:11"]));

    let (_, lines, _) = run(&root, &["--changed", "deep"]);
    assert_eq!(stops(&lines), ["deep/c.md:11"]);

    assert_eq!(snapshot(&root), before);
}

#[test]
fn check_5_without_names_it_stops() {
    let root = collection("changed-5-none", &[]);
    for args in [&["--changed"][..], &["--changed", ""]] {
        let (code, lines, error) = run(&root, args);
        assert_eq!((code, lines.len()), (2, 0));
        assert_eq!(
            error,
            "lore: --changed got no file names. The hook passes them in. For the whole folder \
             run lore check.\n"
        );
    }
}

/// The settings decide about every document, so a change of them counts the
/// whole collection.
#[test]
fn check_5_changed_settings_check_every_document() {
    let root = collection("changed-5-settings", &[("a.md", "[x](gone.md)\n")]);
    let whole = run(&root, &[]);
    assert_eq!(stops(&whole.1), ["a.md:11", "old.md:11"]);
    for name in ["lore.yaml", "./lore.yaml"] {
        assert_eq!(run(&root, &["--changed", name]), whole, "{name}");
    }
    let (_, lines, _) = run(&root, &["--changed", "a.md", "lore.yaml"]);
    assert_eq!(lines, whole.1);
}

#[test]
fn check_5_a_name_that_is_no_document_is_passed_over() {
    let root = collection("changed-5-other", &[]);
    write(&root, "picture.png", "picture");
    write(&root, "main.rs", "source");
    let (code, lines, _) = run(&root, &["--changed", "main.rs", "../elsewhere.txt"]);
    assert_eq!(code, 0);
    assert_eq!(lines, ["0 documents checked, 0 stop, 0 listed"]);
    // A picture is no document either, but check-9 asks for a note.
    let (code, lines, _) = run(&root, &["--changed", "picture.png", "../elsewhere.txt"]);
    assert_eq!(code, 0);
    assert_eq!(lines[0], "0 documents checked, 0 stop, 1 listed");
    assert!(lines[1].starts_with("listed  picture.png: not labelled yet"));
}

#[test]
fn check_5_one_document_by_its_name() {
    let root = collection(
        "changed-one",
        &[
            ("insurance/car.md", "[x](gone.md)\n"),
            ("insurance/flat.md", "[car](car.md)\n"),
        ],
    );
    let (code, lines, _) = run(&root, &["insurance/car.md"]);
    assert_eq!((code, stops(&lines)), (1, vec!["insurance/car.md:11"]));
    assert_eq!(lines[0], "1 document checked, 1 stop, 0 listed");

    // The collection is that of the document, not that of the current folder.
    let flat = root.join("insurance/flat.md");
    let (code, lines, _) = run(Path::new("/"), &[flat.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert_eq!(lines, ["1 document checked, 0 stop, 0 listed"]);

    write(&root, "insurance/car.pdf", "scan");
    let (code, _, error) = run(&root, &["insurance/car.pdf"]);
    assert_eq!(code, 2);
    assert!(
        error.starts_with("lore: insurance/car.pdf was not checked."),
        "{error}"
    );
    let (code, _, error) = run(&root, &["insurance/gone.md"]);
    assert_eq!(code, 2);
    assert!(error.contains("insurance/gone.md"), "{error}");
}

#[test]
fn check_45_every_document_that_links_to_a_deleted_one() {
    let root = collection(
        "changed-45",
        &[
            ("guides/inline.md", "[car](../cars/my%20car.md#costs)\n"),
            ("guides/root.md", "[car](/cars/my%20car.md)\n"),
            ("guides/wiki.md", "[[My car|the car]]\n"),
            (
                "guides/html.md",
                "<a href=\"../cars/my%20car.md\">car</a>\n",
            ),
            (
                "guides/definition.md",
                "[car][c]\n\n[c]: <../cars/my car.md>\n",
            ),
            ("guides/folder.md", "[cars](../cars/)\n"),
            ("guides/space.md", "[[my car]] (../cars/my%20car.md)\n"),
            ("guides/other.md", "[car](my%20car.md) [[our car]]\n"),
        ],
    );
    let labels = "about: ../cars/my car.md\nsource: synthetic\n";
    let about = doc("").replacen("source: synthetic\n", labels, 1);
    write(&root, "guides/label.md", about);

    let (code, lines, _) = run(&root, &["--changed", "cars/my car.md"]);
    assert_eq!(code, 1);
    assert_eq!(
        stops(&lines),
        [
            "guides/definition.md:13",
            "guides/folder.md:11",
            "guides/html.md:11",
            "guides/inline.md:11",
            "guides/label.md:7",
            "guides/root.md:11",
            "guides/space.md:11",
            "guides/wiki.md:11",
        ]
    );

    // A deleted file that nobody links to stops nothing.
    let (code, lines, _) = run(&root, &["--changed", "cars/bike.md"]);
    assert_eq!((code, stops(&lines)), (1, vec!["guides/folder.md:11"]));
    let (code, lines, _) = run(&root, &["--changed", "bikes/bike.md"]);
    assert_eq!(code, 0);
    assert_eq!(lines, ["0 documents checked, 0 stop, 0 listed"]);
}

#[test]
fn check_45_a_moved_document_is_a_deleted_and_a_new_one() {
    let root = collection(
        "changed-45-moved",
        &[
            ("car.md", ""),
            ("index.md", "[car](car.md)\n"),
            ("wiki.md", "[[car]]\n"),
        ],
    );
    fs::create_dir(root.join("cars")).unwrap();
    fs::rename(root.join("car.md"), root.join("cars/car.md")).unwrap();
    let (code, lines, _) = run(&root, &["--changed", "car.md", "cars/car.md"]);
    // The page name still finds the document in its new folder.
    assert_eq!((code, stops(&lines)), (1, vec!["index.md:11"]));
    assert_eq!(lines[0], "2 documents checked, 1 stop, 0 listed");

    // Only the capitals change. On some disks the old name still opens it.
    fs::rename(root.join("cars/car.md"), root.join("cars/Car.md")).unwrap();
    write(&root, "index.md", doc("[car](cars/car.md)\n"));
    let (code, lines, _) = run(&root, &["--changed", "cars/car.md", "cars/Car.md"]);
    assert_eq!((code, stops(&lines)), (1, vec!["index.md:11"]));
}

#[test]
fn check_45_a_deleted_file_elsewhere_in_the_repository() {
    let base = scratch("changed-45-outside");
    write(&base, ".git/HEAD", "ref\n");
    let settings = CONFIG.replacen("orphans: stop", "orphans: off", 1);
    write(&base, "docs/lore.yaml", settings);
    write(&base, "docs/a.md", doc("[code](../src/main.rs)\n"));
    write(&base, "docs/b.md", doc("[code](../src/lib.rs)\n"));
    let docs = base.join("docs");
    let (code, lines, _) = run(&docs, &["--changed", "../src/main.rs"]);
    assert_eq!((code, stops(&lines)), (1, vec!["a.md:11"]));
}
