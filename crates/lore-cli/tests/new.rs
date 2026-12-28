//! `lore new`: a new document with its labels. The numbers in the names are
//! those of the list of cases.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::{outside, snapshot, write, Outside};

const SETTINGS: &str = "\
labels:
  status: {form: word, words: {draft: Not yet., stable: It holds.}}
  progress: {form: word}
  tags: {form: list of words}
always_optional: [tags]
exclude: ['drafts/**']
checks: {orphans: off}
types:
  guide: {folder: docs/guides, file_name: plain, required: [status]}
  decision: {folder: decisions, sections: [Context, Decision, Consequences]}
  bill: {folder: bills, file_name: day, required: [progress]}
  statement: {folder: statements, file_name: month}
  insurance: {folder: insurance, file_name: day}
  draft: {folder: drafts}
  note: {}
  task: {folder: tasks}
";

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

/// A collection with [`SETTINGS`] and the folder `docs/guides`.
fn collection(name: &str) -> Outside {
    let root = outside(name);
    write(&root, "lore.yaml", SETTINGS);
    fs::create_dir_all(root.join("docs/guides")).unwrap();
    root
}

fn lore_in(folder: &Path, args: &[&str]) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_lore"))
        .args(args)
        .current_dir(folder)
        .output()
        .expect("lore runs");
    Run {
        code: out.status.code().expect("an exit code"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn new(root: &Path, args: &[&str]) -> Run {
    let mut all = vec!["new"];
    all.extend(args);
    lore_in(root, &all)
}

/// The preview of a run that is not refused, without its last line.
fn preview(root: &Path, args: &[&str]) -> String {
    let before = snapshot(root);
    let out = new(root, args);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert!(before == snapshot(root), "the preview wrote something");
    let last = "preview, nothing written yet. Run again with --write.\n";
    out.stdout
        .strip_suffix(last)
        .expect("a preview")
        .to_string()
}

/// The run is refused with this message, and nothing has changed.
fn refused(root: &Path, args: &[&str], message: &str) {
    let before = snapshot(root);
    let mut all = args.to_vec();
    all.push("--write");
    let out = new(root, &all);
    assert_eq!(out.code, 2, "{args:?}: {}", out.stdout);
    assert_eq!(out.stderr, format!("lore: {message}\n"), "{args:?}");
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert!(before == snapshot(root), "something was written");
}

#[test]
fn new_1_and_g1_a_document_with_its_labels() {
    let root = collection("new-1");
    let args = ["guide", "Replace the battery"];
    assert_eq!(
        preview(&root, &args),
        "Would write docs/guides/replace-the-battery.md (type guide; to fill in: date, \
         status).\n"
    );
    // Also from a folder below.
    let args = ["new", "guide", "Replace the battery", "--write"];
    let out = lore_in(&root.join("docs/guides"), &args);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert_eq!(
        out.stdout,
        "Wrote docs/guides/replace-the-battery.md (type guide; to fill in: date, status).\n"
    );
    let text = fs::read_to_string(root.join("docs/guides/replace-the-battery.md")).unwrap();
    assert_eq!(
        text,
        "---\ntype: guide\ntitle: Replace the battery\ndate:\nstatus:\n---\n\n# Replace the \
         battery\n"
    );
    // Only what is to be filled in stops.
    let out = lore_in(&root, &["check"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(
        out.stdout,
        "1 document checked, 2 stop, 0 listed\n\
         stops   docs/guides/replace-the-battery.md:1: date is missing. A guide needs: type, \
         title, date, status\n\
         stops   docs/guides/replace-the-battery.md:1: status is missing. A guide needs: type, \
         title, date, status\n"
    );
}

#[test]
fn new_2_an_unknown_type_is_refused_with_the_nearest() {
    let root = collection("new-2");
    refused(
        &root,
        &["guid", "A"],
        "Type \"guid\" is not in lore.yaml. Did you mean \"guide\"?",
    );
    refused(
        &root,
        &["memo", "A"],
        "Type \"memo\" is not in lore.yaml. Types: guide, decision, bill, statement, insurance, \
         draft, note, task.",
    );
}

#[test]
fn new_3_and_g3_an_existing_name_is_refused() {
    let root = collection("new-3");
    write(&root, "docs/guides/replace-the-battery.md", "mine");
    refused(
        &root,
        &["guide", "Replace the battery"],
        "docs/guides/replace-the-battery.md exists. Give another name with --name.",
    );
    assert_eq!(
        preview(
            &root,
            &["guide", "Replace the battery", "--name", "battery"]
        ),
        "Would write docs/guides/battery.md (type guide; to fill in: date, status).\n"
    );
}

#[test]
fn new_4_and_g15_a_name_in_other_capitals_is_the_same() {
    let root = collection("new-4");
    write(&root, "docs/guides/Replace-the-battery.md", "mine");
    refused(
        &root,
        &["guide", "Replace the battery"],
        "docs/guides/Replace-the-battery.md exists (capitals differ). Give another name with \
         --name.",
    );
}

#[test]
fn new_4_and_g34_an_umlaut_stored_in_another_way_is_the_same() {
    let root = collection("new-4-umlaut");
    write(&root, "docs/guides/gebu\u{308}hr.md", "mine");
    let before = snapshot(&root);
    let out = new(&root, &["guide", "Geb\u{fc}hr", "--write"]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert!(out.stderr.contains(" exists "), "{}", out.stderr);
    assert!(before == snapshot(&root));
}

#[test]
fn new_5_a_title_keeps_every_sign_and_its_name_does_not() {
    let root = collection("new-5");
    let title = "Replace the battery: station 2/3";
    let name = "replace-the-battery-station-2-3.md";
    let out = preview(&root, &["guide", title]);
    assert_eq!(
        out.lines().next(),
        Some(&*format!("Title \"{title}\" -> {name}"))
    );
    new(&root, &["guide", title, "--write"]);
    let text = fs::read_to_string(root.join("docs/guides").join(name)).unwrap();
    assert!(
        text.contains("\ntitle: \"Replace the battery: station 2/3\"\n"),
        "{text}"
    );
    assert!(
        text.ends_with("\n\n# Replace the battery: station 2/3\n"),
        "{text}"
    );

    let out = preview(&root, &["guide", "Gebühr für Öl"]);
    assert!(out.contains("docs/guides/gebühr-für-öl.md"), "{out}");
    // A title that looks like a list or a number stays a title.
    for title in ["[a, b]", "2026", "# x", "yes", "it's \"so\""] {
        let args = [
            "note",
            title,
            "--name",
            "odd",
            "--date",
            "2026-12-08",
            "--write",
        ];
        let out = new(&root, &args);
        assert_eq!(out.code, 0, "{title}: {}", out.stderr);
        let out = lore_in(&root, &["check"]);
        assert!(!out.stdout.contains("odd.md"), "{title}: {}", out.stdout);
        fs::remove_file(root.join("odd.md")).unwrap();
    }
}

#[test]
fn new_5_a_private_value_in_the_title_is_not_printed_again() {
    let root = collection("new-5-private");
    // Put together here, so that no file of this repository holds a key.
    let key = ["ghp_", &"a1B2".repeat(9)].concat();
    let shown = preview(&root, &["note", &format!("Key {key}")]);
    let line = shown.lines().next().unwrap();
    assert!(line.starts_with("Title \"[hidden: secret]\" -> "), "{line}");
    assert!(!shown.contains(&key), "{shown}");
    let shown = preview(&root, &["note", "Router", "--name", &key]);
    assert!(
        shown.starts_with("Name \"[hidden: secret]\" -> "),
        "{shown}"
    );
    for args in [[&key, "Router"], ["note", &key]] {
        let date = ["--date", &key];
        let out = new(&root, &[&args[..], &date].concat());
        assert_eq!(out.code, 2);
        assert!(!out.stderr.contains(&key), "{}", out.stderr);
        assert!(out.stderr.contains("[hidden: secret]"), "{}", out.stderr);
    }
}

#[test]
fn new_6_a_title_without_a_letter_or_digit_is_refused() {
    let root = collection("new-6");
    for title in ["", "  ", "?!", "---"] {
        // Behind `--` a title may begin with a dash.
        let out = new(&root, &["--write", "--", "guide", title]);
        assert_eq!(out.code, 2, "{title:?}");
        assert_eq!(
            out.stderr,
            "lore: A title needs at least one letter or digit.\n"
        );
    }
}

#[test]
fn new_7_a_long_name_is_cut_at_a_word() {
    let root = collection("new-7");
    let title = "Replace the battery of the station in the cellar ".repeat(3);
    let title = title.trim();
    let out = preview(&root, &["guide", title]);
    let name = "replace-the-battery-of-the-station-in-the-cellar-replace-the-battery-of-the.md";
    assert!(
        out.starts_with(&format!("Name cut to 80 signs: {name}\n")),
        "{out}"
    );
    new(&root, &["guide", title, "--write"]);
    let text = fs::read_to_string(root.join("docs/guides").join(name)).unwrap();
    assert!(text.contains(&format!("\ntitle: {title}\n")), "{text}");
}

#[test]
fn new_8_a_missing_folder_is_made() {
    let root = collection("new-8");
    fs::remove_dir(root.join("docs/guides")).unwrap();
    fs::remove_dir(root.join("docs")).unwrap();
    let out = preview(&root, &["guide", "A"]);
    assert!(
        out.starts_with("Would make the folder docs/guides/.\n"),
        "{out}"
    );
    let out = new(&root, &["guide", "A", "--write"]);
    assert!(out.stdout.starts_with("Made the folder docs/guides/.\n"));
    assert!(root.join("docs/guides/a.md").is_file());
}

#[test]
fn new_9_a_day_or_month_in_front_comes_from_date() {
    let root = collection("new-9");
    fs::create_dir(root.join("bills")).unwrap();
    fs::create_dir(root.join("statements")).unwrap();
    let with = |doc_type, title| preview(&root, &[doc_type, title, "--date", "2026-12-08"]);
    assert_eq!(
        with("bill", "Electricity"),
        "Would write bills/2026-12-08-electricity.md (type bill; to fill in: progress).\n"
    );
    assert_eq!(
        with("statement", "Bank"),
        "Would write statements/2026-12-bank.md (type statement).\n"
    );
    // A day that the title has already does not stand twice.
    assert!(with("bill", "2026-12-08 Electricity").contains(" bills/2026-12-08-electricity.md"));
    refused(&root, &["bill", "Electricity"], "A bill needs --date.");
    refused(&root, &["insurance", "Car"], "An insurance needs --date.");
    refused(
        &root,
        &["bill", "Electricity", "--date", "2027-02-30"],
        "date \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD.",
    );
    refused(
        &root,
        &["guide", "2026-11 bank"],
        "The name of a guide has no date in front. Give another name with --name.",
    );
}

#[test]
fn new_10_needed_sections_are_written_empty() {
    let root = collection("new-10");
    fs::create_dir(root.join("decisions")).unwrap();
    let args = ["decision", "Use the database", "--date", "2026-12-08"];
    let out = preview(&root, &args);
    assert!(
        out.starts_with("Would write 3 headings: Context, Decision, Consequences.\n"),
        "{out}"
    );
    new(&root, &[&args[..], &["--write"]].concat());
    let text = fs::read_to_string(root.join("decisions/use-the-database.md")).unwrap();
    assert_eq!(
        text,
        "---\ntype: decision\ntitle: Use the database\ndate: 2026-12-08\n---\n\n# Use the \
         database\n\n## Context\n\n## Decision\n\n## Consequences\n"
    );
}

#[test]
fn new_11_a_type_of_codeflow_is_refused_in_its_project() {
    let root = collection("new-11");
    write(&root, ".codeflow/project.toml", "");
    refused(
        &root,
        &["task", "A"],
        "Tasks are made by codeflow task new.",
    );
    // It need not stand in the settings.
    refused(
        &root,
        &["epic", "A"],
        "Epics are made by codeflow epic new.",
    );
    // Elsewhere it is a type like any other.
    fs::remove_dir_all(root.join(".codeflow")).unwrap();
    assert!(preview(&root, &["task", "A"]).contains("tasks/a.md"));
}

/// The set says it too, also where CodeFlow is not set up.
#[test]
fn new_11_what_codeflow_makes_or_names_is_refused_with_its_set() {
    let root = collection("new-11-set");
    write(&root, "lore.yaml", "extends: codeflow\n");
    for (doc_type, message) in [
        ("spec", "Specs are made by codeflow spec new."),
        (
            "decision",
            "Decisions are made in the CodeFlow project, with: codeflow adr new \"Decision title\"",
        ),
    ] {
        refused(&root, &[doc_type, "A"], message);
    }
    assert!(preview(&root, &["guide", "A"]).contains("docs/guides/a.md"));
}

/// A type of one's own may be named by an id, and nothing of CodeFlow is there.
#[test]
fn new_11_a_type_of_ones_own_with_an_id_is_not_sent_to_codeflow() {
    let root = collection("new-11-own");
    write(
        &root,
        "lore.yaml",
        "types:\n  decision: {folder: decisions, file_name: id}\n  \
         offer: {folder: offers, file_name: id}\n",
    );
    let next = "gets its name from an id, such as ADR-0007, and Lore gives no ids. Make the file \
                by hand.";
    refused(&root, &["decision", "A"], &format!("A decision {next}"));
    refused(&root, &["offer", "A"], &format!("An offer {next}"));
}

#[test]
fn new_12_reserved_names_of_windows_are_refused() {
    let root = collection("new-12");
    for (args, name) in [
        (&["guide", "Con"][..], "con"),
        (&["guide", "A", "--name", "aux.md"], "aux"),
        (&["guide", "LPT1"], "lpt1"),
    ] {
        let message = format!("\"{name}\" is a reserved name on Windows. Give another name.");
        refused(&root, args, &message);
    }
}

#[test]
fn a_place_that_lore_does_not_read_is_refused() {
    let root = collection("new-place");
    refused(
        &root,
        &["draft", "A"],
        "drafts/a.md is excluded in lore.yaml. Give another name with --name.",
    );
    refused(
        &root,
        &["guide", "A", "--name", "../a"],
        "--name takes the name of a file, without a folder.",
    );
}

#[cfg(unix)]
#[test]
fn g14_a_folder_that_leads_out_of_the_collection_is_refused() {
    let root = collection("new-link");
    let outside = outside("new-link-outside");
    std::os::unix::fs::symlink(&*outside, root.join("bills")).unwrap();
    refused(
        &root,
        &["bill", "A", "--date", "2026-12-08"],
        "bills/ leads out of the collection.",
    );
    assert_eq!(fs::read_dir(&*outside).unwrap().count(), 0);
}

#[test]
fn g9_a_saved_preview_is_written_exactly_or_not_at_all() {
    let root = collection("new-g9");
    let elsewhere = outside("new-g9-preview");
    let file = elsewhere.join("p.json").display().to_string();
    let before = snapshot(&root);
    let out = new(
        &root,
        &["bill", "A", "--date=2026-12-08", "--save-preview", &file],
    );
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert!(
        out.stdout
            .contains("preview saved, nothing else written yet."),
        "{}",
        out.stdout
    );
    assert!(before == snapshot(&root));

    let stale = |args: &[&str], cause: &str| {
        let message = format!(
            "Preview is stale: {cause}. Nothing written. Save a new one with --save-preview."
        );
        refused(&root, &[args, &["--preview", &file]].concat(), &message);
    };
    let call = ["bill", "A", "--date", "2026-12-08"];
    write(&root, "lore.yaml", format!("{SETTINGS}# end\n"));
    stale(&call, "lore.yaml changed");
    write(&root, "lore.yaml", SETTINGS);
    let other = ["bill", "A!", "--name", "a", "--date", "2026-12-08"];
    let path = "bills/2026-12-08-a.md";
    stale(&other, &format!("this call changes {path} in another way"));
    fs::create_dir(root.join("bills")).unwrap();
    stale(&call, "this call changes bills/ in another way");
    fs::remove_dir(root.join("bills")).unwrap();

    let out = new(
        &root,
        &[&call[..], &["--preview", &file, "--write"]].concat(),
    );
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert!(root.join(path).is_file());
}

#[test]
fn from_an_empty_folder_to_a_document_that_only_needs_its_labels() {
    let root = outside("new-journey");
    let args = ["init", "--set", "personal-affairs", "--write"];
    let out = lore_in(&root, &args);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let out = new(
        &root,
        &[
            "bill",
            "Electricity for November",
            "--date",
            "2026-12-08",
            "--write",
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let out = lore_in(&root, &["check"]);
    assert_eq!(
        out.stdout,
        "2 documents checked, 1 stop, 0 listed\n\
         stops   bills/2026-12-08-electricity-for-november.md:1: progress is missing. A bill \
         needs: type, title, date, progress\n"
    );
}

#[test]
fn a_document_that_lore_could_not_read_again_is_not_made() {
    let root = collection("new-large");
    let size = {
        let out = new(&root, &["guide", "Battery", "--write"]);
        assert_eq!(out.code, 0, "{}", out.stderr);
        let file = root.join("docs/guides/battery.md");
        let size = fs::metadata(&file).unwrap().len();
        fs::remove_file(file).unwrap();
        size
    };
    let limit = |bytes: u64| {
        let settings = format!("{SETTINGS}max_file_bytes: {bytes}\n");
        write(&root, "lore.yaml", settings);
    };
    limit(size - 1);
    let before = snapshot(&root);
    let message = format!(
        "lore: docs/guides/battery.md would be larger than {} bytes. Nothing written. Raise \
         max_file_bytes in lore.yaml.\n",
        size - 1
    );
    for last in [&["--write"][..], &[]] {
        let out = new(&root, &[&["guide", "Battery"], last].concat());
        assert_eq!((out.code, &*out.stderr), (2, &*message));
        assert_eq!(out.stdout, "");
    }
    assert!(before == snapshot(&root));
    limit(size);
    assert_eq!(new(&root, &["guide", "Battery", "--write"]).code, 0);
}

/// Which `lore.yaml` a saved preview names and which one it used.
#[cfg(unix)]
#[test]
fn a_preview_names_the_settings_that_it_used() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let home = outside("new-settings-exchanged");
    let root = home.join("docs");
    let settings = |folder: &str| format!("types:\n  note: {{folder: {folder}}}\n");
    write(&root, "lore.yaml", settings("one"));
    // What a run with each of the two saves.
    let mut whole = Vec::new();
    for folder in ["one", "two"] {
        write(&root, "lore.yaml", settings(folder));
        let file = home.join(folder).display().to_string();
        let out = new(&root, &["note", "A", "--save-preview", &file]);
        assert_eq!(out.code, 0, "{}", out.stderr);
        whole.push(fs::read_to_string(file).unwrap());
    }
    let is_done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let next = home.join("next");
            while !is_done.load(Ordering::Relaxed) {
                for folder in ["one", "two"] {
                    fs::write(&next, settings(folder)).unwrap();
                    fs::rename(&next, root.join("lore.yaml")).unwrap();
                }
            }
        });
        let mut mixed = 0;
        for n in 0..150 {
            let file = home.join(format!("p{n}")).display().to_string();
            // A run that meets the exchange may stop and say so.
            if new(&root, &["note", "A", "--save-preview", &file]).code == 0 {
                let saved = fs::read_to_string(file).unwrap();
                mixed += usize::from(!whole.contains(&saved));
            }
        }
        is_done.store(true, Ordering::Relaxed);
        assert_eq!(mixed, 0, "previews name settings that were not used");
    });
}

#[test]
fn wrong_calls_are_refused_and_help_is_shown() {
    let root = collection("new-args");
    for args in [
        &[][..],
        &["guide"],
        &["guide", "Replace", "the", "battery"],
        &["guide", "A", "--date"],
        &["guide", "A", "--dat", "2026-12-08"],
    ] {
        assert_eq!(new(&root, args).code, 2, "{args:?}");
    }
    let out = new(&root, &["--help"]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.starts_with("usage: lore new"));
}
