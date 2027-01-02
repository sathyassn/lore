//! What holds for all commands alike: settings behind a link out of the
//! collection, and the record of a run that stopped. The numbers in the names
//! are those of the list of rules.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::{outside, record, snapshot, write, Outside};
#[cfg(unix)]
use serde_json::json;

const SETTINGS: &str = "\
checks: {orphans: off}
labels:
  type: {form: word}
  title: {form: text}
  date: {form: date}
  resource: {form: path}
  replaced_by: {form: path}
always_optional: [resource, replaced_by]
types:
  note: {folder: notes, required: [type, title, date]}
";
const NOTE: &str = "---\ntype: note\ntitle: A\ndate: 2026-06-01\n---\n\n# A\n";
const RECORD: &str = ".lore-unfinished.json";
const MOVE: &str = "lore move notes/a.md notes/b.md --write";

/// A call of each command that works in the folder of [`collection`].
const CALLS: [&[&str]; 12] = [
    &["check"],
    &["index"],
    &["find", "a"],
    &["due"],
    &["privacy"],
    &["set", "notes/a.md", "title=B", "--write"],
    &["new", "note", "B", "--write"],
    &["move", "notes/a.md", "notes/c.md", "--write"],
    &["init", "--set", "personal-affairs", "--write"],
    &["adopt", "--write"],
    &[
        "put",
        "../other/scan.pdf",
        "--type=note",
        "--name=b",
        "--write",
    ],
    &[
        "replace",
        "notes/a.md",
        "../other/scan.pdf",
        "--name=b",
        "--write",
    ],
];

/// The commands that write documents.
#[cfg(unix)]
const WRITING: [&str; 7] = ["set", "new", "move", "init", "adopt", "put", "replace"];

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn lore_in(folder: &Path, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(args).current_dir(folder);
    let out = common::run_lore(&mut cmd);
    Run {
        code: out.status.code().expect("an exit code"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// The folder `docs` with one note, and a folder with a scan beside it.
fn collection(name: &str) -> Outside {
    let top = outside(name);
    write(&top, "docs/lore.yaml", SETTINGS);
    write(&top, "docs/notes/a.md", NOTE);
    write(&top, "other/scan.pdf", "scan");
    top
}

/// The call in [`CALLS`] of the command `name`.
fn call_of(name: &str) -> &'static [&'static str] {
    CALLS.iter().find(|call| call[0] == name).expect("a call")
}

#[cfg(unix)]
#[test]
fn every_call_works_without_a_link_and_a_record() {
    for call in CALLS {
        let top = collection(&format!("calls-{}", call[0]));
        let out = lore_in(&top.join("docs"), call);
        assert_eq!((out.code, &*out.stderr), (0, ""), "{call:?}");
    }
}

#[cfg(windows)]
#[test]
fn every_call_works_or_refuses_cleanly_on_windows() {
    for call in CALLS {
        let top = collection(&format!("calls-win-{}", call[0]));
        let out = lore_in(&top.join("docs"), call);
        match call[0] {
            "check" | "find" | "due" | "privacy" | "new" => {
                assert_eq!((out.code, &*out.stderr), (0, ""), "{call:?}");
            }
            _ => {
                assert_eq!(out.code, 2, "{call:?}: {}{}", out.stdout, out.stderr);
                assert!(
                    out.stderr
                        .contains("not supported on Windows in Lore 0.1.0"),
                    "{call:?}: {}",
                    out.stderr
                );
            }
        }
    }
}

/// The message names a missing file in plain words, not in those of Rust.
#[test]
fn g4_a_path_that_does_not_exist_is_named_in_plain_words() {
    let top = collection("missing-path");
    let calls: [&[&str]; 16] = [
        &["move", "gone.md", "new.md"],
        &["put", "gone.pdf", "--type", "note", "--name", "b"],
        &["replace", "gone.md", "notes/a.md"],
        &["check", "--fix", "gone"],
        &["check", "--changed", "notes/a.md", "--config", "gone.yaml"],
        &["check", "gone"],
        &["check", "gone", "--config", "lore.yaml"],
        &["check", "--config", "gone.yaml"],
        &["index", "gone"],
        &["find", "a", "--folder", "gone"],
        &["due", "--folder", "gone"],
        &["privacy", "gone"],
        &["set", "gone.md", "title=B"],
        &["init", "gone", "--set", "personal-affairs"],
        &["adopt", "gone.md"],
        &["set", "notes/a.md", "title=B", "--preview", "gone.json"],
    ];
    for call in calls {
        let out = lore_in(&top.join("docs"), call);
        assert_eq!((out.code, &*out.stdout), (2, ""), "{call:?}");
        let message = "no such file or folder";
        assert!(out.stderr.contains(message), "{call:?}: {}", out.stderr);
    }
}

/// The command stops at a `lore.yaml` that is a link out of the collection,
/// and shows and writes nothing.
#[cfg(unix)]
fn refuses_a_link_out(name: &str) {
    let top = collection(&format!("link-{name}"));
    let docs = top.join("docs");
    // Its text would be a fault in the settings. No message may show it.
    write(&top, "other/lore.yaml", "foreign_key: 1\n");
    fs::remove_file(docs.join("lore.yaml")).unwrap();
    std::os::unix::fs::symlink("../other/lore.yaml", docs.join("lore.yaml")).unwrap();
    let before = snapshot(&top);
    let out = lore_in(&docs, call_of(name));
    assert_eq!((out.code, &*out.stdout), (2, ""), "{name}");
    let message = match name {
        // It takes no link at all.
        "privacy" => "lore.yaml in the tree is a symbolic link",
        _ => "lore.yaml is a link that leads out of the collection.",
    };
    assert!(out.stderr.contains(message), "{name}: {}", out.stderr);
    assert!(!out.stderr.contains("foreign_key"), "{}", out.stderr);
    assert!(before == snapshot(&top), "{name} wrote something");
}

#[cfg(unix)]
#[test]
fn g14_check_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("check");
}

#[cfg(unix)]
#[test]
fn g14_index_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("index");
}

#[cfg(unix)]
#[test]
fn g14_find_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("find");
}

#[cfg(unix)]
#[test]
fn g14_due_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("due");
}

#[cfg(unix)]
#[test]
fn g14_privacy_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("privacy");
}

#[cfg(unix)]
#[test]
fn g14_set_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("set");
}

#[cfg(unix)]
#[test]
fn g14_new_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("new");
}

#[cfg(unix)]
#[test]
fn g14_move_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("move");
}

#[cfg(unix)]
#[test]
fn g14_init_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("init");
}

#[cfg(unix)]
#[test]
fn g14_adopt_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("adopt");
}

#[cfg(unix)]
#[test]
fn g14_put_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("put");
}

#[cfg(unix)]
#[test]
fn g14_replace_refuses_settings_behind_a_link_out() {
    refuses_a_link_out("replace");
}

/// [`collection`] with the record of a move that stopped.
fn stopped(name: &str) -> Outside {
    let top = collection(name);
    write(
        &top,
        &format!("docs/{RECORD}"),
        record_of_a_move(&top).to_string(),
    );
    top
}

fn record_of_a_move(top: &Path) -> serde_json::Value {
    let names = ["notes/a.md", "notes/b.md"];
    record(&top.join("docs"), ("move", &names), MOVE, &[])
}

/// Anybody can write such a file. Its text is repeated only if it says what
/// Lore itself would write there.
#[cfg(unix)]
#[test]
fn g22_nothing_of_a_record_that_does_not_fit_is_repeated() {
    let top = collection("record-false");
    let docs = top.join("docs");
    let whole = docs.canonicalize().unwrap().display().to_string();
    let quoted = lore_edit::init::in_quotes(&whole);
    let init = format!("lore init {quoted} --set personal-affairs --write");
    let fits = record_of_a_move(&top);
    let with = |key: &str, value: serde_json::Value| {
        let mut record = fits.clone();
        record[key] = value;
        record
    };
    let call = |call: &str| with("call", json!(call));
    let mut false_ones = vec![
        json!({"command": "FALSE", "call": "FALSE"}),
        json!({"command": "move", "call": MOVE}),
        with("schema", json!("lore-unfinished/v9")),
        with("command", json!("FALSE")),
        with("command", json!("put")),
        with("names", json!(["FALSE"])),
        with("names", json!(["notes/a.md", "../FALSE.md"])),
        with("names", json!(["notes/a.md", 1, "notes/b.md"])),
        with("writes", json!([{"path": "FALSE"}])),
        with("writes", json!("FALSE")),
        with("writes", json!([{"path": "FALSE\n", "written": true}])),
        with("collection", serde_json::Value::Null),
        call("FALSE"),
        call(""),
        call(&format!("{MOVE}; FALSE")),
        call(&format!("{MOVE}\nFALSE")),
        call(&format!("FALSE && {MOVE}")),
        call("lore move notes/a.md notes/FALSE.md --write"),
        call("lore move notes/a.md notes/b.md --FALSE --write"),
    ];
    let mut an_init = record(&docs, ("init", &["personal-affairs"]), &init, &[]);
    for call in [
        "lore init --set personal-affairs --write",
        "lore init /FALSE --set personal-affairs --write",
        &format!("{init} $(FALSE)"),
    ] {
        an_init["call"] = json!(call);
        false_ones.push(an_init.clone());
    }
    let cause = "is there, but this version of Lore cannot read it.";
    for record in false_ones {
        write(&docs, RECORD, record.to_string());
        for name in [
            "find", "due", "privacy", "check", "set", "new", "move", "adopt", "put", "replace",
        ] {
            let out = lore_in(&docs, call_of(name));
            let said = out.stdout + &out.stderr;
            assert!(said.contains(cause), "{name}, {record}: {said}");
            assert!(!said.contains("FALSE"), "{name}, {record}: {said}");
            assert!(!said.contains(MOVE), "{name}, {record}: {said}");
        }
    }
    // The other forms that Lore itself writes.
    let a = lore_edit::init::in_quotes(&format!("{whole}/notes/a.md"));
    let b = lore_edit::init::in_quotes(&format!("{whole}/notes/b.md"));
    for good in [
        call("lore move notes/a.md notes/b.md --leave-broken --write"),
        call(&format!("lore move {a} {b} --write")),
        record(&docs, ("init", &["personal-affairs"]), &init, &[]),
    ] {
        write(&docs, RECORD, good.to_string());
        let out = lore_in(&docs, call_of("due"));
        let shown = lore_core::unfinished::show_call(good["call"].as_str().unwrap());
        assert!(!shown.contains("[hidden]"), "{shown}");
        let line = format!("Run: {shown}\n");
        assert!(out.stderr.ends_with(&line), "{}", out.stderr);
    }
}

/// The command that a message names works: for each set that exists the call
/// finishes the run, and for any other there is a way to begin anew.
#[cfg(unix)]
#[test]
fn g22_the_command_that_a_record_of_init_leads_to_works() {
    let sets = lore_edit::init::SETS.map(|set| set.name);
    for set in sets.into_iter().chain(["household"]) {
        let top = collection(&format!("record-set-{set}"));
        let docs = top.join("docs");
        let whole = docs.canonicalize().unwrap().display().to_string();
        let whole = lore_edit::init::in_quotes(&whole);
        let call = format!("lore init {whole} --set {set} --write");
        let begun = record(&docs, ("init", &[set]), &call, &[("lore.yaml", true)]);
        write(&docs, RECORD, begun.to_string());
        let is_known = sets.contains(&set);
        let mut named = String::new();
        for name in ["check", "find", "set", "new"] {
            let out = lore_in(&docs, call_of(name));
            let said = out.stdout + &out.stderr;
            assert_eq!(said.contains(set), is_known, "{name}: {said}");
            let command = said.rfind("lore init ").expect("a command");
            named = said[command..].trim_end().to_string();
        }
        if is_known {
            let expected = lore_core::unfinished::show_call(&call);
            assert!(!expected.contains("[hidden]"), "{expected}");
            assert_eq!(named, expected);
            // The path in it may be in quotes.
            let out = lore_in(&docs, &["init", ".", "--set", set, "--write"]);
            assert_eq!(out.code, 0, "{}", out.stderr);
            assert!(!docs.join(RECORD).exists());
            continue;
        }
        for args in [
            &["init"][..],
            &["init", "--moved"],
            &["init", "--set", set, "--write"],
            &["init", "--set", "personal-affairs", "--write"],
        ] {
            let out = lore_in(&docs, args);
            assert_eq!((out.code, &*out.stdout), (2, ""), "{args:?}");
            assert!(out.stderr.trim_end().ends_with(&named), "{}", out.stderr);
            assert!(!out.stderr.contains(set), "{}", out.stderr);
        }
        assert!(docs.join(RECORD).exists());
        let args: Vec<&str> = named.split(' ').skip(1).collect();
        let out = lore_in(&docs, &args);
        assert_eq!((out.code, &*out.stderr), (0, ""), "{named}");
        for set in sets {
            assert!(out.stdout.contains(set), "{}", out.stdout);
        }
    }
}

/// A record says which collection it belongs to.
#[cfg(unix)]
#[test]
fn g21_and_g22_a_record_from_another_folder_stops_and_stays() {
    let top = collection("record-copied");
    let docs = top.join("docs");
    let other = collection("record-copied-from");
    let call = "lore init /x --set personal-affairs --write";
    let from = other.join("docs");
    let copied = record(&from, ("init", &["personal-affairs"]), call, &[]);
    let cause = "was begun in another folder.";
    for (record, way) in [
        (copied, "run in it: lore init --moved --write"),
        (
            record_of_a_move(&other),
            "move it back, finish the run there",
        ),
    ] {
        write(&docs, RECORD, record.to_string());
        let before = snapshot(&top);
        for call in CALLS {
            let out = lore_in(&docs, call);
            let said = out.stdout + &out.stderr;
            assert!(
                said.contains(cause) && said.contains(way),
                "{call:?}: {said}"
            );
            let code = match call[0] {
                "find" | "due" | "privacy" => 0,
                "check" => 1,
                _ => 2,
            };
            assert_eq!(out.code, code, "{call:?}: {said}");
            assert!(!said.contains("Finish the"), "{call:?}: {said}");
        }
        assert!(before == snapshot(&top));
    }
}

#[cfg(unix)]
#[test]
fn g21_no_other_writing_command_begins() {
    let top = stopped("record-writing");
    let before = snapshot(&top);
    for name in WRITING {
        let out = lore_in(&top.join("docs"), call_of(name));
        assert_eq!((out.code, &*out.stdout), (2, ""), "{name}");
        let expected = format!("lore: Finish the move first: {MOVE}\n");
        assert_eq!(out.stderr, expected, "{name}");
    }
    // `check` writes only with `--fix`, and that does not begin either.
    let out = lore_in(&top.join("docs"), &["check", "--fix"]);
    assert_eq!((out.code, &*out.stdout), (2, ""));
    let expected = format!("lore: Finish the move first: {MOVE}\n");
    assert_eq!(out.stderr, expected);
    assert!(before == snapshot(&top));
}

#[test]
fn g22_check_reports_one_fault_with_the_call() {
    let top = stopped("record-check");
    let docs = top.join("docs");
    let line =
        format!("stops   {RECORD}: unfinished move from notes/a.md to notes/b.md. Run: {MOVE}\n");
    // Also when only other files are named.
    for args in [
        &["check"][..],
        &["check", "notes/a.md"],
        &["check", "--changed", "notes/a.md"],
        &["check", "--changed", "notes/gone.md"],
    ] {
        let out = lore_in(&docs, args);
        assert_eq!((out.code, &*out.stderr), (1, ""), "{args:?}");
        let (_, below) = out.stdout.split_once('\n').unwrap();
        assert_eq!(below, line, "{args:?}");
    }
    let out = lore_in(&docs, &["check", "--format", "json"]);
    let report: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(report["findings"][0]["code"], "unfinished-run");
    let out = lore_in(&docs, &["check", "--hide-paths"]);
    assert!(out.stdout.contains(": unfinished move from path#"));
    assert!(!out.stdout.contains("notes/"), "{}", out.stdout);
}

/// `enforce: list` is for faults in documents. A run that stopped is none.
#[test]
fn g22_a_record_stops_whatever_is_enforced() {
    let top = stopped("record-listed");
    let docs = top.join("docs");
    write(&docs, "lore.yaml", format!("enforce: list\n{SETTINGS}"));
    for args in [&["check"][..], &["check", "--changed", "notes/a.md"]] {
        let out = lore_in(&docs, args);
        assert_eq!(out.code, 1, "{args:?}: {}", out.stdout);
        let line = format!("\nstops   {RECORD}: unfinished move");
        assert!(out.stdout.contains(&line), "{}", out.stdout);
        assert!(!out.stdout.contains("enforce"), "{}", out.stdout);
    }
    write(&docs, RECORD, "{");
    let out = lore_in(&docs, &["check"]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    let line = format!("\nstops   {RECORD}: {RECORD} is there, but");
    assert!(out.stdout.contains(&line), "{}", out.stdout);
}

#[cfg(unix)]
#[test]
fn g22_index_writes_nothing_and_leaves_the_old_index() {
    let top = collection("record-index");
    let docs = top.join("docs");
    let args = ["index"];
    assert_eq!(lore_in(&docs, &args).code, 0);
    write(&docs, "notes/c.md", NOTE);
    write(&docs, RECORD, record_of_a_move(&top).to_string());
    let before = snapshot(&top);
    let expected = format!(
        "lore: {RECORD}: unfinished move from notes/a.md to notes/b.md. Run: {MOVE}\n\
         No index is made until that run is finished.\n"
    );
    // Nor does it print one or compare the old one.
    for more in [&[][..], &["--format", "json"], &["--check"]] {
        let out = lore_in(&docs, &[&args, more].concat());
        assert_eq!((out.code, &*out.stdout), (2, ""), "{more:?}");
        assert_eq!(out.stderr, expected, "{more:?}");
    }
    let out = lore_in(&docs, &["index", "--hide-paths"]);
    assert_eq!((out.code, &*out.stdout), (2, ""));
    assert!(out.stderr.contains("Run: path#"), "{}", out.stderr);
    assert!(!out.stderr.contains("notes/"), "{}", out.stderr);
    assert!(before == snapshot(&top));
    // Nothing else kept it from being written.
    fs::remove_file(docs.join(RECORD)).unwrap();
    assert_eq!(lore_in(&docs, &args).code, 0);
}

#[test]
fn g22_find_due_and_privacy_answer_and_say_so() {
    let top = stopped("record-reading");
    let docs = top.join("docs");
    let expected =
        format!("lore: {RECORD}: unfinished move from notes/a.md to notes/b.md. Run: {MOVE}\n");
    for name in ["find", "due", "privacy"] {
        let args = call_of(name);
        let out = lore_in(&docs, args);
        assert_eq!((out.code, &*out.stderr), (0, &*expected), "{name}");
        assert!(!out.stdout.is_empty(), "{name}");
        fs::rename(docs.join(RECORD), docs.join("aside.json")).unwrap();
        let without = lore_in(&docs, args);
        fs::rename(docs.join("aside.json"), docs.join(RECORD)).unwrap();
        assert_eq!(without.stderr, "", "{name}");
        assert_eq!(out.stdout, without.stdout, "{name}");
        let out = lore_in(&docs, &[args, &["--hide-paths"]].concat());
        assert!(out.stderr.contains("Run: path#"), "{name}: {}", out.stderr);
        assert!(!out.stderr.contains("notes/"), "{name}: {}", out.stderr);
    }
}

#[cfg(unix)]
#[test]
fn g22_a_record_that_nobody_can_read_stops_too() {
    let top = collection("record-broken");
    let docs = top.join("docs");
    write(&docs, RECORD, "{");
    let out = lore_in(&docs, &["check"]);
    assert_eq!(out.code, 1);
    let cause = "is there, but this version of Lore cannot read it.";
    assert!(out.stdout.contains(cause), "{}", out.stdout);
    let before = snapshot(&top);
    for name in WRITING {
        let out = lore_in(&docs, call_of(name));
        assert_eq!(out.code, 2, "{name}");
        assert!(out.stderr.contains(cause), "{name}: {}", out.stderr);
    }
    assert!(before == snapshot(&top));
}

#[test]
fn g36_paths_with_a_backslash_are_refused() {
    let top = collection("g36-backslash");
    let docs = top.join("docs");
    write(&docs, "notes/other.md", NOTE);
    write(&docs, "notes/car.pdf", "%PDF");
    write(
        &docs,
        "notes/a.md",
        "---\n\
         type: note\n\
         title: A\n\
         date: 2026-06-01\n\
         resource: 'notes\\car.pdf'\n\
         ---\n\n\
         # A\n\n\
         [other](notes\\other.md)\n\
         [[notes\\other]]\n",
    );

    let checked = lore_in(&docs, &["check"]);
    assert_eq!(checked.code, 1, "{}{}", checked.stdout, checked.stderr);
    assert!(
        checked.stdout.contains(
            "notes/a.md:5: resource notes\\car.pdf uses a backslash. Write paths with /."
        ),
        "{}",
        checked.stdout
    );
    assert!(
        checked
            .stdout
            .contains("notes/a.md:10: notes\\other.md uses a backslash. Write paths with /."),
        "{}",
        checked.stdout
    );
    assert!(
        checked
            .stdout
            .contains("notes/a.md:11: notes\\other uses a backslash. Write paths with /."),
        "{}",
        checked.stdout
    );

    // `lore set` refuses a backslash in a path label before writing.
    let before = fs::read_to_string(docs.join("notes/other.md")).unwrap();
    let set_out = lore_in(&docs, &["set", "notes/other.md", "resource=notes\\car.pdf"]);
    assert_eq!(set_out.code, 2, "{}{}", set_out.stdout, set_out.stderr);
    assert!(
        set_out
            .stderr
            .contains("uses a backslash. Write paths with /."),
        "{}",
        set_out.stderr
    );
    assert!(
        set_out.stderr.contains("Nothing written."),
        "{}",
        set_out.stderr
    );
    assert_eq!(
        fs::read_to_string(docs.join("notes/other.md")).unwrap(),
        before
    );

    // `lore new --name` refuses a backslash on every system.
    let new_out = lore_in(&docs, &["new", "note", "Title", "--name", "sub\\doc"]);
    assert_eq!(
        (new_out.code, new_out.stdout.as_str()),
        (2, ""),
        "{}",
        new_out.stderr
    );
    assert!(
        new_out
            .stderr
            .contains("--name takes the name of a file, without a folder."),
        "{}",
        new_out.stderr
    );

    // `lore.yaml` refuses a backslash in `extends`, `inbox`, and `folder`.
    let bad = outside("g36-bad-config");
    for (name, yaml, expected) in [
        (
            "extends",
            "extends: 'sub\\lore.yaml'\n",
            "is not a file of the collection",
        ),
        (
            "inbox",
            "inbox: 'sub\\drop'\ntypes: {note: {}}\n",
            "is not a folder of the collection",
        ),
        (
            "folder",
            "types: {note: {folder: 'sub\\drop'}}\n",
            "is not a folder of the collection",
        ),
    ] {
        write(&bad, &format!("{name}/lore.yaml"), yaml);
        let cfg_out = lore_in(&bad.join(name), &["check"]);
        assert_eq!(
            cfg_out.code, 2,
            "{name}: {}{}",
            cfg_out.stdout, cfg_out.stderr
        );
        assert!(
            cfg_out.stderr.contains(expected),
            "{name}: {}",
            cfg_out.stderr
        );
    }
}

/// On macOS and Linux, a real file whose name contains a backslash stays
/// reachable by its exact name in links, `%5C` links, and path labels without
/// stopping `lore check` or `lore set`.
#[cfg(unix)]
#[test]
fn g36_real_file_with_backslash_stays_reachable_on_unix() {
    let top = collection("g36-unix-backslash-file");
    let docs = top.join("docs");
    write(&docs, "notes/a\\b.md", NOTE);
    write(&docs, "notes/a\\b.pdf", "%PDF");
    write(&docs, "notes/other.md", NOTE);
    write(
        &docs,
        "notes/a.md",
        "---\n\
         type: note\n\
         title: A\n\
         date: 2026-06-01\n\
         resource: 'a\\b.pdf'\n\
         ---\n\n\
         # A\n\n\
         [exact](a\\b.md)\n\
         [encoded](a%5Cb.md)\n\
         [[a\\b]]\n",
    );

    let checked = lore_in(&docs, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    assert!(checked.stdout.contains(", 0 stop, "), "{}", checked.stdout);
    assert!(
        checked
            .stdout
            .contains("holds a backslash and does not work on Windows."),
        "{}",
        checked.stdout
    );

    // `lore set` accepts a path label naming a real file with a backslash.
    let set_out = lore_in(&docs, &["set", "notes/other.md", "replaced_by=a\\b.md"]);
    assert_eq!(set_out.code, 0, "{}{}", set_out.stdout, set_out.stderr);
}

#[test]
fn g37_paths_with_a_drive_letter_are_refused() {
    let top = collection("g37-drive-letter");
    let docs = top.join("docs");
    write(&docs, "notes/other.md", NOTE);
    write(
        &docs,
        "notes/a.md",
        "---\n\
         type: note\n\
         title: A\n\
         date: 2026-06-01\n\
         resource: 'C:/docs/car.pdf'\n\
         replaced_by: 'C:\\docs\\next.md'\n\
         ---\n\n\
         # A\n\n\
         [one](C:/docs/car.md)\n\
         [two](C:\\docs\\car.md)\n\
         [three](C:car.md)\n\
         <a href=\"\\\\server\\share\\car.md\">unc</a>\n\
         [[C:car.md]]\n\
         [[\\\\server\\share\\car.md]]\n",
    );

    let checked = lore_in(&docs, &["check"]);
    assert_eq!(checked.code, 1, "{}{}", checked.stdout, checked.stderr);
    for expected in [
        "notes/a.md:5: resource C:/docs/car.pdf lies outside the collection. Name a file inside \
         it.",
        "notes/a.md:6: replaced_by C:\\docs\\next.md lies outside the collection. Name a file \
         inside it.",
        "notes/a.md:11: C:/docs/car.md leaves the collection",
        "notes/a.md:12: C:\\docs\\car.md leaves the collection",
        "notes/a.md:13: C:car.md leaves the collection",
        "notes/a.md:14: \\\\server\\share\\car.md leaves the collection",
        "notes/a.md:15: C:car.md leaves the collection",
        "notes/a.md:16: \\\\server\\share\\car.md leaves the collection",
    ] {
        assert!(
            checked.stdout.contains(expected),
            "missing `{expected}` in:\n{}",
            checked.stdout
        );
    }

    // `lore set` refuses a drive letter in a path label before writing.
    for value in ["resource=C:/docs/car.pdf", "resource=C:\\docs\\car.pdf"] {
        let set_out = lore_in(&docs, &["set", "notes/other.md", value]);
        assert_eq!(
            (set_out.code, set_out.stdout.as_str()),
            (2, ""),
            "{value}: {}",
            set_out.stderr
        );
        assert!(
            set_out.stderr.contains("lies outside the collection"),
            "{value}: {}",
            set_out.stderr
        );
    }

    // `lore.yaml` refuses a drive letter in `extends`, `inbox`, and `folder`.
    let bad = outside("g37-bad-config");
    for (name, yaml, expected) in [
        (
            "extends",
            "extends: 'C:/other/lore.yaml'\n",
            "is not a file of the collection",
        ),
        (
            "inbox-slash",
            "inbox: 'C:/drop'\ntypes: {note: {}}\n",
            "is not a folder of the collection",
        ),
        (
            "inbox-rel",
            "inbox: 'C:drop'\ntypes: {note: {}}\n",
            "is not a folder of the collection",
        ),
        (
            "folder-slash",
            "types: {note: {folder: 'C:/drop'}}\n",
            "is not a folder of the collection",
        ),
        (
            "folder-rel",
            "types: {note: {folder: 'C:drop'}}\n",
            "is not a folder of the collection",
        ),
    ] {
        write(&bad, &format!("{name}/lore.yaml"), yaml);
        let cfg_out = lore_in(&bad.join(name), &["check"]);
        assert_eq!(
            cfg_out.code, 2,
            "{name}: {}{}",
            cfg_out.stdout, cfg_out.stderr
        );
        assert!(
            cfg_out.stderr.contains(expected),
            "{name}: {}",
            cfg_out.stderr
        );
    }
}

#[test]
fn g37_a_single_escape_in_a_wikilink_still_finds_its_page() {
    // Every system allows `!` in a file name.
    let top = collection("g37-single-escape");
    let docs = top.join("docs");
    write(&docs, "notes/!car.md", NOTE);
    write(
        &docs,
        "notes/a.md",
        "---\ntype: note\ntitle: A\ndate: 2026-06-01\n---\n\n# A\n\n[[\\!car]]\n",
    );

    let checked = lore_in(&docs, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    assert!(checked.stdout.contains(", 0 stop, "), "{}", checked.stdout);
}

#[test]
fn every_command_hides_home_name_on_missing_collection() {
    let secret_user = "secretaccount99";
    let missing = format!("/home/{secret_user}/lore-does-not-exist-dir");
    let missing_file = format!("{missing}/a.md");
    let missing_pdf = format!("{missing}/scan.pdf");
    let missing_new = format!("{missing}/b.md");

    // Part 1: every path-taking command hides `/home/<user>` via the same helper.
    let path_calls: &[(&str, Vec<&str>)] = &[
        ("check", vec!["check", &missing]),
        ("find", vec!["find", "--folder", &missing, "hello"]),
        ("due", vec!["due", "--folder", &missing]),
        ("index", vec!["index", &missing]),
        ("adopt", vec!["adopt", &missing]),
        ("set", vec!["set", &missing_file, "title=Hello"]),
        ("move", vec!["move", &missing_file, &missing_new]),
        (
            "put",
            vec![
                "put",
                &missing_pdf,
                "--type",
                "note",
                "--name",
                "s",
                "--folder",
                &missing,
            ],
        ),
        (
            "replace",
            vec!["replace", &missing_file, &missing_new, "--folder", &missing],
        ),
        ("init", vec!["init", &missing, "--set", "codeflow"]),
        ("privacy", vec!["privacy", &missing]),
    ];
    for (name, args) in path_calls {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(args);
        let out = common::run_lore(&mut cmd);
        assert_eq!(out.status.code(), Some(2), "{name}");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !combined.contains(secret_user),
            "{name} leaked home user name: {combined}"
        );
        if *name != "move" {
            assert!(
                combined.contains("/home/[hidden]/"),
                "{name} did not hide home user name consistently: {combined}"
            );
        }
    }

    // Part 2: every collection-searching command (including `new`) hides private
    // path segments in its missing-lore.yaml error via the same helper.
    let top = common::scratch("hide-collection-err");
    let secret_segment = "jo@corp.test";
    let empty = top.join(secret_segment).join("empty");
    fs::create_dir_all(&empty).unwrap();
    write(&empty, "a.md", "# A\n");
    write(&empty, "b.md", "# B\n");
    write(&empty, "scan.pdf", "%PDF");

    let missing_yaml_calls: &[(&str, &[&str])] = &[
        ("check", &["check"]),
        ("find", &["find", "hello"]),
        ("due", &["due"]),
        ("index", &["index"]),
        ("adopt", &["adopt"]),
        ("new", &["new", "note", "Hello"]),
        ("set", &["set", "a.md", "title=Hello"]),
        ("move", &["move", "a.md", "c.md"]),
        ("put", &["put", "scan.pdf", "--type", "note", "--name", "s"]),
        ("replace", &["replace", "a.md", "b.md"]),
    ];
    for (name, args) in missing_yaml_calls {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(*args).current_dir(&empty).env("HOME", &top);
        let out = common::run_lore(&mut cmd);
        assert_eq!(out.status.code(), Some(2), "{name}");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !combined.contains(secret_segment),
            "{name} leaked private path segment: {combined}"
        );
        assert!(
            combined.contains("[hidden]") && combined.contains("no lore.yaml in "),
            "{name} did not format missing lore.yaml consistently: {combined}"
        );
    }
}

/// On Windows in Lore 0.1.0, every writing command other than `lore new` is
/// refused as its very first step before anything on disk changes, while
/// reading, checking, and creating new documents work.
#[cfg(windows)]
#[test]
fn windows_writing_commands_refuse_before_touching_disk() {
    let top = collection("windows-refusal");
    let docs = top.join("docs");
    let empty_init = top.join("fresh-init");
    fs::create_dir(&empty_init).unwrap();
    write(&docs, "notes/other.md", NOTE);
    write(&top, "other/scan.pdf", "%PDF");
    write(
        &docs,
        "notes/broken.md",
        "---\ntype: note\ntitle: Broken\ndate: 2026-06-01\n---\n\n[x](missing.md)\n",
    );

    let refused_calls: &[(&Path, &[&str])] = &[
        (&docs, &["set", "notes/a.md", "title=Changed", "--write"]),
        (&docs, &["move", "notes/a.md", "notes/b.md", "--write"]),
        (
            &docs,
            &[
                "put",
                "../other/scan.pdf",
                "--type=note",
                "--name=scan",
                "--write",
            ],
        ),
        (
            &docs,
            &[
                "replace",
                "notes/a.md",
                "../other/scan.pdf",
                "--name=b",
                "--write",
            ],
        ),
        (&docs, &["adopt", "--write"]),
        (
            &docs,
            &[
                "check",
                "--fix",
                "--accept",
                "notes/broken.md:7=other.md",
                "--write",
            ],
        ),
        (
            &empty_init,
            &["init", "--set", "personal-affairs", "--write"],
        ),
        (&docs, &["index"]),
        (
            &docs,
            &[
                "index",
                "--output",
                "out/index.md",
                "--manifest",
                "out/manifest.json",
            ],
        ),
    ];

    for (dir, args) in refused_calls {
        let before = snapshot(&top);
        let out = lore_in(dir, args);
        assert_eq!(
            (out.code, out.stdout.as_str()),
            (2, ""),
            "{args:?}: stderr={}",
            out.stderr
        );
        assert!(
            out.stderr
                .contains("not supported on Windows in Lore 0.1.0"),
            "{args:?}: {}",
            out.stderr
        );
        assert!(
            out.stderr
                .contains("reading, checking, and creating new documents work"),
            "{args:?}: {}",
            out.stderr
        );
        assert_eq!(before, snapshot(&top), "{args:?} changed the folder");
    }

    // Reading, checking, printing index to stdout, and creating a new document work.
    for args in [
        &["find", "a"][..],
        &["due"][..],
        &["privacy"][..],
        &["index", "--format", "markdown"][..],
        &["index", "--format", "json"][..],
    ] {
        let out = lore_in(&docs, args);
        assert_eq!(out.code, 0, "{args:?}: {}{}", out.stdout, out.stderr);
    }
    let created = lore_in(&docs, &["new", "note", "Fresh", "--write"]);
    assert_eq!(created.code, 0, "{}{}", created.stdout, created.stderr);
    assert!(docs.join("notes/fresh.md").is_file());

    // Creating a new document into a missing folder is refused without creating the folder.
    let missing_top = outside("windows-missing-dir");
    let missing_docs = missing_top.join("docs");
    write(&missing_docs, "lore.yaml", SETTINGS);
    let missing_out = lore_in(&missing_docs, &["new", "note", "Fresh", "--write"]);
    assert_eq!(
        missing_out.code, 2,
        "{}{}",
        missing_out.stdout, missing_out.stderr
    );
    assert!(
        missing_out
            .stderr
            .contains("cannot create missing folders safely on this platform in 0.1.0"),
        "{}",
        missing_out.stderr
    );
    assert!(!missing_docs.join("notes").exists());
}

#[test]
fn init_masks_last_folder_name_when_already_a_collection_and_when_inside_one() {
    let top = common::scratch("init-hide-home");
    let secret_folder = "homeowner42@corp.test";
    let col = top.join(secret_folder);
    let sub = col.join("notes");
    fs::create_dir_all(&sub).unwrap();
    write(&col, "lore.yaml", SETTINGS);

    // 1. Running `lore init` on a collection whose last folder name is private.
    let already = lore_in(&col, &["init", "--set", "personal-project"]);
    assert_eq!(already.code, 0, "{}{}", already.stdout, already.stderr);
    assert!(
        !already.stdout.contains(secret_folder) && !already.stderr.contains(secret_folder),
        "lore init leaked private folder name: {}{}",
        already.stdout,
        already.stderr
    );
    assert!(
        already
            .stdout
            .contains("[hidden]/ is already a collection. Nothing to do."),
        "unexpected already-a-collection message: {}",
        already.stdout
    );

    // 2. Running `lore init` in a subfolder of that collection.
    let inside = lore_in(&sub, &["init", "--set", "personal-project"]);
    assert_eq!(inside.code, 2, "{}{}", inside.stdout, inside.stderr);
    assert!(
        !inside.stdout.contains(secret_folder) && !inside.stderr.contains(secret_folder),
        "lore init leaked private folder name in inside-collection error: {}{}",
        inside.stdout,
        inside.stderr
    );
    assert!(
        inside
            .stderr
            .contains("[hidden]/notes lies inside the collection [hidden]/."),
        "unexpected inside-collection message: {}",
        inside.stderr
    );
}

#[cfg(unix)]
mod home_masking_across_writing_commands {
    use super::*;
    use crate::common::Output;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    const FAKE_USER: &str = "reviewuser77";

    fn run_with_home(dir: &Path, home: &Path, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(args).current_dir(dir).env("HOME", home);
        let output = common::run_lore(&mut cmd);
        Output {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stdout_bytes: output.stdout,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            code: output.status.code().unwrap_or(-1),
        }
    }

    fn assert_no_user(label: &str, out: &Output) {
        assert!(
            !out.stdout.contains(FAKE_USER) && !out.stderr.contains(FAKE_USER),
            "{label} leaked made-up home user `{FAKE_USER}`:\nstdout={}\nstderr={}",
            out.stdout,
            out.stderr
        );
    }

    fn setup_home_and_collection(tag: &str) -> (common::Outside, PathBuf, PathBuf) {
        let top = common::outside(tag);
        let home = top.join(FAKE_USER);
        let col = top.join("collection");
        fs::create_dir_all(home.join("Downloads")).unwrap();
        fs::create_dir_all(col.join("notes")).unwrap();
        fs::create_dir_all(col.join("inbox")).unwrap();
        write(
            &col,
            "lore.yaml",
            concat!(
                "inbox: inbox\n",
                "note_for: [pdf]\n",
                "labels:\n",
                "  status: {form: word, words: [active, draft, replaced]}\n",
                "  replaced_by: {form: path}\n",
                "  resource: {form: path}\n",
                "types:\n",
                "  note:\n",
                "    folder: notes\n",
                "    required: [title]\n",
                "    optional: [status, replaced_by, resource]\n",
                "    successor: {label: replaced_by, form: path, closing_word: replaced}\n",
            ),
        );
        (top, home, col)
    }

    #[test]
    fn put_masks_made_up_home_user_in_preview_write_and_errors() {
        let (_top, home, col) = setup_home_and_collection("mask-put");
        let source = home.join("Downloads/scan.pdf");
        fs::write(&source, b"%PDF-1.4\nbody\n").unwrap();
        let missing = home.join("Downloads/missing.pdf");
        let preview_file = home.join("Downloads/put-preview.json");

        // Preview (with source below made-up HOME and collection outside it).
        let preview = run_with_home(
            &col,
            &home,
            &[
                "put",
                source.to_str().unwrap(),
                "--type",
                "note",
                "--name",
                "scan",
                "--save-preview",
                preview_file.to_str().unwrap(),
            ],
        );
        assert_eq!(preview.code, 0, "{}{}", preview.stdout, preview.stderr);
        assert_no_user("put preview", &preview);

        // Normal run (--write) moving source out of made-up HOME into collection.
        let written = run_with_home(
            &col,
            &home,
            &[
                "put",
                source.to_str().unwrap(),
                "--type",
                "note",
                "--name",
                "scan",
                "--write",
            ],
        );
        assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
        assert_no_user("put write", &written);
        assert!(col.join("notes/scan.pdf").is_file());

        // Preview and write for a file placed directly in the made-up home folder
        // (must not leak the home folder's own name in "(leaves ...)").
        let direct = home.join("direct.pdf");
        fs::write(&direct, b"%PDF-1.4\ndirect\n").unwrap();
        let direct_preview = run_with_home(
            &col,
            &home,
            &[
                "put",
                direct.to_str().unwrap(),
                "--type",
                "note",
                "--name",
                "direct",
            ],
        );
        assert_eq!(
            direct_preview.code, 0,
            "{}{}",
            direct_preview.stdout, direct_preview.stderr
        );
        assert_no_user("put direct-in-home preview", &direct_preview);
        assert!(
            direct_preview.stdout.contains("(leaves ~)"),
            "expected `(leaves ~)` for file directly in home: {}",
            direct_preview.stdout
        );
        let direct_written = run_with_home(
            &col,
            &home,
            &[
                "put",
                direct.to_str().unwrap(),
                "--type",
                "note",
                "--name",
                "direct",
                "--write",
            ],
        );
        assert_eq!(
            direct_written.code, 0,
            "{}{}",
            direct_written.stdout, direct_written.stderr
        );
        assert_no_user("put direct-in-home write", &direct_written);
        assert!(
            direct_written.stdout.contains("(leaves ~)"),
            "expected `(leaves ~)` for file directly in home on write: {}",
            direct_written.stdout
        );

        // Error 1: missing source below made-up HOME.
        let err_missing = run_with_home(
            &col,
            &home,
            &[
                "put",
                missing.to_str().unwrap(),
                "--type",
                "note",
                "--name",
                "missing",
            ],
        );
        assert_eq!(err_missing.code, 2);
        assert_no_user("put missing source error", &err_missing);

        // Error/note 2: unreadable collection document with private name during link scan.
        let inbox_pdf = col.join("inbox/paper.pdf");
        fs::write(&inbox_pdf, b"%PDF-1.4\ninbox\n").unwrap();
        let unread_doc = col.join(format!("notes/{FAKE_USER}@corp.test.md"));
        fs::write(
            &unread_doc,
            "---\ntype: note\ntitle: Secret\n---\n# Secret\n",
        )
        .unwrap();
        fs::set_permissions(&unread_doc, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&unread_doc).is_ok() {
            fs::set_permissions(&unread_doc, fs::Permissions::from_mode(0o644)).unwrap();
            eprintln!(
                "skipping unreadable-document warning check: current account can read mode 000 files"
            );
        } else {
            let unread_preview = run_with_home(
                &col,
                &home,
                &[
                    "put",
                    inbox_pdf.to_str().unwrap(),
                    "--type",
                    "note",
                    "--name",
                    "paper",
                ],
            );
            fs::set_permissions(&unread_doc, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(
                unread_preview.code, 0,
                "{}{}",
                unread_preview.stdout, unread_preview.stderr
            );
            assert!(
                unread_preview
                    .stdout
                    .contains("Not searched for links: notes/[hidden].md (cannot be read)."),
                "expected masked unreadable-document warning in output: {}",
                unread_preview.stdout
            );
            assert_no_user("put unreadable document note", &unread_preview);
        }
    }

    #[test]
    fn move_masks_made_up_home_user_in_preview_write_and_error() {
        let (_top, home, col) = setup_home_and_collection("mask-move");
        write(
            &col,
            "notes/old.md",
            "---\ntype: note\ntitle: Old\n---\n# Old\n",
        );
        let preview_file = home.join("Downloads/move-preview.json");
        let outside_src = home.join("Downloads/outside.md");
        fs::write(&outside_src, "---\ntype: note\ntitle: Out\n---\n# Out\n").unwrap();

        let preview = run_with_home(
            &col,
            &home,
            &[
                "move",
                "notes/old.md",
                "notes/moved.md",
                "--save-preview",
                preview_file.to_str().unwrap(),
            ],
        );
        assert_eq!(preview.code, 0, "{}{}", preview.stdout, preview.stderr);
        assert_no_user("move preview", &preview);

        let written = run_with_home(
            &col,
            &home,
            &["move", "notes/old.md", "notes/moved.md", "--write"],
        );
        assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
        assert_no_user("move write", &written);

        let err = run_with_home(
            &col,
            &home,
            &["move", outside_src.to_str().unwrap(), "notes/other.md"],
        );
        assert_eq!(err.code, 2);
        assert_no_user("move outside source error", &err);
    }

    #[test]
    fn set_masks_made_up_home_user_in_preview_write_and_error() {
        let (_top, home, col) = setup_home_and_collection("mask-set");
        write(
            &col,
            "notes/doc.md",
            "---\ntype: note\ntitle: Doc\n---\n# Doc\n",
        );
        let preview_file = home.join("Downloads/set-preview.json");
        let outside_doc = home.join("Downloads/outside.md");
        fs::write(&outside_doc, "---\ntype: note\ntitle: Out\n---\n# Out\n").unwrap();

        let preview = run_with_home(
            &col,
            &home,
            &[
                "set",
                "notes/doc.md",
                "status=active",
                "--save-preview",
                preview_file.to_str().unwrap(),
            ],
        );
        assert_eq!(preview.code, 0, "{}{}", preview.stdout, preview.stderr);
        assert_no_user("set preview", &preview);

        let written = run_with_home(
            &col,
            &home,
            &["set", "notes/doc.md", "status=active", "--write"],
        );
        assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
        assert_no_user("set write", &written);

        let err = run_with_home(
            &col,
            &home,
            &[
                "set",
                "notes/doc.md",
                outside_doc.to_str().unwrap(),
                "status=draft",
            ],
        );
        assert_eq!(err.code, 2);
        assert_no_user("set outside file error", &err);
    }

    #[test]
    fn replace_masks_made_up_home_user_in_preview_write_and_error() {
        let (_top, home, col) = setup_home_and_collection("mask-replace");
        write(
            &col,
            "notes/old.md",
            "---\ntype: note\ntitle: Old\nstatus: active\n---\n# Old\n",
        );
        let new_pdf = home.join("Downloads/new-contract.pdf");
        fs::write(&new_pdf, b"%PDF-1.4\nnew\n").unwrap();
        let unfiled_md = home.join("Downloads/unfiled.md");
        fs::write(
            &unfiled_md,
            "---\ntype: note\ntitle: Unfiled\n---\n# Unfiled\n",
        )
        .unwrap();
        let preview_file = home.join("Downloads/replace-preview.json");

        let preview = run_with_home(
            &col,
            &home,
            &[
                "replace",
                "notes/old.md",
                new_pdf.to_str().unwrap(),
                "--name",
                "new-contract",
                "--save-preview",
                preview_file.to_str().unwrap(),
            ],
        );
        assert_eq!(preview.code, 0, "{}{}", preview.stdout, preview.stderr);
        assert_no_user("replace preview", &preview);

        let written = run_with_home(
            &col,
            &home,
            &[
                "replace",
                "notes/old.md",
                new_pdf.to_str().unwrap(),
                "--name",
                "new-contract",
                "--write",
            ],
        );
        assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
        assert_no_user("replace write", &written);

        // Error: replacing with an unfiled Markdown document below made-up HOME.
        let err = run_with_home(
            &col,
            &home,
            &[
                "replace",
                "notes/new-contract.md",
                unfiled_md.to_str().unwrap(),
            ],
        );
        assert_eq!(err.code, 2);
        assert_no_user("replace unfiled md error", &err);
    }

    #[test]
    fn new_masks_made_up_home_user_in_preview_write_and_error() {
        let (_top, home, col) = setup_home_and_collection("mask-new");
        let preview_file = home.join("Downloads/new-preview.json");
        let no_collection = home.join("Downloads/no-collection");
        fs::create_dir_all(&no_collection).unwrap();

        let preview = run_with_home(
            &col,
            &home,
            &[
                "new",
                "note",
                "Fresh",
                "--save-preview",
                preview_file.to_str().unwrap(),
            ],
        );
        assert_eq!(preview.code, 0, "{}{}", preview.stdout, preview.stderr);
        assert_no_user("new preview", &preview);

        let written = run_with_home(&col, &home, &["new", "note", "Fresh", "--write"]);
        assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
        assert_no_user("new write", &written);

        // Run `lore new` inside an existing folder below made-up HOME with no lore.yaml.
        let err = run_with_home(&no_collection, &home, &["new", "note", "Fresh"]);
        assert_eq!(err.code, 2);
        assert!(
            err.stderr.contains("lore init"),
            "expected missing-collection error naming lore init: {}",
            err.stderr
        );
        assert_no_user("new missing collection error", &err);
    }

    #[test]
    fn init_masks_made_up_home_user_in_preview_write_and_error() {
        let top = common::outside("mask-init");
        let home = top.join(FAKE_USER);
        let target = home.join("docs");
        let missing = home.join("missing-dir");
        let preview_file = home.join("Downloads/init-preview.json");
        fs::create_dir_all(&target).unwrap();
        fs::create_dir_all(home.join("Downloads")).unwrap();

        let preview = run_with_home(
            &top,
            &home,
            &[
                "init",
                target.to_str().unwrap(),
                "--set",
                "personal-project",
                "--save-preview",
                preview_file.to_str().unwrap(),
            ],
        );
        assert_eq!(preview.code, 0, "{}{}", preview.stdout, preview.stderr);
        assert_no_user("init preview", &preview);

        let written = run_with_home(
            &top,
            &home,
            &[
                "init",
                target.to_str().unwrap(),
                "--set",
                "personal-project",
                "--write",
            ],
        );
        assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
        assert_no_user("init write", &written);

        let err = run_with_home(
            &top,
            &home,
            &[
                "init",
                missing.to_str().unwrap(),
                "--set",
                "personal-project",
            ],
        );
        assert_eq!(err.code, 2);
        assert_no_user("init missing dir error", &err);
    }

    #[test]
    fn fix_masks_made_up_home_user_in_preview_write_and_error() {
        let (_top, home, col) = setup_home_and_collection("mask-fix");
        write(
            &col,
            "notes/target.md",
            "---\ntype: note\ntitle: Target\ndate: 2027-01-01\n---\n# Target\n",
        );
        write(
            &col,
            "notes/broken.md",
            "---\ntype: note\ntitle: Broken\ndate: 2027-01-01\n---\n# Broken\n\nSee [t](missing/target.md).\n",
        );
        let preview_file = home.join("Downloads/fix-preview.json");
        let missing_preview = home.join("Downloads/no-such-preview.json");

        let preview = run_with_home(
            &col,
            &home,
            &[
                "check",
                "--fix",
                "--accept",
                "notes/broken.md:8=notes/target.md",
                "--save-preview",
                preview_file.to_str().unwrap(),
            ],
        );
        assert_eq!(preview.code, 0, "{}{}", preview.stdout, preview.stderr);
        assert_no_user("fix preview", &preview);

        let written = run_with_home(
            &col,
            &home,
            &[
                "check",
                "--fix",
                "--accept",
                "notes/broken.md:8=notes/target.md",
                "--write",
            ],
        );
        assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
        assert_no_user("fix write", &written);

        let err = run_with_home(
            &col,
            &home,
            &[
                "check",
                "--fix",
                "--preview",
                missing_preview.to_str().unwrap(),
                "--write",
            ],
        );
        assert_eq!(err.code, 2);
        assert_no_user("fix missing preview error", &err);
    }
}
