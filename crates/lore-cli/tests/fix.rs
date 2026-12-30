//! `lore check --fix`: the cases of `docs/cases/check.md` that repair a link,
//! and the rules for every command that writing has to keep.

mod common;

use std::fs;
use std::process::Command;

use common::{outside, snapshot, write, Outside};

const SETTINGS: &str = "\
checks: {orphans: off, unlabelled: off}
without_labels: [\"**/README.md\"]
exclude: [\"drafts/**\"]
labels:
  type: {form: word}
  title: {form: text}
  date: {form: date}
  resource: {form: path}
  about: {form: path}
always_optional: [resource, about]
types:
  insurance: {folder: insurance, required: [type, title, date]}
  guide: {folder: guides, required: [type, title, date]}
  note: {folder: notes, required: [type, title, date]}
";

const PREVIEW: &str = "preview, nothing written yet. Run again with --write.\n";

/// A document whose text begins on line 7.
fn page(doc_type: &str, body: &str) -> String {
    format!("---\ntype: {doc_type}\ntitle: A\ndate: 2026-03-01\n---\n\n{body}\n")
}

struct Project(Outside);

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Project {
    fn new(name: &str, files: &[(&str, String)]) -> Project {
        let project = Project(outside(&format!("fix-{name}")));
        project.put("lore.yaml", SETTINGS);
        for (file, text) in files {
            project.put(file, text);
        }
        project
    }

    fn put(&self, name: &str, text: impl AsRef<[u8]>) {
        write(&self.0, name, text);
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn lore(&self, args: &[&str]) -> Run {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(args).current_dir(&*self.0);
        let out = common::run_lore(&mut cmd);
        Run {
            code: out.status.code().expect("an exit code"),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    fn fix(&self, args: &[&str]) -> Run {
        self.lore(&[&["check", "--fix"], args].concat())
    }

    /// The call prints this, ends with `code` and changes nothing.
    fn shows(&self, args: &[&str], code: i32, text: &str) {
        let before = snapshot(&self.0);
        let out = self.fix(args);
        assert_eq!((&*out.stdout, &*out.stderr, out.code), (text, "", code));
        assert!(snapshot(&self.0) == before, "something was written");
    }

    /// The call with `--accept` is refused, with and without `--write`.
    fn refuses(&self, accept: &str, message: &str) {
        let before = snapshot(&self.0);
        for write in [&[][..], &["--write"]] {
            let out = self.fix(&[&["--accept", accept], write].concat());
            assert_eq!((out.code, &*out.stdout), (2, ""), "{}", out.stderr);
            assert_eq!(out.stderr, format!("lore: {message}\n"));
            assert!(snapshot(&self.0) == before, "a refused call wrote");
        }
    }
}

fn car() -> (&'static str, String) {
    ("insurance/car.md", page("insurance", "# A"))
}

#[test]
fn check_6_one_candidate_is_shown_and_written_only_if_it_is_accepted() {
    let project = Project::new(
        "one",
        &[
            car(),
            (
                "guides/a.md",
                page("guide", "# A\n\nSee [the car](car.md)."),
            ),
        ],
    );
    let accept = "guides/a.md:9=insurance/car.md";
    let line = format!(
        "guides/a.md:9: car.md not found. Candidate: insurance/car.md. \
         Repair with: lore check --fix --accept {accept} --write\n"
    );
    project.shows(&[], 1, &format!("{line}Nothing written.\n"));
    // `--write` alone changes nothing: a candidate is not a fact.
    let how = "Nothing written. Name each link to change with --accept FILE:LINE=TARGET.\n";
    project.shows(&["--write"], 1, &format!("{line}{how}"));

    let change = "guides/a.md:9: car.md -> ../insurance/car.md\n";
    let would = format!("{change}Would change 1 link in 1 document.\n{PREVIEW}");
    project.shows(&["--accept", accept], 0, &would);
    let out = project.fix(&["--accept", accept, "--write"]);
    let changed = format!("{change}Changed 1 link in 1 document.\n");
    assert_eq!((&*out.stdout, out.code), (&*changed, 0), "{}", out.stderr);
    let new = page("guide", "# A\n\nSee [the car](../insurance/car.md).");
    assert_eq!(project.text("guides/a.md"), new);
    assert_eq!(project.lore(&["check"]).code, 0);

    // The same call again finds its work done.
    let done = "guides/a.md:9 leads to insurance/car.md already.\nNo link leads nowhere.\n";
    project.shows(&["--accept", accept, "--write"], 0, done);
}

#[test]
fn check_6_two_links_with_one_candidate_are_accepted_one_by_one() {
    let links = "[a](car.md)\n\n[b](old/car.md#part)";
    let car_with_part = (
        "insurance/car.md",
        page("insurance", "# Car\n\n## Part\n\ntext"),
    );
    let project = Project::new(
        "two",
        &[car_with_part, ("guides/a.md", page("guide", links))],
    );
    let accept = "guides/a.md:7=insurance/car.md";
    let out = project.fix(&["--accept", accept, "--write"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    let open = "guides/a.md:9: old/car.md#part not found. Candidate: insurance/car.md.";
    assert!(out.stdout.starts_with(open), "{}", out.stdout);
    let new = page("guide", "[a](../insurance/car.md)\n\n[b](old/car.md#part)");
    assert_eq!(project.text("guides/a.md"), new);
}

#[test]
fn check_6_the_part_behind_the_sign_stays_and_is_checked_in_the_new_target() {
    let accept = ["--accept", "guides/a.md:7=insurance/car.md"];
    let new = page("guide", "[b](../insurance/car.md#part)");
    let files = [
        (
            "insurance/car.md",
            page("insurance", "# A\n\n## Part\n\ntext"),
        ),
        ("guides/a.md", page("guide", "[b](old/car.md#part)")),
    ];
    let project = Project::new("part-0", &files);
    let would = project.fix(&accept);
    assert_eq!(would.code, 0, "{}{}", would.stdout, would.stderr);
    let out = project.fix(&[&accept[..], &["--write"]].concat());
    assert_eq!(project.text("guides/a.md"), new);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.ends_with("Changed 1 link in 1 document.\n"));
    assert_eq!(project.lore(&["check"]).code, 0);
}

#[test]
fn check_6_a_candidate_without_the_heading_does_not_fit() {
    let files = [
        (
            "docs/decisions/README.md",
            page("guide", "# Architecture decision records\n"),
        ),
        (
            "docs/CONTRIBUTING.md",
            page("guide", "[lic](../README.md#license)\n"),
        ),
    ];
    let project = Project::new("missing-heading", &files);
    let out = project.fix(&[]);
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout
            .contains("docs/CONTRIBUTING.md:7: ../README.md#license not found. No file fits."),
        "{}",
        out.stdout
    );
    assert!(
        !out.stdout.contains("Candidate:"),
        "must not propose a candidate lacking the heading: {}",
        out.stdout
    );
    project.refuses(
        "docs/CONTRIBUTING.md:7=docs/decisions/README.md",
        "docs/CONTRIBUTING.md:7 has no broken link that Lore would lead to \
         docs/decisions/README.md. Nothing written. See the proposals with: lore check --fix",
    );
}

#[test]
fn check_6_links_with_one_definition_are_repaired_together() {
    let text = page("guide", "[a][c]\n\n[b][c]\n\n[c]: car.md");
    let project = Project::new("definition", &[car(), ("guides/a.md", text.clone())]);
    // Both have their address in the definition, so its line counts.
    let accept = ["--accept", "guides/a.md:11=insurance/car.md"];
    let would = project.fix(&accept);
    assert!(!would.stdout.contains("not found"), "{}", would.stdout);
    assert_eq!(would.code, 0, "{}", would.stderr);
    let out = project.fix(&[&accept[..], &["--write"]].concat());
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(!out.stdout.contains("not found"), "{}", out.stdout);
    let new = text.replace("]: car.md", "]: ../insurance/car.md");
    assert_eq!(project.text("guides/a.md"), new);
    assert_eq!(project.lore(&["check"]).code, 0);
}

#[test]
fn check_6_and_g5_what_else_stops_is_named_and_gives_the_exit_of_check() {
    let private = "stops   guides/a.md:9: network (rfc1918-ip)";
    let label = "stops   notes/b.md:1: title is missing.";
    let accept = ["--accept", "guides/a.md:7=insurance/car.md"];
    let with_ip = page("guide", "[a](car.md)\n\nThe router is 192.168.0.1.");
    let plain = page("guide", "[a](car.md)");
    let no_title = page("note", "# B").replace("title: A\n", "");
    for (n, (text, note, enforce, lines, code)) in [
        (&with_ip, page("note", "# B"), "block", &[private][..], 1),
        (&with_ip, page("note", "# B"), "list", &[private], 1),
        (&plain, no_title.clone(), "block", &[label], 1),
        (&plain, no_title.clone(), "list", &[], 0),
        (&with_ip, no_title, "block", &[private, label], 1),
        (&plain, page("note", "# B"), "block", &[], 0),
    ]
    .into_iter()
    .enumerate()
    {
        let files = [car(), ("guides/a.md", text.clone()), ("notes/b.md", note)];
        let project = Project::new(&format!("stops-{n}"), &files);
        project.put("lore.yaml", format!("enforce: {enforce}\n{SETTINGS}"));
        // The preview, the repair, and a call with nothing left to repair.
        for args in [&accept[..], &[&accept[..], &["--write"]].concat(), &[]] {
            let out = project.fix(args);
            let shown: Vec<&str> = (out.stdout.lines())
                .filter(|line| line.starts_with("stops"))
                .collect();
            assert_eq!(shown.len(), lines.len(), "{n} {args:?}: {}", out.stdout);
            for line in lines {
                let is_there = shown.iter().any(|shown| shown.starts_with(line));
                assert!(is_there, "{n} {args:?}: {}", out.stdout);
            }
            assert_eq!(out.code, code, "{n} {args:?}: {}", out.stdout);
            assert!(!out.stdout.contains("192.168"), "{}", out.stdout);
        }
        assert_eq!(project.lore(&["check"]).code, code, "{n}");
        // What could not be read counts more than any fault.
        project.put("notes/old.md", b"caf\xe9\n");
        let out = project.fix(&[]);
        assert_eq!(out.code, 2, "{n}: {}", out.stdout);
        assert!(
            out.stdout.contains("unread  notes/old.md"),
            "{}",
            out.stdout
        );
    }
}

/// A fault of style is one like any other: it is named beside the repair, and
/// the exit status is that of the check. A hint is not shown.
#[test]
fn check_6_and_36_a_fault_of_style_stops_beside_a_repair_and_a_hint_does_not() {
    let text = page("guide", "# A\n\n[a](car.md)\n\n```\nb\n```");
    let accept = ["--accept", "guides/a.md:9=insurance/car.md"];
    let found = "guides/a.md:11: the code block names no language.";
    for (word, code) in [("stop", 1), ("list", 0)] {
        let files = [car(), ("guides/a.md", text.clone())];
        let project = Project::new(&format!("style-{word}"), &files);
        let checks = format!("checks: {{style: {word}, ");
        project.put("lore.yaml", SETTINGS.replace("checks: {", &checks));
        for args in [&accept[..], &[&accept[..], &["--write"]].concat()] {
            let out = project.fix(args);
            assert_eq!((out.code, &*out.stderr), (code, ""), "{}", out.stdout);
            let line = format!("\nstops   {found}");
            assert_eq!(out.stdout.contains(&line), code == 1, "{}", out.stdout);
            assert_eq!(out.stdout.contains(found), code == 1, "{}", out.stdout);
        }
        let repaired = project.text("guides/a.md");
        assert_eq!(
            repaired,
            text.replace("(car.md)", "(../insurance/car.md)"),
            "{word}"
        );
        let out = project.lore(&["check"]);
        assert_eq!(out.code, code, "{}", out.stdout);
        assert!(out.stdout.contains(found), "{}", out.stdout);
    }
}

#[test]
fn check_6_a_name_in_brackets_and_a_label_are_repaired_too() {
    let text = page("note", "[[old/car|the car]]").replace("\n---\n\n", "\nabout: car.md\n---\n\n");
    let project = Project::new("forms", &[car(), ("notes/a.md", text)]);
    let args = [
        "--accept",
        "notes/a.md:5=insurance/car.md",
        "--accept",
        "notes/a.md:8=insurance/car.md",
        "--write",
    ];
    let out = project.fix(&args);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.ends_with("Changed 2 links in 1 document.\n"));
    let check = project.lore(&["check"]);
    assert_eq!(check.code, 0, "{}", check.stdout);
    let new = project.text("notes/a.md");
    assert!(new.contains("|the car]]"), "{new}");
}

#[test]
fn check_6_line_ends_and_the_byte_order_mark_stay() {
    let text = format!("\u{feff}{}", page("guide", "[a](car.md)  \n\nend")).replace('\n', "\r\n");
    let project = Project::new("bytes", &[car(), ("guides/a.md", text.clone())]);
    let accept = "guides/a.md:7=insurance/car.md";
    let out = project.fix(&["--accept", accept, "--write"]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    let new = text.replace("(car.md)", "(../insurance/car.md)");
    assert_eq!(project.text("guides/a.md"), new);
}

#[test]
fn check_7_several_files_or_none_are_named_and_nothing_is_written() {
    let project = Project::new(
        "several",
        &[
            ("insurance/plan.md", page("insurance", "# A")),
            ("notes/plan.md", page("note", "# A")),
            // An excluded file is no candidate.
            ("drafts/gone.md", page("note", "# A")),
            ("guides/a.md", page("guide", "[a](plan.md)\n\n[b](gone.md)")),
        ],
    );
    let two = "guides/a.md:7: plan.md not found. 2 files fit: insurance/plan.md, notes/plan.md.";
    let none = "guides/a.md:9: gone.md not found. No file fits.";
    project.shows(&[], 1, &format!("{two}\n{none}\nNothing written.\n"));
    project.refuses(
        "guides/a.md:7=notes/plan.md",
        &format!("{two} Correct it by hand. Nothing written."),
    );
}

#[test]
fn check_48_a_record_of_codeflow_stays_as_it_is() {
    let record = "project-management/tasks/TSK-012.md";
    let project = Project::new(
        "record",
        &[
            ("guides/replace-the-battery.md", page("guide", "# A")),
            (record, page("note", "[a](replace-the-battery.md)")),
            (".codeflow/project.toml", String::new()),
        ],
    );
    let line = format!(
        "{record}:7 belongs to CodeFlow. Proposed: guides/replace-the-battery.md. Not changed."
    );
    project.shows(&[], 1, &format!("{line}\nNothing written.\n"));
    let out = project.fix(&["--write"]);
    assert!(out.stdout.starts_with(&line), "{}", out.stdout);
    project.refuses(
        &format!("{record}:7=guides/replace-the-battery.md"),
        &format!("{line} Nothing written."),
    );
}

#[test]
fn g10_a_document_with_broken_labels_is_left_alone() {
    let text = "---\ntype: [guide\n---\n\n[a](car.md)\n".to_string();
    let project = Project::new("labels", &[car(), ("guides/a.md", text)]);
    let out = project.fix(&[]);
    let line = "guides/a.md:5: car.md not found. Candidate: insurance/car.md. Its labels cannot \
                be read. Repair them first.";
    assert!(out.stdout.starts_with(line), "{}", out.stdout);
    project.refuses(
        "guides/a.md:5=insurance/car.md",
        &format!("{line} Nothing written."),
    );
}

#[test]
fn a_target_that_lore_does_not_propose_is_refused() {
    let files = [
        car(),
        ("notes/b.md", page("note", "# A")),
        ("guides/a.md", page("guide", "[a](car.md)")),
    ];
    let project = Project::new("wrong", &files);
    for accept in ["guides/a.md:7=notes/b.md", "guides/a.md:8=insurance/car.md"] {
        let (place, target) = accept.split_once('=').expect("a target");
        project.refuses(
            accept,
            &format!(
                "{place} has no broken link that Lore would lead to {target}. Nothing written. \
                 See the proposals with: lore check --fix"
            ),
        );
    }
    project.refuses(
        "guides/a.md",
        "--accept needs FILE:LINE=TARGET, as lore check --fix shows it. Nothing written.",
    );
    // One wrong value stops the right one beside it.
    let before = snapshot(&project.0);
    let right = "guides/a.md:7=insurance/car.md";
    let out = project.fix(&["--accept", right, "--accept", "x.md:1=y.md", "--write"]);
    assert_eq!(out.code, 2);
    assert!(snapshot(&project.0) == before, "a refused call wrote");
}

#[test]
fn a_saved_preview_is_written_exactly_or_not_at_all() {
    let files = [car(), ("guides/a.md", page("guide", "[a](car.md)"))];
    let project = Project::new("saved", &files);
    let place = outside("fix-saved-preview");
    let file = place.join("preview.json");
    let file = file.to_str().expect("a name");
    let accept = ["--accept", "guides/a.md:7=insurance/car.md"];
    let out = project.fix(&[&accept[..], &["--save-preview", file]].concat());
    assert_eq!(out.code, 0, "{}", out.stderr);
    let with_preview = [&accept[..], &["--preview", file, "--write"]].concat();

    project.put("guides/a.md", page("guide", "[a](car.md) more"));
    let before = snapshot(&project.0);
    let out = project.fix(&with_preview);
    let stale = "lore: Preview is stale: guides/a.md changed. Nothing written.";
    assert_eq!(out.code, 2);
    assert!(out.stderr.starts_with(stale), "{}", out.stderr);
    assert!(snapshot(&project.0) == before, "a stale preview wrote");

    project.put("guides/a.md", &files[1].1);
    let out = project.fix(&with_preview);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(project
        .text("guides/a.md")
        .contains("(../insurance/car.md)"));
}

#[test]
fn options_that_do_not_go_together_are_refused() {
    let project = Project::new("options", &[car()]);
    for (args, message) in [
        (&["--write"][..], "--write needs --fix"),
        (&["--accept", "a.md:1=b.md"], "--accept needs --fix"),
        (&["--preview", "x"], "--preview needs --fix"),
        (
            &["--fix", "--format", "json"],
            "--fix does not go together with --format json. Leave out --format json, or run lore \
             check --format json without --fix.",
        ),
        (
            &["--fix", "--hide-paths"],
            "--fix does not go together with --hide-paths. Leave out --hide-paths, or run lore \
             check --hide-paths without --fix.",
        ),
        (
            &["--fix", "--style"],
            "--fix does not go together with --style: beside the links, --fix shows only what \
             stops, and --style asks for hints. Run lore check --style by itself.",
        ),
        (
            &["--fix", "--write", "--save-preview", "x"],
            "--save-preview does not go together with --write",
        ),
    ] {
        let out = project.lore(&[&["check"], args].concat());
        assert_eq!((out.code, &*out.stdout), (2, ""));
        let first = out.stderr.lines().next();
        assert_eq!(first, Some(&*format!("lore: {message}")));
    }
}

#[test]
fn only_the_documents_of_the_call_are_repaired() {
    let link = page("guide", "[a](car.md)");
    let files = [
        car(),
        ("guides/a.md", link.clone()),
        ("guides/b.md", link.clone()),
    ];
    let project = Project::new("changed", &files);
    let out = project.fix(&["--changed", "guides/b.md"]);
    assert!(out.stdout.contains("guides/b.md:7"), "{}", out.stdout);
    assert!(!out.stdout.contains("guides/a.md"), "{}", out.stdout);
    let out = project.lore(&["check", "guides/a.md", "--fix"]);
    let call = "Repair with: lore check guides/a.md --fix --accept guides/a.md:7=";
    assert!(out.stdout.contains(call), "{}", out.stdout);
    assert!(!out.stdout.contains("guides/b.md"), "{}", out.stdout);
}

#[test]
fn with_enforce_list_an_open_link_does_not_stop() {
    let files = [car(), ("guides/a.md", page("guide", "[a](gone.md)"))];
    let project = Project::new("list", &files);
    project.put("lore.yaml", format!("enforce: list\n{SETTINGS}"));
    let text = "guides/a.md:7: gone.md not found. No file fits.\nNothing written.\n";
    project.shows(&[], 0, text);
}

#[test]
fn check_6_heading_filter_uses_configured_heading_space() {
    let files = [
        (
            "insurance/doc.md",
            page("insurance", "## First Section\n\nDetails."),
        ),
        ("guides/ok.md", page("guide", "[ok](doc.md#first_section)")),
        (
            "guides/wrong.md",
            page("guide", "[wrong](doc.md#first-section)"),
        ),
    ];
    let project = Project::new("heading-space", &files);
    project.put("lore.yaml", format!("heading_space: \"_\"\n{SETTINGS}"));
    let out = project.fix(&[]);
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains(
            "guides/ok.md:7: doc.md#first_section not found. Candidate: insurance/doc.md."
        ),
        "underscore anchor should match candidate under heading_space '_':\n{}",
        out.stdout
    );
    assert!(
        out.stdout
            .contains("guides/wrong.md:7: doc.md#first-section not found. No file fits."),
        "hyphen anchor should not fit under heading_space '_':\n{}",
        out.stdout
    );
}

#[cfg(unix)]
#[test]
fn check_6_heading_check_uses_guarded_reader_and_refuses_symlink_swap() {
    use std::os::unix::fs::symlink;

    let top = outside("proposal-guard");
    let root = top.join("col");
    fs::create_dir_all(root.join("guides")).unwrap();
    fs::create_dir_all(root.join("other")).unwrap();
    let outside_file = top.join("outside.md");
    fs::write(&outside_file, "# Secret Heading\n").unwrap();
    fs::write(
        root.join(lore_core::CONFIG_FILE),
        "checks: {orphans: off}\ntypes: {guide: {folder: guides}}\nlabels: {type: {form: word}}\n",
    )
    .unwrap();
    fs::write(
        root.join("guides/a.md"),
        "---\ntype: guide\n---\n\n[a](target.md#secret-heading)\n",
    )
    .unwrap();
    fs::write(root.join("other/target.md"), "# Secret Heading\n").unwrap();

    let root_real = root.canonicalize().unwrap();
    let settings = lore_core::load_config(&root_real.join(lore_core::CONFIG_FILE)).unwrap();
    let report = lore_core::check(&root_real, &settings, lore_core::Date::today_utc()).unwrap();
    let walked = lore_core::walk::walk(&root_real);
    let tree = lore_core::targets::Tree::new(&root_real, &walked);

    // Swap the walked regular file for a symlink outside the collection.
    fs::remove_file(root_real.join("other/target.md")).unwrap();
    symlink(&outside_file, root_real.join("other/target.md")).unwrap();

    let links = lore_core::proposal::broken_links(&report, &tree, &walked, &settings);
    assert_eq!(links.len(), 1);
    assert!(
        links[0].candidates.is_empty(),
        "guarded reader must not follow symlink swap: {:?}",
        links[0].candidates
    );
}
