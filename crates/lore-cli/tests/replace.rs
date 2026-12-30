//! `lore replace` as a user calls it, case by case. The stops at each step are
//! tested in `lore-edit`, where a test can come in between.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::{outside, snapshot, without_folder_times, write, Outside};

const NEXT: &str = "preview, nothing written yet. Run again with --write.\n";
const CAR: &str =
    "---\ntype: insurance\ntitle: Car\ndate: 2026-04-01\nends: 2027-03-31\n---\n\nold\n";
const NEW: &str = "---\ntype: insurance\ntitle: New\ndate: 2027-04-01\nends: 2028-03-31\n---\n";
const FILE_IT: [&str; 6] = [
    "replace",
    "insurance/car.md",
    "inbox/scan.pdf",
    "--name=car-from-2028",
    "date=2027-04-01",
    "ends=2028-03-31",
];
const BY_DOCUMENT: [&str; 3] = ["replace", "insurance/car.md", "insurance/car-from-2028.md"];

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

/// The folder `affairs` with the ready set `set`.
fn with_set(name: &str, set: &str) -> Outside {
    let top = outside(name);
    let file = format!("../../sets/{set}/lore.yaml");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    write(&top, "affairs/lore.yaml", fs::read(file).unwrap());
    top
}

/// A car insurance, and a scan in the inbox.
fn collection(name: &str) -> Outside {
    let top = with_set(name, "personal-affairs");
    write(&top, "affairs/insurance/car.md", CAR);
    write(&top, "affairs/inbox/scan.pdf", "scan");
    top
}

fn text(top: &Path, name: &str) -> String {
    fs::read_to_string(top.join("affairs").join(name)).unwrap()
}

fn refused(top: &Path, args: &[&str], message: &str) {
    let before = without_folder_times(snapshot(top));
    let out = lore_in(&top.join("affairs"), args);
    assert_eq!(
        (out.code, &*out.stdout),
        (2, ""),
        "{args:?}: {}",
        out.stderr
    );
    assert_eq!(out.stderr, format!("lore: {message}\n"), "{args:?}");
    let after = without_folder_times(snapshot(top));
    assert!(before == after, "{args:?} wrote something");
}

#[test]
fn replace_1_14_and_g1_a_new_paper_takes_the_place_of_an_old_one() {
    let top = collection("replace-1");
    let affairs = top.join("affairs");
    let before = snapshot(&top);
    let out = lore_in(&affairs, &FILE_IT);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let first = "move inbox/scan.pdf -> insurance/car-from-2028.pdf; write \
                 insurance/car-from-2028.md\n";
    assert!(out.stdout.starts_with(first), "{}", out.stdout);
    let line = "insurance/car.md: + replaced_by: car-from-2028.md";
    assert!(out.stdout.contains(line), "{}", out.stdout);
    let line = "The type insurance comes from insurance/car.md.\n";
    assert!(out.stdout.contains(line), "{}", out.stdout);
    assert!(out.stdout.ends_with(NEXT), "{}", out.stdout);
    assert!(before == snapshot(&top), "the preview wrote something");

    let out = lore_in(&affairs, &[&FILE_IT[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let changed = CAR.replace("\n---\n", "\nreplaced_by: car-from-2028.md\n---\n");
    assert_eq!(text(&top, "insurance/car.md"), changed);
    assert_eq!(text(&top, "insurance/car-from-2028.pdf"), "scan");
    assert!(text(&top, "insurance/car-from-2028.md").contains("type: insurance\n"));
    assert!(!affairs.join("inbox/scan.pdf").exists());
    assert!(!affairs.join(".lore-unfinished.json").exists());
    let out = lore_in(&affairs, &["check", "--as-of", "2027-05-01"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
}

#[test]
fn replace_14_no_label_but_the_type_comes_from_the_old_one() {
    let top = collection("replace-14");
    let out = lore_in(&top.join("affairs"), &FILE_IT[..4]);
    let line = "insurance/car-from-2028.md: date, ends are missing. An insurance needs: type, \
                title, date, ends.\n";
    assert!(out.stdout.contains(line), "{}{}", out.stdout, out.stderr);
}

#[test]
fn replace_2_and_g4_no_name_for_the_new_one() {
    let top = collection("replace-2");
    let cause = "Give the new one a name with --name.";
    refused(&top, &FILE_IT[..3], cause);
}

#[test]
fn replace_3_the_old_one_is_replaced_already() {
    let top = collection("replace-3");
    let changed = CAR.replace("\n---\n", "\nreplaced_by: car-2027.md\n---\n");
    write(&top, "affairs/insurance/car.md", changed);
    write(&top, "affairs/insurance/car-from-2028.md", NEW);
    let cause = "insurance/car.md was replaced by car-2027.md. Replace that one.";
    refused(&top, &FILE_IT, cause);
    refused(&top, &BY_DOCUMENT, cause);
}

#[test]
fn replace_4_g3_g15_and_g34_the_new_name_exists() {
    let top = collection("replace-4");
    write(&top, "affairs/insurance/car-from-2028.md", NEW);
    let cause = "insurance/car-from-2028.md exists. Give another name with --name. Nothing \
                 written.";
    refused(&top, &FILE_IT, cause);
    for (there, name) in [
        ("Car-from-2028.pdf", "--name=car-from-2028"),
        ("Gebu\u{308}hr.pdf", "--name=gebühr"),
    ] {
        let top = collection("replace-4-spelling");
        write(&top, &format!("affairs/insurance/{there}"), "mine");
        let before = snapshot(&top);
        let args = [&FILE_IT[..3], &[name, "--write"]].concat();
        let out = lore_in(&top.join("affairs"), &args);
        assert_eq!(out.code, 2, "{there}");
        let line = format!("insurance/{there} exists ");
        assert!(out.stderr.contains(&line), "{}", out.stderr);
        assert!(before == snapshot(&top), "{there}");
    }
}

#[test]
fn replace_5_a_document_cannot_replace_itself() {
    let top = collection("replace-5");
    let args = [
        "replace",
        "insurance/car.md",
        "insurance/../insurance/car.md",
    ];
    refused(
        &top,
        &args,
        "A document cannot replace itself. Nothing written. Name another file as NEW.",
    );
}

#[test]
fn replace_6_the_types_differ() {
    let top = collection("replace-6");
    let contract = NEW
        .replace("insurance", "contract")
        .replace("ends", "provider: A\nends");
    write(&top, "affairs/contracts/car.md", contract);
    let args = ["replace", "insurance/car.md", "contracts/car.md"];
    let cause = "insurance/car.md is an insurance. The new one would be a contract. Give --type \
                 to allow it.";
    refused(&top, &args, cause);
    let args = [&args[..], &["--type=contract", "--write"]].concat();
    let out = lore_in(&top.join("affairs"), &args);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let line = "replaced_by: ../contracts/car.md\n";
    assert!(text(&top, "insurance/car.md").contains(line));
    let out = lore_in(&top.join("affairs"), &["check", "--as-of", "2026-12-24"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
}

#[test]
fn replace_7_the_new_one_is_filed_already() {
    let top = collection("replace-7");
    let affairs = top.join("affairs");
    write(&affairs, "insurance/car-from-2028.md", NEW);
    let before = snapshot(&top);
    let out = lore_in(&affairs, &BY_DOCUMENT);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let line = "insurance/car.md: + replaced_by: car-from-2028.md";
    assert!(out.stdout.starts_with(line), "{}", out.stdout);
    assert_eq!(out.stdout.lines().count(), 2, "{}", out.stdout);
    assert!(before == snapshot(&top));
    let out = lore_in(&affairs, &[&BY_DOCUMENT[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let changed = CAR.replace("\n---\n", "\nreplaced_by: car-from-2028.md\n---\n");
    assert_eq!(text(&top, "insurance/car.md"), changed);
    assert_eq!(text(&top, "insurance/car-from-2028.md"), NEW);

    let named = [&BY_DOCUMENT[..], &["--name=a"]].concat();
    let cause = "insurance/car-from-2028.md is filed already and keeps its name and its labels. \
                 Nothing written. Leave --name and the labels out.";
    refused(&top, &named, cause);
}

#[test]
fn replace_7_a_document_in_the_inbox_is_filed_first() {
    let top = collection("replace-7-inbox");
    write(&top, "affairs/inbox/new.md", NEW);
    let cause = "inbox/new.md is not filed yet. Nothing written. File it first with lore put, \
                 then name its new place here.";
    refused(
        &top,
        &["replace", "insurance/car.md", "inbox/new.md"],
        cause,
    );
}

#[test]
fn replace_8_the_old_one_gets_its_closing_status() {
    let top = with_set("replace-8", "codeflow");
    let affairs = top.join("affairs");
    let settings = text(&top, "lore.yaml");
    let settings = settings.replacen(
        "types:\n",
        "types:\n  memo:\n    folder: memos\n    required: \
                    [type, title, date, status]\n    optional: [replaced_by]\n    allowed:\n      \
                    status: [stable, deprecated]\n",
        1,
    );
    write(&affairs, "lore.yaml", settings);
    let memo = "---\ntype: memo\ntitle: A\ndate: 2026-01-01\nstatus: stable\n---\n";
    write(&affairs, "memos/one-file.md", memo);
    write(&affairs, "memos/a-database.md", memo);
    let args = [
        "replace",
        "memos/one-file.md",
        "memos/a-database.md",
        "--write",
    ];
    let out = lore_in(&affairs, &args);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let line = "memos/one-file.md:5: status: stable -> deprecated\n";
    assert!(out.stdout.starts_with(line), "{}", out.stdout);
    let line = "memos/one-file.md: + replaced_by: a-database.md";
    assert!(out.stdout.contains(line), "{}", out.stdout);
    let changed = memo.replace("stable\n", "deprecated\nreplaced_by: a-database.md\n");
    assert_eq!(text(&top, "memos/one-file.md"), changed);
}

#[test]
fn replace_9_a_decision_names_the_id_of_its_successor() {
    let top = with_set("replace-9", "codeflow");
    let affairs = top.join("affairs");
    let decision = |n: u8| {
        format!(
            "---\ntype: decision\ntitle: A\ndate: 2026-01-01\nid: ADR-000{n}\nstatus: \
             accepted\n---\n\n## Context\n\n## Decision\n\n## Consequences\n"
        )
    };
    let (old, new) = (
        "docs/decisions/ADR-0007-a.md",
        "docs/decisions/ADR-0008-b.md",
    );
    write(&affairs, old, decision(7));
    write(&affairs, new, decision(8));
    let out = lore_in(&affairs, &["replace", old, new, "--write"]);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let line = format!("{old}:6: status: accepted -> superseded\n");
    assert!(out.stdout.starts_with(&line), "{}", out.stdout);
    let line = format!("{old}: + superseded_by: ADR-0008");
    assert!(out.stdout.contains(&line), "{}", out.stdout);
    let back = lore_in(&affairs, &["replace", new, old]);
    let cause = "lore: This replacement would create a cycle (ADR-0007-a.md -> ADR-0008-b.md). \
                 Nothing written. Check the successor labels, or name another document.\n";
    assert_eq!((back.code, &*back.stderr), (2, cause));
}

/// As root nothing is read-only.
#[cfg(unix)]
#[test]
fn replace_10_g7_and_g27_what_cannot_be_written_is_found_first() {
    use std::os::unix::fs::PermissionsExt;
    let set = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    for (name, closed, open, cause) in [
        (
            "insurance/car.md",
            0o444,
            0o644,
            "insurance/car.md is read-only. Nothing written. Make it writable or leave it out.",
        ),
        (
            "insurance",
            0o555,
            0o755,
            "insurance/ cannot be written. Nothing written.",
        ),
    ] {
        let top = collection("replace-10");
        write(&top, "affairs/contracts/new.md", NEW);
        let path = top.join("affairs").join(name);
        set(&path, closed);
        if path.is_file() && fs::OpenOptions::new().write(true).open(&path).is_ok() {
            set(&path, open);
            continue;
        }
        refused(&top, &[&FILE_IT[..], &["--write"]].concat(), cause);
        let by_document = ["replace", "insurance/car.md", "contracts/new.md", "--write"];
        refused(&top, &by_document, cause);
        set(&path, open);
    }
}

#[test]
fn replace_11_links_to_the_old_one_are_listed_and_stay() {
    let top = collection("replace-11");
    let link = "[a](../insurance/car.md) and [b](../insurance/car.md)\n";
    write(&top, "affairs/contracts/a.md", link);
    let line = "listed: 2 links lead to a replaced document (insurance/car.md).\n";
    let out = lore_in(&top.join("affairs"), &[&FILE_IT[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(out.stdout.contains(line), "{}", out.stdout);
    assert_eq!(text(&top, "contracts/a.md"), link);
}

#[test]
fn replace_12_g20_g21_and_g22_an_unfinished_replace_is_named_and_finished() {
    let top = collection("replace-12");
    let affairs = top.join("affairs");
    let names: Vec<String> = [
        "insurance/car.md",
        "inbox/scan.pdf",
        "--name",
        "car-from-2028",
        "date=2027-04-01",
        "ends=2028-03-31",
    ]
    .map(str::to_string)
    .to_vec();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let call = lore_core::unfinished::call_of_filing("replace", &names, None);
    let places = [
        "insurance/car-from-2028.pdf",
        "insurance/car-from-2028.md",
        "insurance/car.md",
        "inbox/scan.pdf",
    ];
    let writes = places.map(|place| (place, false));
    let mut record = common::record(&affairs, ("replace", &refs), &call, &writes);
    for write in record["writes"].as_array_mut().unwrap() {
        // Of `scan`. Of the other two files nothing is there yet.
        write["sha256"] = serde_json::json!(sum_of("scan"));
    }
    write(&affairs, ".lore-unfinished.json", record.to_string());
    write(&affairs, "insurance/car-from-2028.pdf", "scan");

    let first = format!("Finish the replace first: {call}");
    refused(
        &top,
        &["set", "insurance/car.md", "title=B", "--write"],
        &first,
    );
    refused(&top, &[&FILE_IT[..], &["provider=A"]].concat(), &first);
    let out = lore_in(&affairs, &["check"]);
    assert_eq!(out.code, 1);
    let line = "unfinished replace of insurance/car.md, inbox/scan.pdf. Run: lore replace ";
    assert!(out.stdout.contains(line), "{}", out.stdout);

    // The label is there already, as after a stop behind that step.
    let changed = CAR.replace("\n---\n", "\nreplaced_by: car-from-2028.md\n---\n");
    write(&affairs, "insurance/car.md", &changed);
    let out = lore_in(&affairs, &FILE_IT);
    let line = "An earlier replace stopped after filing insurance/car-from-2028.pdf. Run the \
                same command again to finish.\n";
    assert!(out.stdout.starts_with(line), "{}{}", out.stdout, out.stderr);
    let out = lore_in(&affairs, &[&FILE_IT[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert_eq!(text(&top, "insurance/car.md"), changed);
    assert!(!affairs.join("inbox/scan.pdf").exists());
    assert!(!affairs.join(".lore-unfinished.json").exists());
}

/// The checksum of a text, as a saved preview holds it.
fn sum_of(text: &str) -> String {
    let mut preview = lore_edit::preview::Preview::new("replace", Path::new("."));
    preview.reads("text", text.as_bytes());
    let folder = outside("replace-sum");
    preview.save(&folder.join("p.json")).unwrap();
    let saved = fs::read_to_string(folder.join("p.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    saved["read"]["text"].as_str().unwrap().to_string()
}

#[test]
fn replace_13_a_circle_is_refused() {
    let top = collection("replace-13");
    let by = |name: &str| NEW.replace("\n---\n", &format!("\nreplaced_by: {name}\n---\n"));
    write(&top, "affairs/insurance/car-from-2028.md", by("car.md"));
    let cause = "This replacement would create a cycle (car-from-2028.md -> car.md). Nothing \
                 written. Check the successor labels, or name another document.";
    refused(&top, &BY_DOCUMENT, cause);
    write(&top, "affairs/insurance/car-from-2028.md", by("b.md"));
    write(&top, "affairs/insurance/b.md", by("car.md"));
    let cause = "This replacement would create a cycle (car-from-2028.md -> b.md -> car.md). \
                 Nothing written. Check the successor labels, or name another document.";
    refused(&top, &BY_DOCUMENT, cause);
}

/// `lore find` takes each of these for `insurance/car.md`, so with the circle
/// it would leave out both documents.
#[test]
fn replace_13_a_circle_is_found_in_every_spelling() {
    let top = collection("replace-13-spelling");
    let by = |label: &str| NEW.replace("\n---\n", &format!("\nreplaced_by: {label}\n---\n"));
    let cause = "This replacement would create a cycle (car-from-2028.md -> car.md). Nothing \
                 written. Check the successor labels, or name another document.";
    for label in [
        "CAR.md",
        "./car.md",
        "/insurance/car.md",
        "/Insurance/Car.md",
        "../insurance/car.md",
        "../insurance/CAR.md",
        "car.md#top",
        "[b.md, car.md]",
        "[b.md, CAR.md]",
    ] {
        write(&top, "affairs/insurance/b.md", NEW);
        write(&top, "affairs/insurance/car-from-2028.md", by(label));
        println!("{label}");
        refused(&top, &BY_DOCUMENT, cause);
    }
}

#[test]
fn replace_13_a_circle_names_the_folders_of_equal_names() {
    let top = collection("replace-13-folders");
    let by = |name: &str| NEW.replace("\n---\n", &format!("\nreplaced_by: {name}\n---\n"));
    write(&top, "affairs/contracts/car.md", by("../insurance/car.md"));
    let cause = "This replacement would create a cycle (contracts/car.md -> insurance/car.md). \
                 Nothing written. Check the successor labels, or name another document.";
    let call = ["replace", "insurance/car.md", "contracts/car.md"];
    refused(&top, &call, cause);
}

#[test]
fn g9_a_saved_preview_holds_for_the_same_files_only() {
    let top = collection("replace-g9");
    let affairs = top.join("affairs");
    write(&affairs, "contracts/new.md", NEW);
    let filed = ["replace", "insurance/car.md", "contracts/new.md"];
    for (n, args) in [&FILE_IT[..], &filed].into_iter().enumerate() {
        let file = format!("../{n}.json");
        let save = [args, &["--save-preview", &file]].concat();
        assert_eq!(lore_in(&affairs, &save).code, 0);
        write(&affairs, "insurance/car.md", CAR.replace("old", "edited"));
        let given = [args, &["--preview", &file, "--write"]].concat();
        let cause = "Preview is stale: insurance/car.md changed. Nothing written. Save a new one \
                     with --save-preview.";
        refused(&top, &given, cause);
        write(&affairs, "insurance/car.md", CAR);
    }
    let given = [&filed[..], &["--preview", "../1.json", "--write"]].concat();
    assert_eq!(lore_in(&affairs, &given).code, 0);
}

#[test]
fn g10_g11_g12_and_g13_an_old_document_that_lore_may_not_change() {
    let top = collection("replace-g10");
    let long = CAR.replace("old", &"x".repeat(400));
    for (content, cause) in [
        (
            CAR.replace("title: Car", "title Car").into_bytes(),
            "insurance/car.md",
        ),
        (
            CAR.replace("title", "ends").into_bytes(),
            "insurance/car.md:",
        ),
        (
            b"---\ntype: insurance\n---\n\xff".to_vec(),
            "not UTF-8. Save it as UTF-8.",
        ),
        (long.into_bytes(), "larger than 300 bytes."),
    ] {
        let set = Path::new(env!("CARGO_MANIFEST_DIR"));
        let settings = set.join("../../sets/personal-affairs/lore.yaml");
        let mut settings = fs::read_to_string(settings).unwrap();
        if content.len() > 300 {
            settings = format!("max_file_bytes: 300\n{settings}");
        }
        write(&top, "affairs/lore.yaml", settings);
        write(&top, "affairs/insurance/car.md", &content);
        let before = snapshot(&top);
        let out = lore_in(&top.join("affairs"), &[&FILE_IT[..], &["--write"]].concat());
        assert_eq!((out.code, &*out.stdout), (2, ""), "{cause}");
        assert!(out.stderr.contains(cause), "{cause}: {}", out.stderr);
        assert!(out.stderr.contains("Nothing written."), "{}", out.stderr);
        assert!(before == snapshot(&top), "{cause}");
    }
}

#[test]
fn g16_g17_and_g35_a_wrong_label_or_place_changes_nothing() {
    let top = collection("replace-g16");
    let base = &FILE_IT[..4];
    let cause = "ends \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD. Nothing \
                 moved.";
    refused(&top, &[base, &["ends=2027-02-30"]].concat(), cause);
    write(&top, "other/car.md", CAR);
    let before = snapshot(&top);
    let args = ["replace", "../other/car.md", "inbox/scan.pdf", "--name=a"];
    let out = lore_in(&top.join("affairs"), &args);
    assert_eq!(out.code, 2);
    assert!(
        out.stderr.contains("lies outside affairs/."),
        "{}",
        out.stderr
    );
    assert!(before == snapshot(&top));
    // Put together here, so that no file of this repository holds a key.
    let key = ["ghp_", &"a1B2".repeat(9)].concat();
    let cause = "provider holds a key or token. Nothing moved. Leave it out.";
    refused(&top, &[base, &[&format!("provider={key}")]].concat(), cause);
}

#[cfg(unix)]
#[test]
fn g14_a_link_out_of_the_collection_is_not_replaced() {
    let top = collection("replace-g14");
    write(&top, "other/car.md", CAR);
    let link = top.join("affairs/insurance/link.md");
    std::os::unix::fs::symlink("../../other/car.md", link).unwrap();
    let before = snapshot(&top);
    let args = ["replace", "insurance/link.md", "inbox/scan.pdf", "--name=a"];
    let out = lore_in(&top.join("affairs"), &args);
    assert_eq!((out.code, &*out.stdout), (2, ""));
    assert!(
        out.stderr.contains("lies outside affairs/."),
        "{}",
        out.stderr
    );
    assert!(before == snapshot(&top));
}

#[test]
fn g5_and_g18_a_name_that_begins_with_a_dash_and_a_wrong_call() {
    let top = collection("replace-dash");
    let affairs = top.join("affairs");
    write(&affairs, "-a=b.md", CAR);
    let args = [
        "replace",
        "--name=new",
        "--write",
        "--",
        "-a=b.md",
        "inbox/scan.pdf",
    ];
    let out = lore_in(&affairs, &args);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(text(&top, "-a=b.md").contains("replaced_by: insurance/new.md\n"));
    for wrong in [
        &["replace"][..],
        &["replace", "a.md"],
        &["replace", "a.md", "b.md", "--x"],
    ] {
        let out = lore_in(&affairs, wrong);
        assert_eq!((out.code, &*out.stdout), (2, ""), "{wrong:?}");
        assert!(
            out.stderr.contains("usage: lore replace OLD NEW..."),
            "{wrong:?}"
        );
    }
}

#[test]
fn g19_a_record_of_codeflow_is_not_replaced() {
    let top = with_set("replace-g19", "codeflow");
    write(&top, "affairs/.codeflow/project.toml", "");
    let task = "---\ntype: task\n---\n";
    write(&top, "affairs/project-management/tasks/TSK-012.md", task);
    write(&top, "affairs/inbox/scan.pdf", "scan");
    let before = snapshot(&top);
    let args = [
        "replace",
        "project-management/tasks/TSK-012.md",
        "inbox/scan.pdf",
        "--name=a",
    ];
    let out = lore_in(&top.join("affairs"), &args);
    assert_eq!((out.code, &*out.stdout), (2, ""));
    assert!(
        out.stderr.contains("belongs to CodeFlow."),
        "{}",
        out.stderr
    );
    assert!(before == snapshot(&top));
}

#[test]
fn replace_1_replaced_document_is_left_out_by_lore_find() {
    let top = collection("replace-find-journey");
    let affairs = top.join("affairs");
    let out = lore_in(&affairs, &[&FILE_IT[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let found = lore_in(
        &affairs,
        &["find", "--type", "insurance", "--as-of", "2027-05-01"],
    );
    assert_eq!(found.code, 0, "{}", found.stderr);
    assert!(
        found.stdout.contains("insurance/car-from-2028.md"),
        "{}",
        found.stdout
    );
    assert!(
        !found.stdout.contains("insurance/car.md"),
        "replaced document must be left out:\n{}",
        found.stdout
    );
    assert!(
        found
            .stdout
            .contains("1 replaced document not shown. Show it with --all."),
        "{}",
        found.stdout
    );
}
