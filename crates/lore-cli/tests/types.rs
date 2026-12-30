//! The ready sets and the check of labels against the type of a document.
//! The numbers in the names are those of the list of cases.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{check, lore, scratch, write};
use lore_core::Config;

const SETTINGS: &str = "\
labels:
  status: {form: word, words: {draft: Not yet., stable: It holds., deprecated: Not any more.}}
  kind: {form: word}
  amount: {form: number}
  ends: {form: date}
  last_reviewed: {form: date}
  tags: {form: list of words}
  replaced_by: {form: path}
always_optional: [tags, replaced_by]
tag_list: {battery: 'The battery, in German Akku.'}
entry_points: [README.md, start.md]
types:
  guide: {folder: guides, required: [status], optional: [last_reviewed], max_age_days: 30}
  insurance: {required: [kind], optional: [ends], allowed: {kind: [car]}}
  bill: {optional: [amount], file_name: day}
  note: {}
";

/// A collection with `settings`, whose README links to each of `files`.
fn tree(name: &str, settings: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = scratch(name);
    write(&root, "lore.yaml", settings);
    let links: String = files.iter().map(|(p, _)| format!("[x]({p})\n")).collect();
    write(&root, "README.md", format!("# Home\n\n{links}"));
    for (path, text) in files {
        write(&root, path, text);
    }
    root
}

/// A document with the lines `labels` between type, title, date and the text.
fn labelled(doc_type: &str, labels: &str) -> String {
    format!("---\ntype: {doc_type}\ntitle: A\ndate: 2026-06-01\n{labels}---\n\n# A\n")
}

/// The exit code and the lines of `lore check` for one document.
fn one(name: &str, path: &str, text: &str) -> (i32, Vec<String>) {
    let out = check(&tree(name, SETTINGS, &[(path, text)]), &[]);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
    (out.code, out.stdout.lines().map(str::to_string).collect())
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `lore.yaml` below `folder`, in the order of their names.
fn settings_files(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(folder)
        .expect("read folder")
        .map(|entry| entry.expect("entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            settings_files(&path, out);
        } else if path.file_name().is_some_and(|name| name == "lore.yaml") {
            out.push(path);
        }
    }
}

#[test]
fn every_settings_file_of_the_repository_is_accepted() {
    for (folder, count) in [("sets", 4), ("fixtures", 14)] {
        let mut files = Vec::new();
        settings_files(&repository().join(folder), &mut files);
        assert_eq!(files.len(), count, "{files:?}");
        for file in files {
            let text = fs::read_to_string(&file).expect("read settings");
            if let Err(error) = Config::parse(&text) {
                panic!("{}: {error}", file.display());
            }
        }
    }
}

#[test]
fn check_1_the_three_sets_pass_their_own_check() {
    // In the technical set twelve examples stand alone, which is only listed.
    for (set, documents, listed) in [
        ("personal-affairs", 28, 0),
        ("personal-project", 19, 0),
        ("technical-project", 21, 12),
    ] {
        let folder = repository().join("sets").join(set);
        let out = lore([
            "check".as_ref(),
            folder.join("examples").as_os_str(),
            "--config".as_ref(),
            folder.join("lore.yaml").as_os_str(),
            "--as-of=2026-12-24".as_ref(),
        ]);
        assert_eq!(out.code, 0, "{set}: {}{}", out.stdout, out.stderr);
        let mut lines = out.stdout.lines();
        let first = format!("{documents} documents checked, 0 stop, {listed} listed");
        assert_eq!(lines.next(), Some(first.as_str()));
        for line in lines {
            assert!(
                line.contains("no other document links to this one"),
                "{line}"
            );
        }
    }
}

#[test]
fn check_2_a_missing_label_stops_with_file_and_line() {
    let text = "---\ntype: guide\ntitle: A\ndate: 2026-06-01\n---\n\n# A\n";
    let (code, lines) = one("types-2", "guides/replace-the-battery.md", text);
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        [
            "2 documents checked, 1 stop, 0 listed",
            "stops   guides/replace-the-battery.md:1: status is missing. A guide needs: type, \
             title, date, status",
        ]
    );
}

#[test]
fn check_3_an_unknown_tag_is_only_listed() {
    let text = labelled("note", "tags: [akku]\n");
    let (code, lines) = one("types-3", "a.md", &text);
    assert_eq!(code, 0);
    assert_eq!(
        lines,
        [
            "2 documents checked, 0 stop, 1 listed",
            "listed  a.md:5: tag \"akku\" is not in the list. Did you mean \"battery\"?",
        ]
    );
}

#[test]
fn check_4_a_folder_that_was_taken_over_would_stop() {
    let settings = format!("enforce: list\nchecks: {{unlabelled: stop}}\n{SETTINGS}");
    let text = "---\ntitle: Roadmap\n---\n\n# Roadmap\n";
    let root = tree("types-4", &settings, &[("docs/plan/roadmap.md", text)]);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0);
    assert_eq!(
        out.stdout,
        "2 documents checked, 0 stop, 1 would stop, 0 listed\n\
         would stop  docs/plan/roadmap.md: type is missing (enforce: list)\n"
    );
}

const WITHOUT_TYPE: [(&str, &str); 3] = [
    ("notes/hours-of-sun.md", "# Hours of sun\n"),
    ("notes/rain.md", "# Rain\n"),
    ("notes/wind.md", "---\ntitle: Wind\n---\n\n# Wind\n"),
];

#[test]
fn check_21_documents_without_labels_are_listed_in_one_line() {
    let root = tree("types-21", SETTINGS, &WITHOUT_TYPE);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0);
    assert_eq!(
        out.stdout,
        "4 documents checked, 0 stop, 3 listed\nlisted  Not labelled yet: 3 files\n"
    );
    // A program gets their names.
    let json = check(&root, &["--format", "json"]);
    let report: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    let names = WITHOUT_TYPE.map(|(path, _)| path);
    assert_eq!(report["not_labelled"], serde_json::json!(names));
    assert_eq!(report["summary"]["not_labelled"], 3);
}

#[test]
fn check_22_documents_without_labels_stop_where_the_project_asks() {
    let settings = format!("checks: {{unlabelled: stop}}\n{SETTINGS}");
    let out = check(&tree("types-22", &settings, &WITHOUT_TYPE), &[]);
    assert_eq!(out.code, 1);
    assert_eq!(
        out.stdout,
        "4 documents checked, 3 stop, 0 listed\n\
         stops   notes/hours-of-sun.md:1: no labels at the top\n\
         stops   notes/rain.md:1: no labels at the top\n\
         stops   notes/wind.md: type is missing\n"
    );
}

#[test]
fn check_23_a_text_that_begins_with_a_dividing_line() {
    for (n, text) in ["---\n\n- one\n- two\n", "---\n\nText.\n\n---\n\nMore.\n"]
        .iter()
        .enumerate()
    {
        let (code, lines) = one(&format!("types-23-{n}"), "notes/list.md", text);
        assert_eq!(code, 1);
        assert_eq!(
            lines[1..],
            [
                "stops   notes/list.md:1: A line --- at the very top begins the labels. Put an \
                 empty line before it."
            ]
        );
    }
}

#[test]
fn only_the_links_of_a_page_without_labels_are_checked() {
    for (n, top) in [
        "---\ntitle: [\n---\n",
        "---\ntitle: A\ntitle: B\n---\n",
        "---\ntitle: A\n",
    ]
    .iter()
    .enumerate()
    {
        let text = format!("{top}\n# Rules\n\n[gone](gone.md)\n");
        let (code, lines) = one(&format!("types-without-{n}"), "notes/AGENTS.md", &text);
        assert_eq!(code, 1);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("gone.md not found"), "{lines:?}");
    }
}

#[test]
fn a_page_without_labels_has_links_between_two_rules_and_no_label() {
    let text = "---\n\nSee [the list](gone.md).\n\n---\n\n# Rules\n";
    let (code, lines) = one("types-between-rules", "notes/AGENTS.md", text);
    assert_eq!(code, 1, "{lines:?}");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[1].starts_with("stops   notes/AGENTS.md:3: gone.md not found"),
        "{lines:?}"
    );
    // What looks like a label names no file.
    let text = "---\nreplaced_by: gone.md\nresource: gone.pdf\n---\n\n# Rules\n";
    let (code, lines) = one("types-stray-label", "notes/AGENTS.md", text);
    assert_eq!(code, 0, "{lines:?}");
    assert_eq!(lines.len(), 1, "{lines:?}");
}

#[test]
fn check_24_a_broken_link_stops_in_a_document_without_labels() {
    let text = "# Hours of sun\n\nOne.\n\nTwo.\n\nSee [the timer](timer.md).\n";
    let (code, lines) = one("types-24", "notes/hours-of-sun.md", text);
    assert_eq!(code, 1);
    assert!(
        lines[1].starts_with("stops   notes/hours-of-sun.md:7: timer.md not found"),
        "{lines:?}"
    );
    assert_eq!(lines[2], "listed  Not labelled yet: 1 file");
}

#[test]
fn check_38_an_unknown_type_stops_and_an_unknown_label_is_listed() {
    let (code, lines) = one("types-38", "notes/a.md", &labelled("memo", ""));
    assert_eq!(code, 1);
    assert_eq!(
        lines[1],
        "stops   notes/a.md:2: type \"memo\" is not in lore.yaml."
    );
    let (code, lines) = one("types-38-label", "a.md", &labelled("note", "colour: red\n"));
    assert_eq!(code, 0);
    assert!(
        lines[1].starts_with("listed  a.md:5: the label \"colour\" is not in lore.yaml."),
        "{lines:?}"
    );
}

#[test]
fn check_39_g4_and_g16_a_wrong_form_or_word_stops() {
    for (name, path, text, line) in [
        (
            "amount",
            "2026-12-08-electricity.md",
            labelled("bill", "amount: 74,30\n"),
            "stops   2026-12-08-electricity.md:5: amount \"74,30\" is not a number. Write 74.30.",
        ),
        (
            "kind",
            "car.md",
            labelled("insurance", "kind: motor\n"),
            "stops   car.md:5: kind \"motor\" is not allowed for an insurance. Allowed: car.",
        ),
        (
            "date",
            "car.md",
            labelled("insurance", "kind: car\nends: \"2027-02-30\"\n"),
            "stops   car.md:6: ends \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD.",
        ),
    ] {
        let (code, lines) = one(&format!("types-39-{name}"), path, &text);
        assert_eq!((code, lines[1].as_str()), (1, line));
    }
}

#[test]
fn check_42_orphan_folder_age_and_name_are_listed() {
    let old = labelled("guide", "status: stable\nlast_reviewed: 2026-05-01\n");
    let root = tree("types-42", SETTINGS, &[]);
    write(&root, "other/old.md", old);
    write(&root, "electricity.md", labelled("bill", ""));
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    for line in [
        "3 documents checked, 0 stop, 5 listed\n",
        "\nlisted  electricity.md: no other document links to this one. ",
        "\nlisted  electricity.md: a bill's name must begin with the day, YYYY-MM-DD",
        "\nlisted  other/old.md: no other document links to this one. ",
        "\nlisted  other/old.md: lies in other/, but a guide belongs in guides/. ",
        "\nlisted  other/old.md:6: last reviewed 60 days ago, a guide at most 30. ",
    ] {
        assert!(out.stdout.contains(line), "{line}: {}", out.stdout);
    }
    // The personal sets switch the first one off.
    write(
        &root,
        "lore.yaml",
        format!("checks: {{orphans: off}}\n{SETTINGS}"),
    );
    let out = check(&root, &[]);
    assert!(out.stdout.contains(" 3 listed\n"), "{}", out.stdout);
}

/// A document that another one names by its id in a label, as in
/// `epic_id: EPC-001`, is no orphan. A document that names itself so is one.
#[test]
fn a_document_named_by_its_id_in_a_label_is_no_orphan() {
    let settings = "\
labels:
  id: {form: text}
  epic_id: {form: text}
types:
  note: {optional: [id, epic_id]}
";
    let root = tree("types-named-by-id", settings, &[]);
    write(&root, "epic.md", labelled("note", "id: EPC-001\n"));
    write(&root, "task.md", labelled("note", "epic_id: EPC-001\n"));
    write(
        &root,
        "alone.md",
        labelled("note", "id: EPC-002\nepic_id: EPC-002\n"),
    );
    let out = check(&root, &[]);
    let orphan = |path: &str| format!("\nlisted  {path}: no other document links to this one. ");
    assert!(!out.stdout.contains(&orphan("epic.md")), "{}", out.stdout);
    assert!(out.stdout.contains(&orphan("task.md")), "{}", out.stdout);
    assert!(out.stdout.contains(&orphan("alone.md")), "{}", out.stdout);
}

/// A path in inline code does not count as a link: the document stays an
/// orphan, and the report names where it is mentioned in code (redacted under
/// `--hide-paths`). Fenced code blocks and self-mentions are not named.
#[test]
fn a_document_mentioned_only_in_inline_code_stays_orphan_and_names_mention() {
    let settings = "types:\n  note: {}\n";
    let root = tree("types-cited-in-code", settings, &[]);
    write(
        &root,
        "README.md",
        "# Home\n\nSee `docs/canary.md`, `docs/anchored.md#results`, and `docs/missing-in-code.md`.\n\n```text\ndocs/fenced-only.md\n```\n",
    );
    write(
        &root,
        "docs/canary.md",
        format!("{}See `sibling.md`.\n", labelled("note", "")),
    );
    write(&root, "docs/sibling.md", labelled("note", ""));
    write(&root, "docs/anchored.md", labelled("note", ""));
    write(&root, "docs/fenced-only.md", labelled("note", ""));
    write(
        &root,
        "docs/self-only.md",
        format!("{}Self `docs/self-only.md`.\n", labelled("note", "")),
    );
    write(&root, "docs/lonely.md", labelled("note", ""));

    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains(
            "listed  docs/canary.md: no other document links to this one (mentioned in code in README.md)."
        ),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(
            "listed  docs/sibling.md: no other document links to this one (mentioned in code in docs/canary.md)."
        ),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(
            "listed  docs/anchored.md: no other document links to this one (mentioned in code in README.md)."
        ),
        "{}",
        out.stdout
    );
    let plain_orphan =
        |path: &str| format!("\nlisted  {path}: no other document links to this one. Link to it,");
    assert!(
        out.stdout.contains(&plain_orphan("docs/fenced-only.md")),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(&plain_orphan("docs/self-only.md")),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(&plain_orphan("docs/lonely.md")),
        "{}",
        out.stdout
    );

    let hidden = check(&root, &["--hide-paths"]);
    assert_eq!(hidden.code, 0, "{}{}", hidden.stdout, hidden.stderr);
    assert!(
        !hidden.stdout.contains("README.md") && !hidden.stdout.contains("docs/canary.md"),
        "{}",
        hidden.stdout
    );
}

#[test]
fn g10_and_g11_broken_labels_stop_and_the_links_are_still_checked() {
    let text = "---\ntype: note\ntitle: A\nends\ndate: 2026-06-01\n---\n\n[x](gone.md)\n";
    let (code, lines) = one("types-g10", "car.md", text);
    assert_eq!(code, 1);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[1].starts_with("stops   car.md:"), "{lines:?}");
    assert!(
        lines[1].contains("the frontmatter cannot be read ("),
        "{lines:?}"
    );
    assert!(
        lines[1].ends_with("). Repair the line, then run again."),
        "{lines:?}"
    );
    assert!(lines[2].starts_with("stops   car.md:8: gone.md not found"));

    let text = labelled(
        "insurance",
        "ends: 2027-02-01\nkind: car\nends: 2027-03-01\n",
    );
    let (code, lines) = one("types-g11", "car.md", &text);
    assert_eq!(code, 1);
    assert_eq!(
        lines[1..],
        ["stops   car.md:7: ends stands twice (lines 5 and 7). Remove one."]
    );
}

#[test]
fn g12_and_g13_a_file_that_cannot_be_read_ends_with_2() {
    let settings = format!("max_file_bytes: 1024\n{SETTINGS}");
    let root = tree("types-g12", &settings, &[]);
    write(&root, "notes/old-letter.md", b"---\ntitle: \xe4\n---\n");
    write(&root, "reports/dump.md", "x".repeat(1025));
    let out = check(&root, &[]);
    assert_eq!(out.code, 2);
    let unread = [
        "unread  notes/old-letter.md: not UTF-8. Save it as UTF-8.\n",
        "unread  reports/dump.md: larger than 1 KiB, not read. Raise max_file_bytes or exclude \
         it.\n",
    ];
    assert!(out.stdout.contains(&unread.concat()), "{}", out.stdout);
    assert!(out.stdout.starts_with("1 document checked, 0 stop, "));
    assert!(out.stdout.contains(", 2 not read\n"), "{}", out.stdout);

    // A byte order mark and Windows line ends are accepted.
    let text = format!("\u{feff}{}", labelled("note", "").replace('\n', "\r\n"));
    let (code, lines) = one("types-g12-bom", "a.md", &text);
    assert_eq!((code, lines.len()), (0, 1), "{lines:?}");
}

#[cfg(unix)]
#[test]
fn privacy_12_a_folder_that_cannot_be_read_ends_check_with_2() {
    use std::os::unix::fs::PermissionsExt;

    let root = tree(
        "types-folder",
        SETTINGS,
        &[("drafts/private/a.md", "# A\n")],
    );
    write(&root, "README.md", "# Home\n");
    let folder = root.join("drafts/private");
    let set = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    set(0o000);
    let can_read_all = fs::read_dir(&folder).is_ok();
    let out = check(&root, &[]);
    let json = check(&root, &["--format", "json"]);
    set(0o755);
    if can_read_all {
        eprintln!("skipped: this user may read every folder");
        return;
    }
    assert_eq!(out.code, 2);
    assert!(
        out.stdout.starts_with(
            "1 document checked, 0 stop, 0 listed, 1 not read\nunread  drafts/private"
        ),
        "{}",
        out.stdout
    );
    assert_eq!(json.code, 2);
    let report: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(report["not_read"][0]["code"], "unreadable-directory");
}

#[test]
fn g17_a_label_with_a_path_out_of_the_collection_stops() {
    let text = labelled("note", "replaced_by: ../other/car.md\n");
    let (code, lines) = one("types-g17", "car.md", &text);
    assert_eq!(code, 1);
    assert!(
        lines[1].starts_with("stops   car.md:5: replaced_by ../other/car.md lies outside"),
        "{lines:?}"
    );
}

#[test]
fn g29_the_json_report_says_the_same_as_the_text() {
    let files = [
        ("a.md", labelled("note", "tags: [akku]\n[gone]: x\n")),
        ("b.md", labelled("memo", "")),
        ("c.md", "# C\n".to_string()),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let root = tree("types-g29", SETTINGS, &files);
    write(&root, "d.md", [0xff, 0xfe]);
    let text = check(&root, &[]);
    let json = check(&root, &["--format", "json"]);
    assert_eq!((text.code, json.code), (2, 2));
    let report: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    let field = |value: &serde_json::Value, name: &str| value[name].as_str().unwrap().to_string();
    let mut lines = Vec::new();
    for unread in report["not_read"].as_array().unwrap() {
        lines.push(format!(
            "unread  {}: {}",
            field(unread, "path"),
            field(unread, "message")
        ));
    }
    for finding in report["findings"].as_array().unwrap() {
        let word = match finding["level"].as_str() {
            Some("fault") => "stops  ",
            Some("hint") => "listed ",
            other => panic!("{other:?}"),
        };
        let line = finding["line"].as_u64();
        lines.push(format!(
            "{word} {}{}: {}",
            field(finding, "path"),
            line.map(|n| format!(":{n}")).unwrap_or_default(),
            field(finding, "message")
        ));
    }
    let count = report["not_labelled"].as_array().unwrap().len();
    lines.push(format!("listed  Not labelled yet: {count} file"));
    assert_eq!(text.stdout.lines().skip(1).collect::<Vec<_>>(), lines);
    let summary = &report["summary"];
    let first = format!(
        "{} documents checked, {} stop, {} listed, {} not read",
        summary["documents"], summary["stop"], summary["listed"], summary["not_read"]
    );
    assert_eq!(text.stdout.lines().next(), Some(first.as_str()));
}

#[test]
fn point_12_and_point_60_a_replaced_document_and_a_name_are_listed() {
    let labels = "status: stable\nreplaced_by: b.md\n";
    let files = [
        ("guides/a.md", labelled("guide", labels)),
        ("guides/b.md", labelled("guide", "status: stable\n")),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let out = check(&tree("types-point-12", SETTINGS, &files), &[]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let line = "listed  guides/a.md:6: replaced_by is set, but status is \"stable\". Write \
                status: deprecated\n";
    assert!(out.stdout.contains(line), "{}", out.stdout);

    let (code, lines) = one(
        "types-point-60",
        "2026-12-electricity.md",
        &labelled("bill", ""),
    );
    assert_eq!(code, 0);
    assert!(
        lines[1]
            .starts_with("listed  2026-12-electricity.md: a bill's name must begin with the day"),
        "{lines:?}"
    );
}

#[test]
fn g5_check_never_ends_with_another_number() {
    let root = tree("types-g5", SETTINGS, &[]);
    assert_eq!(check(&root, &[]).code, 0);
    write(&root, "README.md", "[x](gone.md)\n");
    assert_eq!(check(&root, &[]).code, 1);
    write(&root, "a.md", [0xff]);
    assert_eq!(check(&root, &[]).code, 2);
    assert_eq!(check(&root, &["--unknown"]).code, 2);
}
