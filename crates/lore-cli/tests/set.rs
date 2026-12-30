//! `lore set`: one test for each case in `docs/cases/set.md`, and the rules
//! for every command that it has to keep.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{lore, scratch, snapshot, write, Output};

const SETTINGS: &str = "\
labels:
  type:
    form: word
    meaning: What kind of document this is.
  title:
    form: text
    meaning: Its name.
  date:
    form: date
    meaning: The day it was written.
  progress:
    form: word
    meaning: How far the matter is.
    words:
      open: Somebody has to act.
      done: Finished.
  status:
    form: word
    meaning: How good the text is.
    words:
      draft: Not finished.
      stable: Finished.
  ends:
    form: date
    meaning: The last day.
  cancel_by:
    form: date
    meaning: The last day to cancel.
  provider:
    form: text
    meaning: The company.
  note:
    form: text
    meaning: A remark.
  year:
    form: number
    meaning: The tax year.
  tags:
    form: list of words
    meaning: What it is about.
  replaced_by:
    form: path
    meaning: The document that took its place.
always_optional: [tags, replaced_by, year]
tag_list:
  a: The first.
  b: The second.
  storage: Where things are kept.
types:
  insurance:
    folder: insurance
    purpose: Keeps what is insured.
    differs: Not a bill.
    required: [type, title, date, ends]
    optional: [provider, cancel_by, note]
  bill:
    folder: bills
    purpose: Asks for money.
    differs: Not a contract.
    required: [type, title, date, progress]
  note:
    folder: notes
    purpose: Keeps a thought.
    differs: Not a guide.
    required: [type, title, date]
    optional: [status]
  guide:
    folder: guides
    purpose: Says how to do something.
    differs: Not a note.
    required: [type, title, date]
    optional: [status]
";

const CAR: &str = "\
---
type: insurance
title: Car insurance
date: 2026-03-01
ends: 2027-03-31
cancel_by: 2027-02-28
---

# Car insurance

ends: 2027-03-31
";

/// A collection with these documents.
fn collection(name: &str, documents: &[(&str, &str)]) -> PathBuf {
    let root = scratch(&format!("set-{name}")).join("affairs");
    write(&root, "lore.yaml", SETTINGS);
    for (path, text) in documents {
        write(&root, path, text);
    }
    root
}

/// Runs `lore set`; every argument that ends in `.md` is a file of `root`.
fn set(root: &Path, args: &[&str]) -> Output {
    let path = |arg: &&str| match arg.ends_with(".md") && !arg.contains('=') {
        true => root.join(arg).into_os_string(),
        false => arg.into(),
    };
    lore(["set".into()].into_iter().chain(args.iter().map(path)))
}

/// Runs the call without `--write`, which must not change a byte, and then
/// with it. Both must show the same `lines`.
fn set_and_write(root: &Path, args: &[&str], lines: &str) {
    let before = snapshot(root);
    let preview = set(root, args);
    assert_eq!(snapshot(root), before, "the preview changed something");
    assert_eq!((preview.code, &*preview.stderr), (0, ""));
    assert!(preview.stdout.starts_with(lines), "{}", preview.stdout);
    let last = "preview, nothing written yet. Run again with --write.\n";
    assert!(preview.stdout.ends_with(last), "{}", preview.stdout);

    let written = set(root, &[args, &["--write"]].concat());
    assert_eq!((written.code, &*written.stderr), (0, ""));
    assert!(written.stdout.starts_with(lines), "{}", written.stdout);
}

/// The call is refused with this text and changes nothing, with `--write`.
fn refused(root: &Path, args: &[&str], message: &str) {
    let before = snapshot(root);
    let output = set(root, &[args, &["--write"]].concat());
    assert_eq!(snapshot(root), before, "a refused call changed something");
    assert_eq!(output.code, 2, "{}", output.stdout);
    assert!(output.stderr.contains(message), "{}", output.stderr);
    assert!(
        output.stderr.contains("Nothing written."),
        "{}",
        output.stderr
    );
}

fn text(root: &Path, path: &str) -> String {
    fs::read_to_string(root.join(path)).expect("a document")
}

/// `CAR` with one more label line above the end of its labels.
fn car_with(line: &str) -> String {
    CAR.replacen(
        "cancel_by: 2027-02-28\n",
        &format!("cancel_by: 2027-02-28\n{line}\n"),
        1,
    )
}

#[test]
fn two_labels_change_and_nothing_else() {
    let root = collection("two", &[("insurance/car.md", CAR)]);
    set_and_write(
        &root,
        &[
            "insurance/car.md",
            "ends=2028-03-31",
            "cancel_by=2028-02-28",
        ],
        "insurance/car.md:5: ends: 2027-03-31 -> 2028-03-31\n\
         insurance/car.md:6: cancel_by: 2027-02-28 -> 2028-02-28\n",
    );
    let expected = CAR
        .replacen("ends: 2027-03-31", "ends: 2028-03-31", 1)
        .replacen("2027-02-28", "2028-02-28", 1);
    assert_eq!(text(&root, "insurance/car.md"), expected);
}

/// Sets `label` where the block holds `old`. The whole file must then be the
/// one with `new` in its place.
fn shape(name: &str, old: &str, wish: &str, new: &str) {
    let file = |line: &str| format!("---\ntype: insurance\n{line}title: 'Car'\n---\nbody\n");
    whole_file(name, &file(old), wish, &file(new));
}

fn whole_file(name: &str, old: &str, wish: &str, new: &str) {
    let root = collection(name, &[("insurance/car.md", old)]);
    set_and_write(&root, &["insurance/car.md", wish], "insurance/car.md:");
    assert_eq!(text(&root, "insurance/car.md"), new);
}

#[test]
fn an_indented_comment_below_stays() {
    let (old, new) = (
        "ends: 2027-03-31\n    # until then\n",
        "ends: 2028-03-31\n    # until then\n",
    );
    shape("comment-below", old, "ends=2028-03-31", new);
}

#[test]
fn several_blanks_around_the_value_stay() {
    let (old, new) = ("ends:   2027-03-31   \n", "ends:   2028-03-31   \n");
    shape("blanks", old, "ends=2028-03-31", new);
}

#[test]
fn quotes_around_the_value_stay() {
    let (old, new) = ("provider: \"Old\"\n", "provider: \"New\"\n");
    shape("double-quotes", old, "provider=New", new);
    let (old, new) = ("provider: 'Old'\n", "provider: 'It''s new'\n");
    shape("single-quotes", old, "provider=It's new", new);
}

#[test]
fn quotes_around_the_name_stay() {
    let (old, new) = ("\"ends\": 2027-03-31\n", "\"ends\": 2028-03-31\n");
    shape("name-in-quotes", old, "ends=2028-03-31", new);
}

#[test]
fn a_comment_behind_a_number_stays() {
    shape("number", "year: 1 #c\n", "year=2", "year: 2 #c\n");
}

#[test]
fn mixed_line_ends_stay() {
    let old = "---\r\ntype: insurance\nends: 2027-03-31\r\ntitle: Car\n---\r\nbody\r\nend\n";
    let new = old.replace("2027", "2028");
    whole_file("line-ends", old, "ends=2028-03-31", &new);
}

#[test]
fn a_byte_order_mark_stays() {
    let old = "\u{feff}---\ntype: insurance\nends: 2027-03-31\n---\nbody\n";
    let new = old.replace("2027", "2028");
    whole_file("mark", old, "ends=2028-03-31", &new);
}

#[test]
fn a_missing_last_line_end_stays_missing() {
    let old = "---\ntype: insurance\nends: 2027-03-31\n---\nbody";
    let new = old.replace("2027", "2028");
    whole_file("no-line-end", old, "ends=2028-03-31", &new);
}

#[test]
fn a_label_that_the_type_does_not_have_is_refused() {
    let root = collection("label", &[("insurance/car.md", CAR)]);
    let call = ["insurance/car.md", "progress=done"];
    refused(&root, &call, "has no label \"progress\". Labels: type, ");
}

#[test]
fn a_word_that_is_not_allowed_is_refused() {
    let bill = "---\ntype: bill\ntitle: Water\ndate: 2026-11-12\nprogress: open\n---\n";
    let root = collection("word", &[("bills/water.md", bill)]);
    refused(
        &root,
        &["bills/water.md", "progress=paid"],
        "bills/water.md:5: progress \"paid\" is not allowed for a bill. Allowed: open, done.",
    );
}

#[test]
fn a_day_that_does_not_exist_is_refused() {
    let root = collection("day", &[("insurance/car.md", CAR)]);
    refused(
        &root,
        &["insurance/car.md", "ends=2027-02-30"],
        "insurance/car.md:5: ends \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD.",
    );
}

#[test]
fn a_needed_label_is_not_removed() {
    let root = collection("needed", &[("insurance/car.md", CAR)]);
    let call = ["insurance/car.md", "ends="];
    refused(&root, &call, "ends is needed for ");
    let line = "insurance/car.md:6: cancel_by: 2027-02-28 -> (removed)\n";
    set_and_write(&root, &["insurance/car.md", "cancel_by="], line);
    let expected = CAR.replacen("cancel_by: 2027-02-28\n", "", 1);
    assert_eq!(text(&root, "insurance/car.md"), expected);
}

#[test]
fn a_value_that_needs_quotes_gets_them() {
    let root = collection("quotes", &[("insurance/car.md", CAR)]);
    set_and_write(
        &root,
        &["insurance/car.md", "title=Car insurance: second car"],
        "insurance/car.md:3: title: Car insurance -> \"Car insurance: second car\"\n",
    );
    assert!(text(&root, "insurance/car.md").contains("\ntitle: \"Car insurance: second car\"\n"));
}

#[test]
fn broken_labels_are_refused_with_their_line() {
    let twice = car_with("ends: 2028-03-31");
    let broken = car_with("note: [a");
    let documents = [("insurance/car.md", &*twice), ("insurance/b.md", &*broken)];
    let root = collection("broken", &documents);
    refused(
        &root,
        &["insurance/car.md", "ends=2028-03-31"],
        "insurance/car.md:7: ends stands twice (lines 5 and 7). Remove one.",
    );
    let call = ["insurance/b.md", "ends=2028-03-31"];
    refused(&root, &call, ": the frontmatter cannot be read (");
}

#[test]
fn a_list_over_several_lines_changes_by_whole_lines() {
    let list = car_with("tags:\n  - a # first\n  # between\n  - b");
    let brackets = car_with("tags: [a,\n  b]");
    let documents = [("insurance/car.md", &*list), ("insurance/b.md", &*brackets)];
    let root = collection("several-lines", &documents);
    let line = "insurance/car.md: + - storage (new line 11)\n";
    set_and_write(&root, &["insurance/car.md", "tags+=storage"], line);
    let line = "insurance/car.md:8: - a # first -> # first\n";
    set_and_write(&root, &["insurance/car.md", "tags-=a"], line);
    let expected = car_with("tags:\n  # first\n  # between\n  - b\n  - storage");
    assert_eq!(text(&root, "insurance/car.md"), expected);
    refused(
        &root,
        &["insurance/b.md", "tags+=storage"],
        "insurance/b.md:7: tags is a list in brackets over several lines. Change it by hand.",
    );
}

#[test]
fn a_document_without_labels_is_refused() {
    let root = collection("no-labels", &[("notes/hours-of-sun.md", "# Sun\n")]);
    refused(
        &root,
        &["notes/hours-of-sun.md", "title=Sun"],
        "notes/hours-of-sun.md has no labels yet. Add them by hand at the very top: a line ---, the labels, and another line ---.",
    );
}

#[test]
fn one_faulty_document_stops_all_of_them() {
    let bill = |progress: &str| {
        format!("---\ntype: bill\ntitle: Water\ndate: 2026-11-12\nprogress: {progress}\n---\n")
    };
    let (open, broken) = (bill("open"), bill("&x open"));
    let documents = [
        ("bills/a.md", &*open),
        ("bills/b.md", &*broken),
        ("bills/c.md", &*open),
    ];
    let root = collection("many", &documents);
    let call = ["bills/a.md", "bills/b.md", "bills/c.md", "progress=done"];
    refused(
        &root,
        &call,
        "2 documents would change. 1 cannot: bills/b.md:5. Nothing written.",
    );
    let shown = set(&root, &call).stdout;
    assert_eq!(
        shown,
        "bills/a.md:5: progress: open -> done\nbills/c.md:5: progress: open -> done\n"
    );
    let line = "bills/a.md:5: progress: open -> done\nbills/c.md:5: progress: open -> done\n";
    set_and_write(&root, &["bills/a.md", "bills/c.md", "progress=done"], line);
    assert_eq!(text(&root, "bills/a.md"), bill("done"));
    assert_eq!(text(&root, "bills/c.md"), bill("done"));
}

#[test]
fn a_new_type_leaves_the_document_where_it_is() {
    let note = "---\ntype: note\ntitle: Battery\ndate: 2026-11-12\n---\n";
    let root = collection("type", &[("notes/battery.md", note)]);
    set_and_write(
        &root,
        &["notes/battery.md", "type=guide"],
        "notes/battery.md:2: type: note -> guide\n\
         notes/battery.md: lies outside guides/. Move it with lore move.\n",
    );
    assert_eq!(
        text(&root, "notes/battery.md"),
        note.replace("note", "guide")
    );
}

#[test]
fn a_new_type_names_the_labels_it_still_needs() {
    let note = "---\ntype: note\ntitle: Battery\ndate: 2026-11-12\n---\n";
    let root = collection("type-needs", &[("bills/battery.md", note)]);
    set_and_write(
        &root,
        &["bills/battery.md", "type=bill"],
        "bills/battery.md:2: type: note -> bill\n\
         bills/battery.md: a bill also needs progress; lore check stops without it. \
         Give it as LABEL=VALUE.\n",
    );
    // Given in the same call, nothing is missing.
    let root = collection("type-given", &[("bills/battery.md", note)]);
    let out = set(&root, &["bills/battery.md", "type=bill", "progress=open"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(!out.stdout.contains("also needs"), "{}", out.stdout);
}

#[test]
fn one_tag_is_added_and_removed() {
    let old = car_with("tags: [a,  \"b\"]");
    let root = collection("tags", &[("insurance/car.md", &old)]);
    let line = "insurance/car.md:7: tags: [a,  \"b\"] -> [a,  \"b\", storage]\n";
    set_and_write(&root, &["insurance/car.md", "tags+=storage"], line);
    let line = "insurance/car.md:7: tags: [a,  \"b\", storage] -> [a,  \"b\"]\n";
    set_and_write(&root, &["insurance/car.md", "tags-=storage"], line);
    assert_eq!(text(&root, "insurance/car.md"), old);
}

#[test]
fn a_new_label_becomes_the_last_line() {
    let old = CAR.replacen("cancel_by: 2027-02-28\n", "# end\n", 1);
    let root = collection("new", &[("insurance/car.md", &old)]);
    let line = "insurance/car.md: + cancel_by: 2028-02-28 (new line 7)\n";
    set_and_write(&root, &["insurance/car.md", "cancel_by=2028-02-28"], line);
    let new = old.replacen("# end\n", "# end\ncancel_by: 2028-02-28\n", 1);
    assert_eq!(text(&root, "insurance/car.md"), new);
}

#[test]
fn the_other_end_of_the_labels_and_an_anchor_stay() {
    let old = "---\ntype: insurance\nnote: &x a\nends: 2027-03-31\nprovider: *x\n...\nbody\n";
    let root = collection("anchor", &[("insurance/car.md", old)]);
    let line = "insurance/car.md:4: ends: 2027-03-31 -> 2028-03-31\n";
    set_and_write(&root, &["insurance/car.md", "ends=2028-03-31"], line);
    assert_eq!(text(&root, "insurance/car.md"), old.replace("2027", "2028"));
    refused(
        &root,
        &["insurance/car.md", "note=b"],
        "insurance/car.md:3: note has an anchor. Change it by hand.",
    );
}

#[test]
fn only_the_label_at_the_left_edge_counts() {
    let old = "---\ntype: note\nstatus: draft\nmeta:\n  status: draft\n---\n";
    let root = collection("indented", &[("notes/a.md", old)]);
    set_and_write(
        &root,
        &["notes/a.md", "status=stable"],
        "notes/a.md:3: status: draft -> stable\n\
         notes/a.md: the indented status in line 5 is not a label\n",
    );
    assert_eq!(
        text(&root, "notes/a.md"),
        old.replacen("draft", "stable", 1)
    );
}

#[test]
fn a_value_that_is_there_already_is_not_written() {
    let root = collection("same", &[("insurance/car.md", CAR)]);
    let before = snapshot(&root);
    let output = set(&root, &["insurance/car.md", "ends=2027-03-31", "--write"]);
    assert_eq!(
        output.stdout,
        "insurance/car.md: Nothing to change: ends is 2027-03-31 already.\n"
    );
    assert_eq!(output.code, 0);
    assert_eq!(snapshot(&root), before);
}

#[test]
fn a_label_gets_another_name() {
    let old = car_with("superseded_by: 0012.md");
    let both = car_with("superseded_by: 0012.md\nreplaced_by: 0013.md");
    let documents = [("insurance/car.md", &*old), ("insurance/b.md", &*both)];
    let root = collection("rename", &documents);
    let call = ["--rename", "superseded_by=replaced_by", "insurance/car.md"];
    // Under its new name the value has to lead somewhere.
    refused(&root, &call, "replaced_by 0012.md not found.");
    write(&root, "insurance/0012.md", CAR);
    let line = "insurance/car.md:7: superseded_by: 0012.md -> replaced_by: 0012.md\n";
    set_and_write(&root, &call, line);
    assert_eq!(
        text(&root, "insurance/car.md"),
        car_with("replaced_by: 0012.md")
    );
    refused(
        &root,
        &["--rename", "superseded_by=replaced_by", "insurance/b.md"],
        "insurance/b.md:8: replaced_by is there already. Remove one.",
    );
}

#[test]
fn a_text_that_looks_like_something_else_gets_quotes() {
    let root = collection("looks-like", &[("insurance/car.md", CAR)]);
    for value in ["2026", "yes", "null", "2026-12-24"] {
        let wish = format!("title={value}");
        set_and_write(&root, &["insurance/car.md", &wish], "insurance/car.md:3:");
        let line = format!("\ntitle: \"{value}\"\n");
        assert!(text(&root, "insurance/car.md").contains(&line), "{value}");
    }
    // A number that stands there already is not the text yet.
    write(
        &root,
        "insurance/car.md",
        CAR.replace("Car ins", "2026 # ins"),
    );
    let line = "insurance/car.md:3: title: 2026 # insurance -> \"2026\" # insurance\n";
    set_and_write(&root, &["insurance/car.md", "title=2026"], line);
    let wishes = ["insurance/car.md", "year=2026", "ends=2028-03-31"];
    set_and_write(&root, &wishes, "insurance/car.md:5:");
    let now = text(&root, "insurance/car.md");
    assert!(now.contains("\nyear: 2026\n") && now.contains("\nends: 2028-03-31\n"));
}

#[test]
fn a_private_value_can_be_removed_without_being_printed() {
    // Put together here, so that no file of this repository holds a key.
    let key = ["ghp_", &"a1B2".repeat(9)].concat();
    let old = car_with(&format!("note: {key}"));
    let root = collection("private", &[("insurance/car.md", &old)]);
    let wish = format!("provider={key}");
    for call in [
        &["insurance/car.md", "note="][..],
        &["insurance/car.md", &wish],
    ] {
        let output = set(&root, call);
        let all = [output.stdout, output.stderr].concat();
        assert!(all.contains("[hidden: "), "{all}");
        assert!(!all.contains(&key[4..]), "the key was printed");
    }
    let output = set(&root, &["insurance/car.md", "note=", "--write"]);
    assert!(output
        .stdout
        .starts_with("insurance/car.md:7: note: [hidden: "));
    assert_eq!(text(&root, "insurance/car.md"), CAR);
}

#[test]
fn a_path_out_of_the_collection_is_refused_without_being_printed() {
    let root = collection("path-out", &[("insurance/car.md", CAR)]);
    // Put together here, so that no file of this repository holds an address.
    let address = ["192", "168", "7", "41"].join(".");
    for (path, kind) in [
        (format!("../../{address}/plan.md"), "network"),
        ("../../neighbours/plan.md".to_string(), "path"),
    ] {
        let wish = format!("replaced_by={path}");
        let call = ["insurance/car.md", wish.as_str()];
        let message = format!("replaced_by [hidden: {kind}] lies outside the collection.");
        refused(&root, &call, &message);
        let output = set(&root, &call);
        let all = [output.stdout, output.stderr].concat();
        assert!(!all.contains("plan.md"), "{all}");
    }
}

#[test]
fn records_of_codeflow_are_not_written() {
    let record = "---\ntype: note\ntitle: A\ndate: 2026-11-12\n---\n";
    let task = "project-management/tasks/TSK-012.md";
    let root = collection("codeflow", &[(task, record), ("notes/a.md", record)]);
    // Without CodeFlow the folder is one like any other.
    let line = "project-management/tasks/TSK-012.md:3: title: A -> B\n";
    set_and_write(&root, &[task, "title=B"], line);
    write(&root, ".codeflow/project.toml", "");
    refused(
        &root,
        &["notes/a.md", task, "title=C"],
        "project-management/tasks/TSK-012.md belongs to CodeFlow. Nothing written. \
         Use codeflow task status.",
    );
    set_and_write(&root, &["notes/a.md", "title=C"], "notes/a.md:3:");
}

#[test]
fn only_a_file_named_as_a_record_of_codeflow_is_one() {
    let record = "---\ntype: note\ntitle: A\ndate: 2026-11-12\n---\n";
    let records = [
        ("tasks/TSK-012.md", "task"),
        ("tasks/TSK-1000.md", "task"),
        // The older form of a task id, and the older place of epics and tasks.
        ("tasks/TSK-002-001.md", "task"),
        ("epics/EPC-002/tasks/TSK-002-002.md", "task"),
        ("epics/EPC-002/EPC-002.md", "epic"),
        ("epics/EPC-003.md", "epic"),
        ("specs/SPC-004.md", "spec"),
        ("feedback/FB-005.md", "feedback"),
    ];
    let others = [
        "tasks/notes.md",
        "tasks/more/TSK-014.md",
        "epics/notes.md",
        "epics/EPC-002/notes.md",
        "epics/EPC-002/EPC-003.md",
        "specs/notes.md",
        "feedback/INDEX.md",
        // Names that only look alike. CodeFlow takes none of them for a record.
        "tasks/TSK-012-battery.md",
        "tasks/TSK-012.notes.md",
        "tasks/TSK-1-002.md",
        "specs/SPC-001-002.md",
        "tasks/TSK-12.md",
        "tasks/tsk-001.md",
        "tasks/TSK-001x.md",
        "tasks/TSK-.md",
        "tasks/SPC-001.md",
        "feedback/FB-07.md",
    ];
    let whole = |path: &str| format!("project-management/{path}");
    let paths = records.iter().map(|(path, _)| *path).chain(others);
    let paths: Vec<String> = paths.map(whole).collect();
    // Decision records may be changed, as before.
    let decision = "docs/decisions/ADR-0001-stack.md";
    let mut documents: Vec<(&str, &str)> = paths.iter().map(|p| (p.as_str(), record)).collect();
    documents.push((decision, record));
    let root = collection("codeflow-names", &documents);
    write(&root, ".codeflow/project.toml", "");
    for (path, way) in records {
        let path = whole(path);
        let message =
            format!("{path} belongs to CodeFlow. Nothing written. Use codeflow {way} status.");
        refused(&root, &[&path, "title=B"], &message);
    }
    for path in others.map(whole).iter().chain([&decision.to_string()]) {
        set_and_write(&root, &[path, "title=B"], &format!("{path}:3:"));
    }
}

#[cfg(unix)]
#[test]
fn records_of_codeflow_behind_a_link_are_not_written() {
    use std::os::unix::fs::symlink;
    let record = "---\ntype: note\ntitle: A\ndate: 2026-11-12\n---\n";
    let documents = [
        ("records/TSK-012.md", record),
        ("notes/a.md", record),
        ("notes/b.md", record),
        ("part/project-management/epics/EPC-001.md", record),
    ];
    let root = collection("codeflow-links", &documents);
    write(&root, ".codeflow/project.toml", "");
    write(&root, "part/.codeflow/project.toml", "");
    write(&root, "project-management/specs/SPC-001.md", record);
    for (target, link) in [
        // The folder of the records lies elsewhere, or one record does.
        ("../records", "project-management/tasks"),
        ("../../notes/b.md", "project-management/specs/SPC-002.md"),
        // The folder of another project, and links that lead on to a link.
        ("../../records", "part/project-management/tasks"),
        ("part/project-management/tasks", "way"),
        ("project-management/specs/SPC-002.md", "one.md"),
    ] {
        symlink(target, root.join(link)).expect("a link");
    }
    for (path, name, way) in [
        (
            "project-management/tasks/TSK-012.md",
            "records/TSK-012.md",
            "task",
        ),
        ("records/TSK-012.md", "records/TSK-012.md", "task"),
        ("way/TSK-012.md", "records/TSK-012.md", "task"),
        ("project-management/specs/SPC-002.md", "notes/b.md", "spec"),
        ("one.md", "notes/b.md", "spec"),
        (
            "part/project-management/epics/EPC-001.md",
            "part/project-management/epics/EPC-001.md",
            "epic",
        ),
    ] {
        let message =
            format!("{name} belongs to CodeFlow. Nothing written. Use codeflow {way} status.");
        refused(&root, &[path, "title=B"], &message);
    }
    set_and_write(&root, &["notes/a.md", "title=B"], "notes/a.md:3:");
}

/// Runs `lore set` in `root`. `None` if it still waits after ten seconds.
#[cfg(unix)]
fn set_in_time(root: &Path, args: &[&str]) -> Option<(Option<i32>, String)> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut child = Command::new(env!("CARGO_BIN_EXE_lore"))
        .arg("set")
        .args(args)
        .current_dir(root)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lore");
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("a status") {
            let mut error = String::new();
            let mut stderr = child.stderr.expect("the error output");
            stderr.read_to_string(&mut error).expect("a text");
            return Some((status.code(), error));
        }
        if started.elapsed() > Duration::from_secs(10) {
            child.kill().expect("the end of lore");
            child.wait().expect("the end of lore");
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
fn a_preview_or_record_that_is_no_regular_file_is_refused() {
    let make_pipe = |path: &Path| {
        let mut command = std::process::Command::new("mkfifo");
        assert!(command.arg(path).status().expect("mkfifo").success());
    };
    let root = collection("no-file", &[("insurance/car.md", CAR)]);
    let call = ["insurance/car.md", "ends=2028-03-31", "--write"];
    let refuses = |last: &[&str], message: &str| {
        let ended = set_in_time(&root, &[&call[..], last].concat());
        let (code, error) = ended.unwrap_or_else(|| panic!("waits for ever: {message}"));
        assert_eq!(code, Some(2));
        assert!(error.contains(message), "{error}");
        assert_eq!(text(&root, "insurance/car.md"), CAR);
    };
    make_pipe(&root.join("../pipe"));
    for path in ["../pipe", "insurance"] {
        let message = format!("{path} is not a regular file. Nothing written.");
        refuses(&["--preview", path], &message);
    }

    let record = root.join(".lore-unfinished.json");
    let message = ".lore-unfinished.json is not a regular file. Nothing written.";
    make_pipe(&record);
    refuses(&[], message);
    fs::remove_file(&record).expect("the pipe");
    // Also a link that leads nowhere.
    std::os::unix::fs::symlink("nowhere", &record).expect("a link");
    refuses(&[], message);
}

#[test]
fn a_preview_holds_for_its_own_collection_only() {
    let one = collection("preview-one", &[("insurance/car.md", CAR)]);
    let two = collection("preview-two", &[("insurance/car.md", CAR)]);
    let file = one.join("../preview.json").display().to_string();
    let call = ["insurance/car.md", "ends=2028-03-31"];
    let output = set(&one, &[&call[..], &["--save-preview", &file]].concat());
    assert_eq!((output.code, &*output.stderr), (0, ""));
    let saved = fs::read_to_string(&file).expect("the preview");
    assert!(!saved.contains("preview-one") && !saved.contains("affairs"));

    let with_preview = [&call[..], &["--preview", &file]].concat();
    let message = "Preview is stale: it was saved for another collection. Nothing written.";
    refused(&two, &with_preview, message);
    let output = set(&one, &[&with_preview[..], &["--write"]].concat());
    assert_eq!((output.code, &*output.stderr), (0, ""));
}

#[test]
fn an_unfinished_run_of_another_command_comes_first() {
    let root = collection("unfinished", &[("insurance/car.md", CAR)]);
    let call = "lore move insurance/car.md insurance/car-2026.md --write";
    let names = ["insurance/car.md", "insurance/car-2026.md"];
    let record = common::record(&root, ("move", &names), call, &[]).to_string();
    for (record, message) in [
        (&*record, format!("Finish the move first: {call}\n")),
        ("{", ".lore-unfinished.json is there, but ".to_string()),
    ] {
        write(&root, ".lore-unfinished.json", record);
        let before = snapshot(&root);
        for last in [&["--write"][..], &[]] {
            let args = [&["insurance/car.md", "ends=2028-03-31"], last].concat();
            let output = set(&root, &args);
            assert_eq!((output.code, &*output.stdout), (2, ""));
            assert!(output.stderr.contains(&message), "{}", output.stderr);
        }
        assert_eq!(snapshot(&root), before);
    }
}

#[test]
fn a_saved_preview_is_written_exactly_or_not_at_all() {
    let documents = [("insurance/car.md", CAR), ("insurance/home.md", CAR)];
    let root = collection("preview", &documents);
    let file = root.join("../preview.json").display().to_string();
    let call = ["insurance/car.md", "insurance/home.md", "ends=2028-03-31"];
    let with = |last: &[&str]| set(&root, &[&call[..], last].concat());

    let before = snapshot(&root);
    let output = with(&["--save-preview", &file]);
    assert_eq!((output.code, &*output.stderr), (0, ""));
    assert!(output.stdout.contains("preview saved, no document written"));
    assert_eq!(snapshot(&root), before);
    let saved = fs::read_to_string(&file).expect("the preview");
    assert!(saved.contains("insurance/car.md") && !saved.contains("2028-03-31"));
    // It never replaces a file.
    let output = with(&["--save-preview", &file]);
    assert_eq!(output.code, 2);
    assert!(output.stderr.contains("preview.json exists."));

    let stale = |args: &[&str], cause: &str| {
        let message = format!("Preview is stale: {cause}. Nothing written.");
        refused(&root, &[args, &["--preview", &file]].concat(), &message);
    };
    // A document or the settings changed, also into one that is refused.
    for (path, old, new) in [
        ("insurance/car.md", CAR, CAR.replace("ends:", "Ends:")),
        ("insurance/car.md", CAR, "# Car\n".to_string()),
        ("lore.yaml", SETTINGS, format!("{SETTINGS}# end\n")),
    ] {
        write(&root, path, new);
        stale(&call, &format!("{path} changed"));
        write(&root, path, old);
    }
    let one = ["insurance/car.md", "ends=2028-03-31"];
    stale(
        &one,
        "insurance/home.md is in the preview and not in this call",
    );
    let other = ["insurance/car.md", "insurance/home.md", "ends=2029-03-31"];
    stale(&other, "this call changes insurance/car.md in another way");

    let output = with(&["--preview", &file, "--write"]);
    assert_eq!((output.code, &*output.stderr), (0, ""));
    let expected = CAR.replacen("ends: 2027", "ends: 2028", 1);
    assert_eq!(text(&root, "insurance/car.md"), expected);
    assert_eq!(text(&root, "insurance/home.md"), expected);
    stale(&call, "insurance/car.md changed");
    refused(
        &root,
        &["insurance/car.md", "ends=2029-03-31", "--preview=lore.yaml"],
        "lore.yaml cannot be read",
    );
}

#[test]
fn what_the_settings_do_not_allow_is_refused() {
    let odd = "---\ntype: recipe\ntitle: A\n---\n";
    let without = "---\ntitle: A\n---\n";
    let documents = [
        ("insurance/car.md", CAR),
        ("notes/odd.md", odd),
        ("notes/without.md", without),
        ("old/a.md", CAR),
    ];
    let root = collection("not-allowed", &documents);
    write(
        &root,
        "lore.yaml",
        format!("exclude: [\"old/**\"]\n{SETTINGS}"),
    );
    for (call, message) in [
        (["insurance/car.md", "type=insurence"], "insurance/car.md:2: type \"insurence\" is not in lore.yaml. Did you mean \"insurance\"?"),
        (["insurance/car.md", "type="], "type is needed for an insurance and cannot be removed."),
        (["insurance/car.md", "--rename=title=note"], "insurance/car.md:3: title is needed for an insurance and cannot be removed."),
        (["insurance/car.md", "--rename=title=name"], "An insurance has no label \"name\"."),
        (["insurance/car.md", "tags=a"], "tags is a list. Use tags+= or tags-= for one entry."),
        (["insurance/car.md", "ends+=a"], "insurance/car.md:5: ends is not a date."),
        (["insurance/car.md", "year=soon"], "insurance/car.md: year \"soon\" is not a number."),
        (["insurance/car.md", "title= "], "title is needed for an insurance and cannot be removed."),
        (["notes/odd.md", "title=B"], "notes/odd.md:2: type \"recipe\" is not in lore.yaml."),
        (["notes/without.md", "title=B"], "notes/without.md: type is missing. Give it in the same call, as type=NAME."),
        (["old/a.md", "title=B"], "old/a.md: excluded in lore.yaml."),
    ] {
        refused(&root, &call, message);
    }
    let call = ["notes/odd.md", "notes/without.md", "type=note", "title=B"];
    set_and_write(&root, &call, "notes/odd.md:2: type: recipe -> note\n");
    let expected = "---\ntitle: B\ntype: note\n---\n";
    assert_eq!(text(&root, "notes/without.md"), expected);
}

#[test]
fn a_tag_that_is_not_in_the_list_is_named_and_written() {
    let root = collection("new-tag", &[("insurance/car.md", CAR)]);
    let lines = "insurance/car.md: + tags: [zebra] (new line 7)\n\
                 insurance/car.md: tag \"zebra\" is not in the list. ";
    set_and_write(&root, &["insurance/car.md", "tags+=zebra"], lines);
    assert_eq!(text(&root, "insurance/car.md"), car_with("tags: [zebra]"));
}

#[test]
fn another_encoding_and_a_place_outside_are_refused() {
    let root = collection("outside", &[("insurance/car.md", CAR)]);
    write(&root, "notes/old-letter.md", b"---\ntype: \xfc\n---\n");
    write(&root, "../other/car.md", CAR);
    refused(
        &root,
        &["notes/old-letter.md", "title=A"],
        "notes/old-letter.md: not UTF-8. Save it as UTF-8.",
    );
    let call = ["insurance/car.md", "../other/car.md", "ends=2028-03-31"];
    refused(&root, &call, "lies outside affairs/.");
}

/// What `lore check` would stop at is not written.
#[test]
fn a_path_that_leads_nowhere_is_refused_as_check_does() {
    let with = |label: &str| car_with(label);
    let gone = with("resource: papers/old.pdf");
    let taken = with("resource: papers/taken.pdf");
    let documents = [
        ("insurance/car.md", CAR),
        ("insurance/gone.md", &*gone),
        ("insurance/taken.md", &*taken),
        ("insurance/home.md", CAR),
    ];
    let root = collection("paths", &documents);
    let path = "\n    form: path\n    meaning: A file.\n";
    let settings = SETTINGS
        .replacen(
            "labels:\n",
            &format!("labels:\n  resource:{path}  about:{path}"),
            1,
        )
        .replacen("[tags,", "[resource, about, tags,", 1);
    write(&root, "lore.yaml", settings);
    for paper in ["car.pdf", "taken.pdf"] {
        write(&root, &format!("insurance/papers/{paper}"), "scan");
    }
    let not_found = |label: &str, path: &str| {
        format!("{label} {path} not found. Correct the path, or remove the label.")
    };
    for (wish, message) in [
        (
            "resource=papers/gone.pdf",
            not_found("resource", "papers/gone.pdf"),
        ),
        ("about=none.md", not_found("about", "none.md")),
        ("replaced_by=none.md", not_found("replaced_by", "none.md")),
        (
            "resource=papers/CAR.pdf",
            not_found("resource", "papers/CAR.pdf"),
        ),
        ("resource=papers", not_found("resource", "papers")),
        (
            "resource=papers/taken.pdf",
            "resource papers/taken.pdf is already described by insurance/taken.md. Keep one note \
             for the file."
                .to_string(),
        ),
        (
            "replaced_by=car.md",
            "replaced_by insurance/car.md leads back to this document. Remove the label from the \
             one that counts."
                .to_string(),
        ),
    ] {
        let message = format!("insurance/car.md: {message}");
        refused(&root, &["insurance/car.md", wish], &message);
        // Without --write it says so too.
        let output = set(&root, &["insurance/car.md", wish]);
        assert_eq!(output.code, 2);
        assert!(output.stderr.contains(&message), "{}", output.stderr);
    }
    // A name that is not UTF-8 hides no fault. Many disks refuse such names.
    #[cfg(unix)]
    {
        let name = std::os::unix::ffi::OsStringExt::from_vec(b"car-\xff.md".to_vec());
        let file = root.join("insurance").join::<std::ffi::OsString>(name);
        if let Err(e) = fs::write(&file, CAR) {
            eprintln!("skipped: this file system refuses non-UTF-8 names ({e})");
        } else {
            let args = ["set".into(), file.clone().into(), "about=none.md".into()];
            let output = lore::<_, std::ffi::OsString>(args);
            let message = "insurance/car-\\xff.md: about none.md not found.";
            assert_eq!(output.code, 2, "{}", output.stdout);
            assert!(output.stderr.contains(message), "{}", output.stderr);
            fs::remove_file(file).unwrap();
        }
    }
    // A label that is there already has a line.
    refused(
        &root,
        &["insurance/taken.md", "resource=papers/gone.pdf"],
        "insurance/taken.md:7: resource papers/gone.pdf not found.",
    );
    // Two documents that would only clash with each other.
    refused(
        &root,
        &[
            "insurance/car.md",
            "insurance/home.md",
            "resource=papers/car.pdf",
        ],
        "insurance/home.md: resource papers/car.pdf is already described by insurance/car.md.",
    );
    // An old fault does not keep a document from being changed otherwise.
    for call in [
        ["insurance/gone.md", "ends=2028-03-31"],
        ["insurance/gone.md", "about=car.md"],
        ["insurance/gone.md", "resource="],
        ["insurance/car.md", "resource=papers/car.pdf"],
        ["insurance/car.md", "replaced_by=home.md"],
        ["insurance/home.md", "about=https://example.org/a"],
    ] {
        let output = set(&root, &[&call[..], &["--write"]].concat());
        assert_eq!(output.code, 0, "{call:?}: {}", output.stderr);
    }
    // Now this one closes a circle, and it shows in both.
    refused(
        &root,
        &["insurance/home.md", "replaced_by=car.md"],
        "insurance/home.md: replaced_by insurance/car.md leads back to this document.",
    );
}

#[test]
fn a_document_does_not_grow_past_what_lore_reads() {
    let root = collection("grows", &[("insurance/car.md", CAR)]);
    let limit = CAR.len() + "provider: Example\n".len();
    let settings = |limit| {
        write(
            &root,
            "lore.yaml",
            format!("max_file_bytes: {limit}\n{SETTINGS}"),
        )
    };
    settings(limit - 1);
    refused(
        &root,
        &["insurance/car.md", "provider=Example"],
        &format!(
            "insurance/car.md: would be larger than {} bytes. Raise max_file_bytes in lore.yaml.",
            limit - 1
        ),
    );
    settings(limit);
    let call = ["insurance/car.md", "provider=Example", "--write"];
    let output = set(&root, &call);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(text(&root, "insurance/car.md").len(), limit);
}

#[cfg(unix)]
#[test]
fn a_file_or_folder_that_cannot_be_written_stops_all_of_them() {
    use std::os::unix::fs::PermissionsExt;
    let documents = [("insurance/car.md", CAR), ("old/car.md", CAR)];
    let root = collection("read-only", &documents);
    let call = ["insurance/car.md", "old/car.md", "ends=2028-03-31"];
    for (path, locked, open, message) in [
        ("old/car.md", 0o444, 0o644, "old/car.md is read-only."),
        ("old", 0o555, 0o755, "old/ cannot be written."),
    ] {
        let path = root.join(path);
        let give = |mode| fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        give(locked);
        let output = set(&root, &[&call[..], &["--write"]].concat());
        give(open);
        assert_eq!(output.code, 2);
        let expected = format!("{message} Nothing written.");
        assert!(output.stderr.contains(&expected), "{}", output.stderr);
        assert_eq!(text(&root, "insurance/car.md"), CAR);
    }
}

#[test]
fn set_save_preview_masks_home_and_percent_paths_and_quotes_spaces() {
    let top = common::outside("set-save-preview-mask");
    let home_dir = top.join("Users/alex-home");
    let root = home_dir.join("docs");
    fs::create_dir_all(&root).unwrap();
    write(&root, "lore.yaml", SETTINGS);
    write(&root, "insurance/car.md", CAR);

    let preview_space = home_dir.join("set preview.json");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lore"))
        .args([
            "set",
            "insurance/car.md",
            "ends=2028-03-31",
            "--save-preview",
            preview_space.to_str().unwrap(),
        ])
        .current_dir(&root)
        .env("HOME", &home_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(!stdout.contains("alex-home"), "{stdout}");
    assert!(
        stdout.ends_with(
            "preview saved, no document written yet. To write exactly this, run the same call \
             with --preview ~/'set preview.json' --write in place of --save-preview.\n"
        ),
        "{stdout}"
    );

    let preview_priv = home_dir.join("notes%20jules%40corp.test.json");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lore"))
        .args([
            "set",
            "insurance/car.md",
            "ends=2028-03-31",
            "--save-preview",
            preview_priv.to_str().unwrap(),
        ])
        .current_dir(&root)
        .env("HOME", &home_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        !stdout.contains("alex-home") && !stdout.contains("jules") && !stdout.contains("corp.test"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Put the hidden path in by hand.\n"),
        "{stdout}"
    );
}
