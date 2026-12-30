//! The settings file `lore.yaml`: how it is found, and what a fault in it does.
//! The numbers in the names are those of the list of cases.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{scratch, write, AS_OF};

const SETTINGS: &str = "types:\n  note: {}\n";
const NOTE: &str = "---\ntype: note\ntitle: A\ndate: 2026-06-01\n---\n\n# A\n";

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

/// Runs `lore check` in `folder`, with `home` as the home folder.
fn check_in(folder: &Path, home: &Path, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.arg("check")
        .args(args)
        .args(["--as-of", AS_OF])
        .current_dir(folder)
        .env("HOME", home);
    let out = common::run_lore(&mut cmd);
    Run {
        code: out.status.code().expect("an exit code"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// A home folder with a collection `docs` that holds one note in `docs/a/b`.
fn home_with_collection(name: &str) -> PathBuf {
    let home = scratch(name);
    write(&home, "docs/lore.yaml", SETTINGS);
    write(&home, "docs/README.md", "# Home\n\n[A](a/b/note.md)\n");
    write(&home, "docs/a/b/note.md", NOTE);
    home
}

const CLEAN: &str = "2 documents checked, 0 stop, 0 listed\n";

#[test]
fn the_collection_is_found_from_a_folder_below() {
    let home = home_with_collection("settings-below");
    for (folder, args) in [
        ("docs", vec![]),
        ("docs/a/b", vec![]),
        ("", vec!["docs"]),
        ("", vec!["docs/a"]),
    ] {
        let out = check_in(&home.join(folder), &home, &args);
        assert_eq!((out.code, out.stdout.as_str()), (0, CLEAN), "{folder}");
        assert!(out.stderr.is_empty(), "{}", out.stderr);
    }
}

#[test]
fn the_collection_is_found_from_a_file() {
    let home = home_with_collection("settings-file");
    let start = home.join("docs/a/b/note.md");
    let found = lore_core::documents::find_collection(&start).unwrap();
    assert_eq!(found, home.join("docs").canonicalize().unwrap());
}

#[test]
fn the_nearest_settings_count() {
    let home = home_with_collection("settings-nearest");
    write(&home, "docs/a/lore.yaml", SETTINGS);
    let out = check_in(&home.join("docs/a/b"), &home, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains("1 document checked"),
        "only the inner collection is read: {}",
        out.stdout
    );
}

#[test]
fn settings_above_the_home_folder_are_not_used() {
    let above = home_with_collection("settings-above-home");
    let home = above.join("docs/a");
    let out = check_in(&home.join("b"), &home, &[]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert!(out.stderr.contains("lore init"), "{}", out.stderr);
    // The home folder itself may be a collection.
    let home = above.join("docs");
    assert_eq!(check_in(&home.join("a/b"), &home, &[]).code, 0);
}

#[test]
fn a_start_outside_the_home_folder_looks_further_up() {
    let root = home_with_collection("settings-outside-home");
    let home = scratch("settings-outside-home-elsewhere");
    assert_eq!(check_in(&root.join("docs/a/b"), &home, &[]).code, 0);
}

#[test]
fn check_11_without_settings_the_next_step_is_named() {
    let home = scratch("settings-none");
    write(&home, "notes/a.md", NOTE);
    let out = check_in(&home.join("notes"), &home, &[]);
    assert_eq!(out.code, 2);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert!(out.stderr.starts_with("lore: no lore.yaml in "));
    assert!(
        out.stderr
            .ends_with("Make this folder a collection with: lore init\n"),
        "{}",
        out.stderr
    );
}

#[test]
fn check_11_a_fault_in_the_settings_names_its_line() {
    let home = scratch("settings-fault");
    write(&home, "a.md", NOTE);
    for (settings, message) in [
        (
            "types:\n  note:\n    requried: [type]\n",
            "lore.yaml:3: \"requried\" is not a known key. Did you mean \"required\"?",
        ),
        (
            "types:\n  note: {}\nexlcude: []\n",
            "lore.yaml:3: \"exlcude\" is not a known key. Did you mean \"exclude\"?",
        ),
        (
            "types:\n  note: [\n",
            "lore.yaml:3: this cannot be read as YAML",
        ),
        ("", "lore.yaml: types is missing."),
        (
            "enforce: list\ntypes: {}\n",
            "lore.yaml:2: types is empty. Name at least one type of document.",
        ),
        (
            "types:\n  note:\n    successor: {form: id}\nlabels: {replaced_by: {form: text}}\n",
            "lore.yaml:3: form: id looks for the label id, which note does not have.",
        ),
        (
            "types: {}\nweb: true\n",
            "lore.yaml:2: \"web\" is not a known key.",
        ),
    ] {
        write(&home, "lore.yaml", settings);
        let out = check_in(&home, &home, &[]);
        assert_eq!(out.code, 2, "{settings}{}", out.stdout);
        assert!(out.stdout.is_empty(), "{}", out.stdout);
        assert!(out.stderr.contains(message), "{settings}{}", out.stderr);
    }
    write(&home, "lore.yaml", [0xff, 0xfe, 0x00]);
    let out = check_in(&home, &home, &[]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("not UTF-8"), "{}", out.stderr);
}

#[test]
fn init_3_the_old_settings_alone_are_refused_by_every_command() {
    let home = scratch("settings-old-only");
    write(&home, "docs/lore.json", "{\"types\": []}");
    write(&home, "docs/a.md", NOTE);
    for command in ["check", "index", "privacy"] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args([command, "docs"])
            .current_dir(&home)
            .env("HOME", &home);
        let out = common::run_lore(&mut cmd);
        let error = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{command}: {error}");
        assert!(out.stdout.is_empty(), "{command}");
        assert!(
            error.contains("lore.json is not read any more. Write the settings into lore.yaml"),
            "{command}: {error}"
        );
    }
}

#[test]
fn init_3_old_settings_below_a_collection_are_refused() {
    let home = home_with_collection("settings-old-below");
    write(&home, "docs/a/lore.json", "{\"types\": []}");
    let out = check_in(&home.join("docs/a/b"), &home, &[]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert!(
        out.stderr.contains("lore.json is not read any more."),
        "{}",
        out.stderr
    );
}

#[cfg(unix)]
#[test]
fn settings_behind_a_link_out_of_the_collection_end_with_exit_2() {
    let home = home_with_collection("settings-link");
    write(&home, "other/lore.yaml", SETTINGS);
    std::fs::remove_file(home.join("docs/lore.yaml")).unwrap();
    std::os::unix::fs::symlink("../other/lore.yaml", home.join("docs/lore.yaml")).unwrap();
    let out = check_in(&home.join("docs"), &home, &[]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert_eq!(
        out.stderr,
        "lore: lore.yaml is a link that leads out of the collection. Put the file itself there.\n"
    );
}

#[test]
fn init_4_both_settings_files_are_refused_by_every_command() {
    let home = scratch("settings-both");
    write(&home, "docs/lore.json", "{\"types\": []}");
    write(&home, "docs/lore.yaml", SETTINGS);
    for command in ["check", "index", "privacy"] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args([command, "docs"])
            .current_dir(&home)
            .env("HOME", &home);
        let out = common::run_lore(&mut cmd);
        let error = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{command}: {error}");
        assert!(
            error.contains(
                "Two settings files: lore.yaml and lore.json. Lore reads lore.yaml. Remove \
                 lore.json."
            ),
            "{command}: {error}"
        );
    }
}
