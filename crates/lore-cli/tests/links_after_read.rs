//! Links that the outside read of 24 December found to be judged wrongly.
//! Each test carries the number of its case in the list of cases for
//! `lore check`.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{doc, scratch, write, AS_OF, CONFIG};

/// A collection without orphans in `docs`, inside a repository.
fn collection(name: &str, docs: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    let base = scratch(name);
    let root = base.join("docs");
    write(&base, ".git/HEAD", "ref\n");
    let settings = CONFIG
        .replacen("orphans: stop", "orphans: off", 1)
        .replacen("labels:\n", "labels:\n  resource: {form: path}\n", 1);
    let more = "always_optional: [resource]\n";
    write(&root, "lore.yaml", format!("{settings}{more}"));
    for (path, body) in docs {
        write(&root, path, doc(body));
    }
    (base, root)
}

/// The exit code and the lines of `lore check` with `args` in `folder`. A run
/// that has not ended after 20 seconds waits for something and is stopped.
fn run(folder: &Path, args: &[&str]) -> (i32, Vec<String>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_lore"))
        .args(["check", "--as-of", AS_OF])
        .args(args)
        .current_dir(folder)
        .stdout(Stdio::piped())
        .spawn()
        .expect("lore runs");
    let start = Instant::now();
    while child.try_wait().expect("a state").is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            child.kill().expect("lore is stopped");
            panic!("lore does not end");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let out = child.wait_with_output().expect("the output");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    (
        out.status.code().expect("an exit code"),
        text.lines().map(str::to_string).collect(),
    )
}

/// `path:line` of each fault.
fn stops(lines: &[String]) -> Vec<&str> {
    let faults = lines.iter().filter_map(|line| line.strip_prefix("stops "));
    faults
        .map(|line| line.trim_start().split(": ").next().expect("a place"))
        .collect()
}

#[test]
fn check_44_every_folder_on_the_way_out_has_to_exist() {
    let (base, root) = collection(
        "after-read-44",
        &[(
            "a.md",
            "[ok](../src/../notes.txt)\n[missing](../missing/../notes.txt)\n\
             [file](../notes.txt/../src/main.rs)\n[capitals](../SRC/../notes.txt)\n\
             [inside](gone/../../notes.txt)\n",
        )],
    );
    write(&base, "notes.txt", "notes");
    write(&base, "src/main.rs", "fn main() {}\n");
    let (code, lines) = run(&root, &[]);
    assert_eq!(code, 1);
    assert_eq!(stops(&lines), ["a.md:12", "a.md:13", "a.md:14", "a.md:15"]);
}

#[test]
fn check_31_a_page_name_may_hold_the_sign_of_a_mark() {
    let (_, root) = collection(
        "after-read-31",
        &[
            ("Budget^2027.md", "## Plan ^ 1\n"),
            ("Budget.md", ""),
            (
                "a.md",
                "[[Budget^2027]] [[Budget^2027#Plan ^ 1]]\n[[Budget^2028]]\n\
                 [[Budget^2027#None ^ 1]]\n[[Budget#^a1]] [[Budget#Part#^a1]]\n",
            ),
        ],
    );
    let (code, lines) = run(&root, &[]);
    assert_eq!(code, 1);
    assert_eq!(stops(&lines), ["a.md:12", "a.md:13"]);
    assert!(
        lines[3].starts_with("listed  a.md:14: 2 block marks (^) were not checked"),
        "{lines:?}"
    );
}

#[cfg(unix)]
#[test]
fn check_45_a_link_to_a_symbolic_link_to_a_deleted_file() {
    use std::os::unix::fs::symlink;

    let (_, root) = collection(
        "after-read-45",
        &[
            ("alias.md.txt", ""),
            ("one.md", "[a](alias.md)\n"),
            ("two.md", "[a](second.md)\n"),
            ("folder.md", "[a](moved/old.md)\n"),
            ("other.md", "[a](elsewhere.md)\n"),
            ("guides/a.md", ""),
        ],
    );
    symlink("old.md", root.join("alias.md")).unwrap();
    symlink("alias.md", root.join("second.md")).unwrap();
    symlink("guides", root.join("moved")).unwrap();
    symlink("not-named.md", root.join("elsewhere.md")).unwrap();
    let (code, lines) = run(&root, &["--changed", "old.md"]);
    assert_eq!((code, stops(&lines)), (1, vec!["one.md:11", "two.md:11"]));
    let (code, lines) = run(&root, &["--changed", "guides/old.md"]);
    assert_eq!((code, stops(&lines)), (1, vec!["folder.md:11"]));
}

/// A named limit: directly behind a symbolic link to a folder, the check of the
/// whole folder goes up from the target of the link, as the file system does.
/// `--changed` compares a deleted file with the text of the path.
#[cfg(unix)]
#[test]
fn check_44_and_45_going_up_behind_a_symbolic_link() {
    let (_, root) = collection(
        "after-read-up",
        &[
            ("text.md", ""),
            ("guides/target.md", ""),
            ("guides/deep/a.md", ""),
            ("a.md", "[a](jump/../text.md)\n[b](jump/../target.md)\n"),
        ],
    );
    std::os::unix::fs::symlink("guides/deep", root.join("jump")).unwrap();
    let (code, lines) = run(&root, &[]);
    assert_eq!((code, stops(&lines)), (1, vec!["a.md:11"]));

    std::fs::remove_file(root.join("guides/target.md")).unwrap();
    let (code, lines) = run(&root, &[]);
    assert_eq!((code, stops(&lines)), (1, vec!["a.md:11", "a.md:12"]));
    let (code, _) = run(&root, &["--changed", "guides/target.md"]);
    assert_eq!(code, 0);
}

/// Behind a symbolic link the file system goes up from the real folder, also
/// on the way through the repository.
#[cfg(unix)]
#[test]
fn check_44_going_up_behind_a_symbolic_link_in_the_repository() {
    let (base, root) = collection(
        "after-read-44-up",
        &[(
            "a.md",
            "[ok](../jump/../extra/../ok.txt)\n[only at the top](../jump/../src/../ok.txt)\n\
             [capitals](../JUMP/../ok.txt)\n[more capitals](../jump/../Extra/../ok.txt)\n\
             [no folder](../jump/../ok.txt/)\n[gone](../jump/../gone.txt)\n\
             [ok, a folder](../jump/../extra/)\n[a file is no folder](../jump/../ok.txt/../ok.txt)\n",
        )],
    );
    write(&base, "sub/deep/x.txt", "");
    write(&base, "sub/extra/x.txt", "");
    write(&base, "sub/ok.txt", "");
    write(&base, "src/main.rs", "");
    std::os::unix::fs::symlink("sub/deep", base.join("jump")).unwrap();
    let (code, lines) = run(&root, &[]);
    assert_eq!(code, 1);
    let expected = [12, 13, 14, 15, 16, 18].map(|line| format!("a.md:{line}"));
    assert_eq!(stops(&lines), expected);
}

/// As written the path leaves the collection. On the disk it never does.
#[cfg(unix)]
#[test]
fn check_44_a_link_inside_that_goes_up_twice_stays_inside() {
    let (base, root) = collection(
        "after-read-44-inside",
        &[
            ("text.md", ""),
            ("guides/deep/b.md", ""),
            (
                "a.md",
                "[ok](in/../../text.md)\n[gone](in/../../gone.md)\n\
                 [capitals](in/../../TEXT.md)\n[capitals](in/../Deep/b.md)\n",
            ),
        ],
    );
    // What stands at the path as written is not what the link leads to.
    write(&base, "gone.md", "");
    std::os::unix::fs::symlink("guides/deep", root.join("in")).unwrap();
    let (code, lines) = run(&root, &[]);
    assert_eq!(
        (code, stops(&lines)),
        (1, vec!["a.md:12", "a.md:13", "a.md:14"])
    );
    // The link counts for its document, and the others do not.
    let settings = std::fs::read_to_string(root.join("lore.yaml")).unwrap();
    let settings = settings.replacen("orphans: off", "orphans: stop", 1);
    write(&root, "lore.yaml", settings);
    let (_, lines) = run(&root, &[]);
    let alone = |line: &&String| line.contains("text.md: nobody");
    assert_eq!(lines.iter().find(alone), None, "{lines:?}");
}

#[cfg(unix)]
#[test]
fn check_5_a_named_file_that_is_not_ordinary_is_never_opened() {
    let (base, root) = collection("after-read-5", &[("a.md", "")]);
    write(&base, "outside.md", doc(""));
    std::os::unix::fs::symlink("../outside.md", root.join("link.md")).unwrap();
    let made = Command::new("mkfifo")
        .arg(root.join("pipe.md"))
        .status()
        .expect("mkfifo runs");
    assert!(made.success());
    let (code, lines) = run(&root, &["--changed", "a.md", "link.md", "pipe.md"]);
    assert_eq!(code, 0);
    // The link is named, but neither it nor the pipe counts as read.
    assert_eq!(lines[0], "1 document checked, 0 stop, 1 listed");
}

#[cfg(unix)]
#[test]
fn check_8_a_label_that_leaves_through_a_symbolic_link() {
    let (base, root) = collection("after-read-8", &[]);
    write(&base, "elsewhere/car.pdf", "scan");
    std::os::unix::fs::symlink("../elsewhere", root.join("shared")).unwrap();
    let labels = "resource: shared/car.pdf\nsource: synthetic\n";
    let note = doc("").replacen("source: synthetic\n", labels, 1);
    write(&root, "car.md", note);
    let labels = "resource: ../elsewhere/car.pdf\nsource: synthetic\n";
    let note = doc("").replacen("source: synthetic\n", labels, 1);
    write(&root, "written.md", note);
    let (code, lines) = run(&root, &[]);
    assert_eq!(code, 1);
    // The second one is reported once, by the check of labels.
    assert_eq!(stops(&lines), ["car.md:7", "written.md:7"]);
    assert_eq!(
        lines[1],
        "stops   car.md:7: resource shared/car.pdf leaves the collection through a symbolic \
         link. Correct the path."
    );
}
