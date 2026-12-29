//! `--` ends the options: every argument behind it is a path, also one that
//! begins with a dash.

mod common;

use std::path::Path;
use std::process::Command;

use common::{doc, scratch, write, CONFIG};

/// A folder that holds a clean tree called `-notes.md`.
fn beside_a_dashed_tree(name: &str) -> std::path::PathBuf {
    let base = scratch(name);
    write(&base, "-notes.md/lore.yaml", CONFIG);
    write(&base, "-notes.md/README.md", doc("# Home\n"));
    base
}

/// The exit code, standard output and standard error of `lore` in `folder`.
fn lore_in(folder: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_lore"))
        .args(args)
        .current_dir(folder)
        .output()
        .expect("lore runs");
    (
        out.status.code().expect("lore exits with a code"),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// What holds for `--` in every command.
fn check_dashes(command: &str, base: &Path) {
    let date: &[&str] = match command {
        "privacy" => &[],
        _ => &["--as-of", "2026-06-30"],
    };
    let flag = match command {
        "index" => "--reveal-paths",
        _ => "--hide-paths",
    };
    let run = |args: &[&str]| lore_in(base, &[&[command], date, args].concat());

    let (code, _, err) = run(&["-notes.md"]);
    assert_eq!(code, 2, "an option without --");
    assert!(err.contains("unknown option `-notes.md`"), "{err}");

    if command == "index" {
        // The first run writes. After it both calls find the same index.
        let (code, _, err) = run(&[flag, "--", "-notes.md"]);
        assert_eq!(code, 0, "{err}");
    }
    let (code, out, err) = run(&[flag, "--", "-notes.md"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!((code, out, err), run(&[flag, "./-notes.md"]));

    // Behind `--` not even the name of an option is one, nor a second `--`.
    for path in ["--help", flag, "--format=json", "--"] {
        let (code, out, err) = run(&["--", path]);
        assert_eq!(code, 2, "{path}: {out}");
        assert!(!err.contains("unknown option"), "{path}: {err}");
        assert!(!err.contains("missing"), "{path}: {err}");
    }
    let (code, _, err) = run(&["--", "-notes.md", "-more.md"]);
    assert_eq!(code, 2);
    assert!(err.contains("unexpected argument"), "{err}");

    // Without a path behind it, the current folder counts as always.
    let (code, _, err) = lore_in(
        &base.join("-notes.md"),
        &[&[command], date, &["--"]].concat(),
    );
    assert_eq!(code, 0, "{err}");

    // Behind an option that takes a value, `--` is that value.
    let shown: &[&str] = if command == "index" { &[flag] } else { &[] };
    let (code, _, err) = run(&[&["--config", "--", "./-notes.md"], shown].concat());
    assert_eq!(code, 2);
    assert!(err.contains("cannot read --:"), "{err}");
}

#[test]
fn check_reads_a_path_that_begins_with_a_dash() {
    check_dashes("check", &beside_a_dashed_tree("dashes-check"));
}

#[test]
fn index_reads_a_path_that_begins_with_a_dash() {
    check_dashes("index", &beside_a_dashed_tree("dashes-index"));
}

#[test]
fn privacy_reads_a_path_that_begins_with_a_dash() {
    check_dashes("privacy", &beside_a_dashed_tree("dashes-privacy"));
}

#[test]
fn set_reads_a_path_that_begins_with_a_dash_or_holds_a_sign() {
    let folder = scratch("dashes-set");
    write(&folder, "lore.yaml", CONFIG);
    for file in ["-a.md", "title=b"] {
        write(&folder, file, doc("# Old\n"));
        let (code, _, err) = lore_in(&folder, &["set", "title=New", "--write", "--", file]);
        assert_eq!(code, 0, "{err}");
        let text = std::fs::read_to_string(folder.join(file)).unwrap();
        assert!(text.contains("\ntitle: New\n"), "{file}: {text}");
    }
    let (code, _, err) = lore_in(&folder, &["set", "title=C", "-a.md"]);
    assert_eq!(code, 2);
    assert!(err.contains("unknown option -a.md"), "{err}");
}
