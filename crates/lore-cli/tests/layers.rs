//! Settings that build on a ready set or on another file, and the set for a
//! project that CodeFlow manages.

mod common;

use std::path::{Path, PathBuf};

use common::{check, lore, scratch, snapshot, write, Output};
use serde_json::{json, Value};

/// A collection with `files`, of which the first is its `lore.yaml`.
fn tree(name: &str, settings: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = scratch(&format!("layers-{name}"));
    write(&root, "lore.yaml", settings);
    for (path, text) in files {
        write(&root, path, text);
    }
    root
}

fn report(root: &Path) -> Value {
    let out = check(root, &["--format", "json"]);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
    serde_json::from_str(&out.stdout).expect("a JSON report")
}

fn ask(root: &Path, command: &str, args: &[&str]) -> Output {
    let mut all = vec![command.as_ref(), "--folder".as_ref(), root.as_os_str()];
    all.extend(
        args.iter()
            .map(|arg| AsRef::<std::ffi::OsStr>::as_ref(*arg)),
    );
    all.push("--as-of=2026-06-30".as_ref());
    lore(all)
}

/// A settings file below another one, with a type and a rule of its own.
const BELOW: &str = "\
extends: technical-project
exclude: ['drafts/**']
without_labels: [LEGAL.md]
privacy: {allow_paths: ['samples/**'], off: [cgnat-ip]}
checks: {orphans: off}
types:
  guide: {max_age_days: 30}
  fault:
";

const GUIDE: &str = "\
---
type: guide
title: A
date: 2026-01-01
status: stable
last_reviewed: 2026-04-01
---

# A
";

#[test]
fn the_nearer_layer_wins_for_each_key() {
    let root = tree(
        "wins",
        "extends: .codeflow/lore.yaml\nexclude: ['old/**']\nenforce: list\n\
         types:\n  guide: {optional: [last_reviewed]}\n  fault: {folder: faults}\n",
        &[
            (".codeflow/lore.yaml", BELOW),
            ("guides/a.md", GUIDE),
            (
                "guides/b.md",
                &GUIDE.replace("last_reviewed: 2026-04-01", "audience: user"),
            ),
            ("faults/c.md", "---\ntype: fault\ntitle: C\n---\n"),
            ("drafts/d.md", "[x](gone.md)\n"),
            ("old/e.md", "[x](gone.md)\n"),
            ("LEGAL.md", "# Terms\n"),
        ],
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.stdout,
        // `fault` is taken away in the middle and new in the nearest layer,
        // so nothing of the set is left of it.
        "4 documents checked, 0 stop, 1 would stop, 2 listed\n\
         would stop  faults/c.md:1: date is missing. A fault needs: type, title, date \
         (enforce: list)\n\
         listed  guides/a.md:6: last reviewed 90 days ago, a guide at most 30. Review it, then \
         set last_reviewed. (rule from .codeflow/lore.yaml)\n\
         listed  guides/b.md:6: a guide has no label audience. Remove it, or add it to optional \
         in lore.yaml.\n"
    );
}

#[test]
fn a_rule_of_a_lower_layer_is_named() {
    let settings = "extends: .codeflow/lore.yaml\ntypes: {report: {file_name: plain}}\n";
    let root = tree(
        "named",
        settings,
        &[
            (".codeflow/lore.yaml", BELOW),
            ("a.md", &GUIDE.replace("stable", "ready")),
            ("reports/b.md", "---\ntype: report\ntitle: B\n---\n"),
        ],
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    for line in [
        "stops   a.md:5: status \"ready\" is not allowed for a guide. Allowed: draft, stable, \
         deprecated. (rule from the set technical-project)\n",
        "listed  a.md: lies at the top of the collection, but a guide belongs in guides/. Move \
         it, or name its folder under matters in lore.yaml. (rule from the set \
         technical-project)\n",
        "stops   reports/b.md:1: kind is missing. A report needs: type, title, date, kind (rule \
         from the set technical-project)\n",
        // Lore itself asks for the date.
        "stops   reports/b.md:1: date is missing. A report needs: type, title, date, kind\n",
    ] {
        assert!(out.stdout.contains(line), "{line}{}", out.stdout);
    }

    let report = report(&root);
    let findings = report["findings"].as_array().unwrap();
    let from = |code: &str| {
        let found = findings.iter().find(|f| f["code"] == code).unwrap();
        found["rule_from"].clone()
    };
    assert_eq!(from("wrong-word"), "technical-project");
    assert_eq!(from("stale"), ".codeflow/lore.yaml");

    // The name of the file is a path like every other one.
    let hidden = check(&root, &["--hide-paths", "--format", "json"]);
    assert!(!hidden.stdout.contains(".codeflow"), "{}", hidden.stdout);
    let hidden = check(&root, &["--hide-paths"]);
    assert!(
        hidden.stdout.contains("(rule from path#"),
        "{}",
        hidden.stdout
    );
}

#[test]
fn the_json_report_shows_the_joined_lists() {
    let settings = "\
extends: .codeflow/lore.yaml
exclude: ['old/**']
privacy:
  allow_emails: ['*@example.org', me@example.net]
  allow: [{file: a.md, kind: rfc1918-ip}]
types: {note: {}}
";
    let root = tree("lists", settings, &[(".codeflow/lore.yaml", BELOW)]);
    let file = ".codeflow/lore.yaml";
    assert_eq!(
        report(&root)["settings"],
        json!({
            "extends": [file, "technical-project"],
            "exclude": [
                {"value": "**/node_modules/**", "rule_from": "technical-project"},
                {"value": "**/target/**", "rule_from": "technical-project"},
                {"value": "**/.claude/**", "rule_from": "technical-project"},
                {"value": "**/.agents/**", "rule_from": "technical-project"},
                {"value": "drafts/**", "rule_from": file},
                {"value": "old/**"},
            ],
            "without_labels": [{"value": "LEGAL.md", "rule_from": file}],
            "privacy": {
                "allow": [{"file": "a.md", "kind": "rfc1918-ip"}],
                // An address is never printed, also not an allowed one.
                "allow_emails": [{"value": "*@example.org"}, {"value": "[hidden]"}],
                "allow_private_ips": [],
                "allow_paths": [{"value": "samples/**", "rule_from": file}],
            },
        })
    );
    // Without a base the report has nothing new.
    let root = tree("no-lists", "types: {note: {}}\n", &[]);
    let alone = report(&root);
    assert!(alone.get("settings").is_none());
    assert!(alone["summary"].get("records").is_none());
}

#[test]
fn what_a_lower_layer_allows_adds_up_and_what_it_switches_off_can_be_replaced() {
    let private = ["Server 10.1", ".2.3 and 100.64", ".0.1.\n"].concat();
    let files = [
        (".codeflow/lore.yaml", BELOW),
        ("samples/a.md", private.as_str()),
        ("b.md", private.as_str()),
    ];
    let root = tree("off", "extends: .codeflow/lore.yaml\n", &files);
    let out = check(&root, &[]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(out.stdout.contains("b.md:1: network (rfc1918-ip)"));
    assert!(!out.stdout.contains("cgnat-ip"), "{}", out.stdout);

    let settings = "extends: .codeflow/lore.yaml\nenforce: list\n\
                    privacy: {off: [rfc1918-ip], allow_paths: ['other/**']}\n";
    let root = tree("off-again", settings, &files);
    let out = check(&root, &[]);
    // Private data stops whatever is enforced.
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(out.stdout.contains("b.md:1: network (cgnat-ip)"));
    assert!(!out.stdout.contains("rfc1918-ip"), "{}", out.stdout);
    assert!(!out.stdout.contains("samples/a.md:"), "{}", out.stdout);
    // `lore privacy` reads the same settings.
    let out = lore(["privacy".as_ref(), root.as_os_str()]);
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.contains("b.md:1: network (cgnat-ip)"));
    assert!(!out.stdout.contains("samples/a.md:"), "{}", out.stdout);
}

#[test]
fn a_label_that_is_taken_away_leaves_the_types_too() {
    let settings = "extends: technical-project\nlabels:\n  status:\n  audience:\n\
                    types: {guide: {also_in: []}}\n";
    let root = tree("label", settings, &[("guides/a.md", GUIDE)]);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout
            .contains("guides/a.md:5: the label \"status\" is not in lore.yaml."),
        "{}",
        out.stdout
    );
}

#[test]
fn tags_words_and_single_labels_are_joined_by_their_names() {
    let settings = "\
extends: technical-project
tag_list: [pump, battery]
labels:
  status: {words: {stable: It holds., old: Not any more.}}
types:
  decision: {allowed: {status: [stable]}}
  guide: {allowed: {status: [stable, old]}}
  reference:
";
    let text = GUIDE.replace("status: stable", "status: old\ntags: [pump, storage, akku]");
    let root = tree("tags", settings, &[("guides/a.md", &text)]);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    // The words of a label are replaced as a whole, the tags are not.
    assert!(out.stdout.contains(" 0 stop, 2 listed\n"), "{}", out.stdout);
    assert!(out.stdout.contains("tag \"akku\" is not in the list."));
}

#[test]
fn an_error_names_the_layer_its_line_and_the_next_step() {
    let sets = "The sets: technical-project, personal-project, personal-affairs, codeflow. A \
                file is named with its ending, for example .codeflow/lore.yaml.";
    let long = "types: {note: {}}\n";
    for (name, settings, below, error) in [
        (
            "unknown-set",
            "types: {}\nextends: codeflw\n",
            "",
            format!(
                "lore.yaml:2: extends: there is no set \"codeflw\". Did you mean \"codeflow\"? \
                 {sets}"
            ),
        ),
        (
            "missing",
            "extends: base/lore.yaml\n",
            "",
            "lore.yaml:1: extends: cannot read base/lore.yaml: no such file or folder.".to_string(),
        ),
        (
            "outside",
            "extends: ../base.yaml\n",
            "",
            "lore.yaml:1: extends: \"../base.yaml\" is not a file of the collection. Write it \
             as seen from the settings file, for example .codeflow/lore.yaml."
                .to_string(),
        ),
        (
            "no-value",
            "extends:\n",
            "",
            "lore.yaml:1: extends needs one value.".to_string(),
        ),
        (
            "circle",
            "extends: base.yaml\n",
            "types: {note: {}}\nextends: base.yaml\n",
            "lore.yaml: base.yaml:2: extends leads in a circle back to base.yaml. Remove one \
             extends."
                .to_string(),
        ),
        (
            "no-type",
            "extends: technical-project\ntypes:\n  falt:\n",
            "",
            "lore.yaml:3: \"falt\" without a value takes away a type, but no layer below has \
             this type. Did you mean \"fault\"?"
                .to_string(),
        ),
        (
            "no-label",
            "extends: base.yaml\nlabels:\n  colour:\n",
            long,
            "lore.yaml:3: \"colour\" without a value takes away a label, but no layer below has \
             this label."
                .to_string(),
        ),
        (
            "title",
            "extends: technical-project\nlabels:\n  title:\n",
            "",
            "lore.yaml:3: every document needs the label title. It cannot be taken away."
                .to_string(),
        ),
        (
            "date",
            "extends: technical-project\nlabels:\n  date: {form: text}\n",
            "",
            "lore.yaml:2: the label date needs form: date.".to_string(),
        ),
        (
            "nothing-left",
            "extends: base.yaml\ntypes:\n  note:\n",
            long,
            "lore.yaml:2: types is empty. Name at least one type of document.".to_string(),
        ),
        (
            "below",
            "extends: base.yaml\ntypes: {}\n",
            "types:\n  note: {folders: notes}\n",
            "lore.yaml: base.yaml:2: \"folders\" is not a known key. Did you mean \"folder\"?"
                .to_string(),
        ),
        (
            "below-yaml",
            "extends: base.yaml\n",
            "types: {\n",
            "lore.yaml: base.yaml:".to_string(),
        ),
        (
            "word",
            "extends: technical-project\nlabels: {progress: {words: {open: Not yet.}}}\n",
            "",
            "lore.yaml: the set technical-project:".to_string(),
        ),
        (
            "token",
            "extends: base.yaml\nprivacy: {off: [github-token]}\n",
            long,
            "lore.yaml:2: github-token cannot be switched off. Allow it for one file under \
             allow."
                .to_string(),
        ),
    ] {
        let root = tree(&format!("error-{name}"), settings, &[]);
        if !below.is_empty() {
            write(&root, "base.yaml", below);
        }
        let out = check(&root, &[]);
        assert_eq!(out.code, 2, "{name}: {}", out.stdout);
        assert!(out.stdout.is_empty());
        let said = out.stderr.strip_prefix("lore: ").unwrap_or(&out.stderr);
        assert!(
            said.starts_with(&error),
            "{name}\nwanted {error}\ngot    {said}"
        );
        // Every command reads the same settings.
        for command in ["find", "due"] {
            let args: &[&str] = if command == "find" { &["x"] } else { &[] };
            let out = ask(&root, command, args);
            assert_eq!(out.code, 2, "{name}: {}", out.stdout);
            assert!(out.stderr.contains(&error), "{name}: {}", out.stderr);
        }
    }
}

#[test]
fn there_are_at_most_three_layers() {
    let root = tree("three", "extends: a.yaml\n", &[("README.md", "# Home\n")]);
    write(&root, "a.yaml", "extends: b.yaml\n");
    write(&root, "b.yaml", "types: {note: {}}\n");
    assert_eq!(check(&root, &[]).code, 0);
    write(&root, "b.yaml", "extends: codeflow\n");
    let out = check(&root, &[]);
    assert_eq!(out.code, 2);
    assert!(
        out.stderr.contains(
            "lore.yaml: b.yaml:1: this would be layer 4, and there may be 3. Remove one extends."
        ),
        "{}",
        out.stderr
    );
}

#[cfg(unix)]
#[test]
fn a_file_below_may_not_be_a_link_out_of_the_collection() {
    let outside = scratch("layers-outside");
    write(&outside, "base.yaml", "types: {note: {}}\n");
    let root = tree("link", "extends: base.yaml\n", &[]);
    std::os::unix::fs::symlink(outside.join("base.yaml"), root.join("base.yaml")).unwrap();
    let out = check(&root, &[]);
    assert_eq!(out.code, 2);
    assert!(
        out.stderr.contains(
            "lore.yaml:1: extends: base.yaml is a link that leads out of the collection. Put \
             the file itself there."
        ),
        "{}",
        out.stderr
    );
}

#[test]
fn an_error_about_a_file_below_hides_its_path() {
    let root = tree("hidden", "extends: staff/base.yaml\n", &[]);
    write(&root, "staff/base.yaml", "types: {note: {folders: x}}\n");
    let out = check(&root, &["--hide-paths"]);
    assert_eq!(out.code, 2);
    assert!(!out.stderr.contains("staff"), "{}", out.stderr);
    let out = ask(&root, "find", &["x", "--hide-paths"]);
    assert_eq!(out.code, 2);
    assert!(!out.stderr.contains("staff"), "{}", out.stderr);
}

const TASK: &str = "---\nid: TSK-012\ntitle: Replace the battery guide\nstatus: todo\n---\n\n";

#[test]
fn g19_and_find_12_a_record_is_read_and_never_judged() {
    let text = format!("{TASK}The [guide](gone.md) of [the plan](../../docs/plans/a.md).\n");
    let plan = "---\ntype: plan\ntitle: A\ndate: 2026-06-01\nprogress: open\n---\n";
    let odd = "---\nid: TSK-013\nstatus: [\ntype: guide\n---\n\n# Odd\n";
    let root = tree(
        "record",
        "extends: codeflow\nenforce: block\n",
        &[
            ("project-management/tasks/TSK-012.md", &text),
            ("project-management/tasks/TSK-013.md", odd),
            ("docs/plans/a.md", plan),
        ],
    );
    let before = snapshot(&root);
    let out = check(&root, &[]);
    assert_eq!(out.code, 1);
    assert_eq!(
        out.stdout,
        "3 documents checked, 1 stop, 0 listed\n\
         stops   project-management/tasks/TSK-012.md:7: gone.md not found. Correct the address, \
         or remove the link.\n\
         2 of the documents are records of CodeFlow. Only their links, their type and \
         private data were checked.\n"
    );
    assert_eq!(report(&root)["summary"]["records"], 2);
    // The number is about the files that were asked for.
    let one = "project-management/tasks/TSK-012.md";
    let out = lore([
        "check".as_ref(),
        root.join(one).as_os_str(),
        "--as-of=2026-06-30".as_ref(),
    ]);
    assert!(
        out.stdout.ends_with(
            "1 of the documents is a record of CodeFlow. Only its links, its type and \
             private data were checked.\n"
        ),
        "{}",
        out.stdout
    );

    for question in [
        &["--type", "task", "--where", "status=todo"][..],
        &["battery", "--where", "type=task"][..],
    ] {
        let out = ask(&root, "find", question);
        assert!(
            out.stdout.contains("Replace the battery guide | "),
            "{}{}",
            out.stdout,
            out.stderr
        );
        assert!(out.stdout.contains(one), "{}", out.stdout);
    }
    // `lore set` sends to the owner, also when the call names another type.
    let name = root.join(one);
    let out = lore([
        "set".as_ref(),
        name.as_os_str(),
        "type=guide".as_ref(),
        "status=stable".as_ref(),
        "--write".as_ref(),
    ]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert!(
        out.stderr
            .contains("belongs to CodeFlow. Change it there.\n"),
        "{}",
        out.stderr
    );
    // Nor does a document of a person become a record.
    let out = lore([
        "set".as_ref(),
        root.join("docs/plans/a.md").as_os_str(),
        "type=task".as_ref(),
        "--write".as_ref(),
    ]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert!(
        out.stderr
            .contains("a task belongs to CodeFlow. Make or change it there.\n"),
        "{}",
        out.stderr
    );
    assert_eq!(snapshot(&root), before);
}

#[test]
fn private_data_in_a_record_stops() {
    let text = format!("{TASK}Ask {}.\n", ["jo", "@", "corp.test"].concat());
    let root = tree(
        "record-private",
        "extends: codeflow\n",
        &[("project-management/tasks/TSK-012.md", &text)],
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(
        out.stdout
            .contains("stops   project-management/tasks/TSK-012.md:7: email (email-address)"),
        "{}",
        out.stdout
    );
}

#[test]
fn no_layer_takes_an_entry_of_the_lists_that_add_up_away() {
    let lowest = "types: {note: {}}\nexclude: ['old/**']\nwithout_labels: [LEGAL.md]\n\
                  privacy: {allow_paths: ['samples/**']}\n";
    for (n, (middle, top, wrong)) in [
        ("exclude:\n", "exclude: []\n", "exclude"),
        ("exclude: {}\n", "exclude: []\n", "exclude"),
        (
            "without_labels:\n",
            "without_labels: []\n",
            "without_labels",
        ),
        ("privacy:\n", "privacy: {}\n", "privacy"),
        (
            "privacy: {allow_paths: }\n",
            "privacy: {allow_paths: []}\n",
            "allow_paths",
        ),
        (
            "privacy: {allow_emails: ~}\n",
            "privacy: {allow_emails: []}\n",
            "allow_emails",
        ),
        (
            "privacy: {allow_private_ips: ''}\n",
            "privacy: {allow_private_ips: []}\n",
            "allow_private_ips",
        ),
        ("privacy: {allow: }\n", "privacy: {allow: []}\n", "allow"),
        // The same hole, in what else is joined by its names.
        ("tag_list:\n", "tag_list: [a]\n", "tag_list"),
        ("checks:\n", "checks: {orphans: off}\n", "checks"),
    ]
    .into_iter()
    .enumerate()
    {
        let root = tree(
            &format!("never-away-{n}"),
            &format!("extends: middle.yaml\n{top}"),
            &[
                ("middle.yaml", &format!("extends: lowest.yaml\n{middle}")),
                ("lowest.yaml", lowest),
                ("old/a.md", "# Old\n"),
            ],
        );
        let error = format!("lore.yaml: middle.yaml:2: {wrong} needs ");
        for out in [check(&root, &[]), ask(&root, "find", &["old"])] {
            assert_eq!(out.code, 2, "{middle}{}", out.stdout);
            assert!(out.stderr.contains(&error), "{middle}{}", out.stderr);
        }
        // An empty list takes nothing away.
        write(&root, "middle.yaml", format!("extends: lowest.yaml\n{top}"));
        let out = ask(&root, "find", &["old"]);
        assert_eq!(out.code, 0, "{top}{}", out.stderr);
        assert!(!out.stdout.contains("old/a.md"), "{top}{}", out.stdout);
    }
}

#[test]
fn an_allowed_address_is_never_printed() {
    let address = |name: &str| [name, "@", "corp.test"].concat();
    let below = format!(
        "types: {{note: {{}}}}\nprivacy: {{allow_emails: ['{}', '{}', '*@corp.test'], \
         allow_private_ips: ['{}']}}\n",
        address("jo"),
        address("mar?a"),
        ["10.1", ".2.3"].concat()
    );
    let root = tree(
        "addresses",
        "extends: base.yaml\nprivacy: {off: [email-address, rfc1918-ip]}\n",
        &[("base.yaml", &below)],
    );
    let lists = &report(&root)["settings"]["privacy"];
    let values = |list: &str| -> Vec<Value> {
        let entries = lists[list].as_array().unwrap().iter();
        entries.map(|entry| entry["value"].clone()).collect()
    };
    assert_eq!(
        values("allow_emails"),
        ["[hidden]", "[hidden]", "*@corp.test"]
    );
    assert_eq!(values("allow_private_ips"), ["[hidden]"]);
}

#[cfg(unix)]
#[test]
fn all_layers_are_read_from_one_folder() {
    let home = scratch("layers-one-folder");
    write(&home, "mine/lore.yaml", "extends: below/base.yaml\n");
    write(&home, "mine/below/base.yaml", "types: {mine: {}}\n");
    write(&home, "other/below/base.yaml", "types: {other: {}}\n");
    let folder = home.join("mine");
    // How the path is shown is asked just before the second file is opened.
    let exchange = |name: &str| {
        if !home.join("away").exists() {
            std::fs::rename(&folder, home.join("away")).unwrap();
            std::os::unix::fs::symlink(home.join("other"), &folder).unwrap();
        }
        name.to_string()
    };
    let read = lore_core::Config::load(&folder.join("lore.yaml"), "lore.yaml", &exchange);
    assert!(home.join("away").exists());
    match read {
        Ok(settings) => panic!("read {}", settings.types[0].name),
        Err(e) => assert_eq!(
            e.to_string(),
            "lore.yaml:1: extends: below/base.yaml changed while it was opened. Run again."
        ),
    }
}

#[test]
fn extends_takes_no_path_from_the_top_of_the_disk() {
    let root = tree("absolute", "", &[("tmp/base.yaml", "types: {note: {}}\n")]);
    for path in [
        "/tmp/base.yaml",
        "//tmp/base.yaml",
        "C:/tmp/base.yaml",
        "c:base.yaml",
        "'\\tmp\\base.yaml'",
        "'\\\\server\\tmp\\base.yaml'",
        "tmp/base.yaml/",
    ] {
        write(&root, "lore.yaml", format!("extends: {path}\n"));
        let out = check(&root, &[]);
        assert_eq!(out.code, 2, "{path}{}", out.stdout);
        assert!(
            out.stderr.contains("is not a file of the collection."),
            "{path}{}",
            out.stderr
        );
    }
    write(&root, "lore.yaml", "extends: tmp/base.yaml\n");
    assert_eq!(check(&root, &[]).code, 0);
}

#[test]
fn only_a_file_named_by_its_id_is_a_record() {
    let guide = GUIDE.replace("status: stable", "status: ready");
    let task = "---\ntype: task\ntitle: A\ndate: 2026-06-01\nid: x\nstatus: todo\n---\n";
    let root = tree(
        "not-a-record",
        "extends: codeflow\nenforce: block\nchecks: {orphans: off}\n",
        &[
            ("project-management/tasks/notes.md", &guide),
            ("project-management/tasks/plain.md", "# Plain\n"),
            ("project-management/tasks/TSK-12.md", "# Too short\n"),
            ("project-management/tasks/EPC-001.md", "# Another type\n"),
            ("project-management/specs/claims.md", task),
            // CodeFlow reads none of these as a record.
            ("project-management/tasks/TSK-012.notes.md", "# Notes\n"),
            ("project-management/tasks/TSK-012-battery.md", "# Words\n"),
            ("project-management/tasks/old/TSK-012.md", "# Deeper\n"),
            ("project-management/epics/EPC-002/EPC-003.md", "# Other\n"),
            // CodeFlow still reads the older layout.
            ("project-management/epics/EPC-002/EPC-002.md", "# E\n"),
            (
                "project-management/epics/EPC-002/tasks/TSK-002-001.md",
                "# T\n",
            ),
            ("project-management/specs/SPC-001.md", "# S\n"),
            ("project-management/feedback/FB-1000.md", "# F\n"),
            ("project-management/feedback/INDEX.md", "# Feedback\n"),
        ],
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    for line in [
        "14 documents checked, 1 stop, ",
        "stops   project-management/tasks/notes.md:5: status \"ready\" is not allowed for a \
         guide.",
        "listed  project-management/tasks/notes.md: lies in project-management/tasks/, but a \
         guide belongs in docs/guides/.",
        // The word task makes no record.
        "listed  project-management/specs/claims.md: lies in project-management/specs/, but a \
         task belongs in project-management/tasks/.",
        "listed  Not labelled yet: 8 files\n",
        "4 of the documents are records of CodeFlow.",
    ] {
        assert!(out.stdout.contains(line), "{line}\n{}", out.stdout);
    }
    let out = ask(&root, "find", &["--type", "task"]);
    assert!(out.stdout.contains("TSK-002-001.md"), "{}", out.stdout);
    assert!(!out.stdout.contains("notes.md"), "{}", out.stdout);

    // `lore set` may change an ordinary document there.
    for (file, label) in [
        ("tasks/notes.md", "status=stable"),
        ("specs/claims.md", "status=blocked"),
    ] {
        let name = root.join("project-management").join(file);
        let out = lore([
            "set".as_ref(),
            name.as_os_str(),
            label.as_ref(),
            "--write".as_ref(),
        ]);
        assert_eq!(out.code, 0, "{file}{}{}", out.stdout, out.stderr);
    }
}

#[test]
fn a_type_that_says_something_else_than_the_folder_is_a_fault() {
    let record = "---\nid: TSK-012\ntype: guide\nstatus: todo\n---\n\n# T\n";
    let root = tree(
        "type-and-folder",
        "extends: codeflow\nenforce: block\nchecks: {orphans: off}\n",
        &[
            ("project-management/tasks/TSK-012.md", record),
            (
                "project-management/tasks/TSK-013.md",
                &record.replace("guide", "task"),
            ),
            (
                "docs/decisions/a.md",
                "---\ntype: research\ntitle: A\ndate: 2026-06-01\n---\n",
            ),
        ],
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(
        out.stdout,
        "3 documents checked, 2 stop, 0 listed\n\
         stops   docs/decisions/a.md:2: type \"research\" does not fit the folder, which gives \
         the type decision. Correct the type, or move the file. (rule from the set codeflow)\n\
         stops   project-management/tasks/TSK-012.md:3: type \"guide\" does not fit the folder, \
         which gives the type task. Correct the type, or move the file. (rule from the set \
         codeflow)\n\
         2 of the documents are records of CodeFlow. Only their links, their type and \
         private data were checked.\n"
    );
    // `lore set` does not write such a type either.
    write(
        &root,
        "docs/decisions/ADR-0001-b.md",
        decision("ADR-0001", "accepted", "null"),
    );
    let name = root.join("docs/decisions/ADR-0001-b.md");
    let out = lore(["set".as_ref(), name.as_os_str(), "type=research".as_ref()]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert!(
        out.stderr.contains("does not fit the folder"),
        "{}",
        out.stderr
    );
}

#[test]
fn one_successor_id_of_several_that_is_unknown_hides_nothing() {
    let old = decision("ADR-0001", "accepted", "[ADR-0002, ADR-0009, ADR-0003]").replacen(
        "\n---\n",
        "\ndue: 2026-07-01\n---\n",
        1,
    );
    let root = tree(
        "one-unknown-successor",
        "extends: codeflow\nlabels: {due: {form: date}}\n\
         types: {decision: {optional: [superseded_by, due]}}\n",
        &[
            ("docs/decisions/ADR-0001-a.md", &old),
            (
                "docs/decisions/ADR-0002-b.md",
                &decision("ADR-0002", "accepted", "null"),
            ),
            (
                "docs/decisions/ADR-0003-c.md",
                &decision("ADR-0003", "accepted", "null"),
            ),
            (
                "docs/decisions/ADR-0003-d.md",
                &decision("ADR-0003", "accepted", "null"),
            ),
        ],
    );
    let remark = "superseded_by ADR-0009 is the id of no decision, superseded_by ADR-0003 is \
                  the id of several documents";
    let out = ask(&root, "find", &["--type", "decision"]);
    let line = format!(
        " | replaced by docs/decisions/ADR-0002-b.md | {remark} | docs/decisions/ADR-0001-a.md\n"
    );
    assert!(out.stdout.contains(&line), "{}{}", out.stdout, out.stderr);
    assert!(!out.stdout.contains("not shown"), "{}", out.stdout);

    let out = ask(&root, "due", &[]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    for part in [
        "due 1 Jul 2026 (docs/decisions/ADR-0001-a.md)\n".to_string(),
        format!(
            ": replaced by docs/decisions/ADR-0002-b.md, but {remark}. Correct the id, or \
             remove this entry.\n"
        ),
    ] {
        assert!(out.stdout.contains(&part), "{part}\n{}", out.stdout);
    }
}

#[test]
fn only_a_successor_that_was_found_hides_the_old_document() {
    let with_date = |id: &str, by: &str| {
        decision(id, "accepted", by).replacen("\n---\n", "\ndue: 2026-07-01\n---\n", 1)
    };
    let root = tree(
        "unknown-successor",
        "extends: codeflow\nlabels: {due: {form: date}}\n\
         types: {decision: {optional: [superseded_by, due]}}\n",
        &[
            (
                "docs/decisions/ADR-0001-a.md",
                &with_date("ADR-0001", "ADR-0009"),
            ),
            (
                "docs/decisions/ADR-0002-b.md",
                &with_date("ADR-0002", "ADR-0004"),
            ),
            (
                "docs/decisions/ADR-0003-c.md",
                &with_date("ADR-0003", "ADR-0005"),
            ),
            (
                "docs/decisions/ADR-0004-d.md",
                &with_date("ADR-0004", "null"),
            ),
            (
                "docs/decisions/ADR-0005-e.md",
                &with_date("ADR-0005", "null"),
            ),
            (
                "docs/decisions/ADR-0005-f.md",
                &with_date("ADR-0005", "null"),
            ),
            (
                "docs/decisions/ADR-0006-g.md",
                &with_date("ADR-0006", "ADR-0006"),
            ),
        ],
    );
    let remarks = [
        ("a", "superseded_by ADR-0009 is the id of no decision"),
        ("c", "superseded_by ADR-0005 is the id of several documents"),
        ("g", "superseded_by ADR-0006 is the id of this document"),
    ];
    let out = ask(&root, "find", &["--type", "decision"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    for (name, remark) in remarks {
        let found = out
            .stdout
            .lines()
            .any(|line| line.contains(remark) && line.contains(&format!("-{name}.md")));
        assert!(found, "{remark}\n{}", out.stdout);
    }
    assert!(!out.stdout.contains("ADR-0002"), "{}", out.stdout);
    assert!(!out.stdout.contains("replaced by"), "{}", out.stdout);

    let out = ask(&root, "find", &["--type", "decision", "--format", "json"]);
    let json: Value = serde_json::from_str(&out.stdout).unwrap();
    let results = json["results"].as_array().unwrap();
    assert_eq!(results[0]["successor_not_found"], remarks[0].1);
    assert!(results[0].get("replaced_by").is_none());
    assert_eq!(json["left_out"]["replaced"], 1);

    // Their dates still count in `lore due`, which names what is wrong.
    let out = ask(&root, "due", &[]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    for (name, remark) in remarks {
        let day = format!("-{name}.md)");
        assert!(out.stdout.contains(&day), "{day}\n{}", out.stdout);
        assert!(out.stdout.contains(remark), "{remark}\n{}", out.stdout);
    }
    assert!(!out.stdout.contains("ADR-0002-b.md)"), "{}", out.stdout);
}

/// A decision as CodeFlow makes it, with no label `type`.
fn decision(id: &str, status: &str, by: &str) -> String {
    format!(
        "---\nid: {id}\ntitle: About {id}\ndate: 2026-06-01\nstatus: {status}\n\
         superseded_by: {by}\n---\n\n# {id}\n"
    )
}

#[test]
fn the_folder_gives_a_decision_its_type() {
    let root = tree(
        "by-folder",
        "extends: codeflow\nchecks: {orphans: off}\n",
        &[
            (
                "docs/decisions/ADR-0001-a.md",
                "---\nid: ADR-0001\ntitle: A\nstatus: stable\n---\n",
            ),
            (
                "docs/decisions/second.md",
                &decision("ADR-0002", "accepted", "null"),
            ),
            ("docs/decisions/template.md", "---\nid: <id>\n---\n"),
            ("docs/product.md", "# Product\n"),
            ("docs/notes.md", "# Notes\n"),
        ],
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.stdout,
        "4 documents checked, 0 stop, 2 would stop, 2 listed\n\
         would stop  docs/decisions/ADR-0001-a.md:1: date is missing. A decision needs: title, \
         date, id, status (enforce: list)\n\
         would stop  docs/decisions/ADR-0001-a.md:4: status \"stable\" is not allowed for a \
         decision. Allowed: proposed, accepted, superseded. (rule from the set codeflow) \
         (enforce: list)\n\
         listed  docs/decisions/second.md: a decision's name must begin with the id, such as \
         ADR-0007, and may go on with - and small letters, digits and hyphens. A part behind \
         the id must not be empty, and must not begin or end with a hyphen. Rename it with \
         lore move. (rule from the set codeflow)\n\
         listed  Not labelled yet: 1 file\n"
    );
    let out = ask(&root, "find", &["--type", "decision"]);
    assert!(out.stdout.contains("docs/decisions/second.md"));
    assert!(out.stdout.contains("docs/decisions/ADR-0001-a.md"));
}

#[test]
fn a_successor_is_found_by_its_id() {
    let settings = "extends: codeflow\nenforce: block\nchecks: {orphans: off}\n\
                    labels: {due: {form: date}}\n\
                    types: {decision: {optional: [superseded_by, due]}}\n";
    let old = decision("ADR-0001", "superseded", "ADR-0002")
        .replace("---\n\n", "due: 2026-07-01\n---\n\n");
    let new = "docs/decisions/ADR-0002-new.md";
    let guide = GUIDE
        .replace("last_reviewed: 2026-04-01\n", "")
        .replace("# A\n", "[old](../decisions/ADR-0001-old.md)\n");
    let root = tree(
        "by-id",
        settings,
        &[
            ("docs/decisions/ADR-0001-old.md", &old),
            (new, &decision("ADR-0002", "accepted", "null")),
            ("docs/guides/a.md", &guide),
        ],
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains(&format!(
            "listed  docs/decisions/ADR-0001-old.md: 1 link leads to this document, which is \
             replaced by {new}.\n"
        )),
        "{}",
        out.stdout
    );
    let out = ask(&root, "find", &["--type", "decision"]);
    assert!(!out.stdout.contains("ADR-0001"), "{}", out.stdout);
    let out = ask(&root, "find", &["--type", "decision", "--all"]);
    assert!(
        out.stdout.contains(&format!("replaced by {new}")),
        "{}",
        out.stdout
    );
    let out = ask(&root, "due", &[]);
    assert!(
        out.stdout.contains(&format!(
            "docs/decisions/ADR-0001-old.md is replaced; {new} counts."
        )),
        "{}",
        out.stdout
    );
}

#[test]
fn an_id_that_no_document_or_several_have_is_a_fault() {
    let root = tree(
        "ids",
        "extends: codeflow\nenforce: block\nchecks: {orphans: off}\n",
        &[
            (
                "docs/decisions/ADR-0001-a.md",
                &decision("ADR-0001", "superseded", "ADR-0009"),
            ),
            (
                "docs/decisions/ADR-0002-b.md",
                &decision("ADR-0002", "superseded", "ADR-0003"),
            ),
            (
                "docs/decisions/ADR-0003-c.md",
                &decision("ADR-0003", "accepted", "null"),
            ),
            (
                "docs/decisions/ADR-0003-d.md",
                &decision("ADR-0003", "accepted", "null"),
            ),
            (
                "docs/decisions/ADR-0004-e.md",
                &decision("ADR-0004", "superseded", "ADR-0005"),
            ),
            (
                "docs/decisions/ADR-0005-f.md",
                &decision("ADR-0005", "superseded", "ADR-0004"),
            ),
            // For a record CodeFlow looks after the ids.
            (
                "project-management/feedback/FB-001.md",
                &decision("FB-001", "superseded", "FB-009"),
            ),
        ],
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 1);
    for line in [
        "ADR-0001-a.md:6: superseded_by ADR-0009 is the id of no decision. Correct the id, or \
         remove the label.",
        "ADR-0002-b.md:6: superseded_by ADR-0003 is the id of docs/decisions/ADR-0003-c.md and \
         docs/decisions/ADR-0003-d.md. Give each document its own id.",
        "ADR-0004-e.md:6: superseded_by ADR-0005 leads back to this document. Remove the label \
         from the one that counts.",
        "ADR-0005-f.md:6: superseded_by ADR-0004 leads back",
    ] {
        let line = format!("stops   docs/decisions/{line}");
        assert!(out.stdout.contains(&line), "{line}\n{}", out.stdout);
    }
    assert!(out.stdout.starts_with("7 documents checked, 4 stop, "));

    // Whoever deletes the file ADR-0009 hears who still names it.
    let out = lore([
        "check".as_ref(),
        root.join("docs").as_os_str(),
        "--as-of=2026-06-30".as_ref(),
    ]);
    assert_eq!(out.code, 1);
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(["check", "--changed", "docs/decisions/ADR-0009-gone.md"])
        .current_dir(&root);
    let gone = common::run_lore(&mut cmd);
    let said = String::from_utf8_lossy(&gone.stdout).into_owned();
    assert!(said.contains("superseded_by ADR-0009"), "{said}");
    assert!(!said.contains("ADR-0002"), "{said}");
}

/// Decisions name each other by the id, so no link leads to most of them.
#[test]
fn a_decision_in_the_set_for_codeflow_needs_no_link_to_it() {
    let decided = decision("ADR-0001", "accepted", "null");
    let guide = "---\ntype: guide\ntitle: A\ndate: 2026-06-01\nstatus: stable\n---\n\n# A\n";
    let root = tree(
        "codeflow-links",
        "extends: codeflow\n",
        &[
            ("README.md", "# Project\n"),
            ("docs/decisions/ADR-0001-a.md", &decided),
            // The type counts and not the folder, whatever the file is called.
            ("docs/decisions/how-to-deploy.md", guide),
            ("docs/decisions/ADR-0002-b.md", guide),
            ("docs/guides/a.md", guide),
        ],
    );
    let out = check(&root, &[]);
    let no_link: Vec<&str> = (out.stdout.lines())
        .filter(|line| line.contains("no other document links to this one"))
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    let expected = [
        "docs/decisions/ADR-0002-b.md:",
        "docs/decisions/how-to-deploy.md:",
        "docs/guides/a.md:",
    ];
    assert_eq!(no_link, expected, "{}", out.stdout);
}

/// Only the decisions of CodeFlow need no link. A type of one's own that names
/// its successor by an id keeps its rule, also when it is called decision.
#[test]
fn a_type_of_ones_own_with_ids_needs_a_link_to_it() {
    let own = "{successor: {label: superseded_by, form: id}, optional: [id, superseded_by]}";
    let labels = "labels: {id: {form: text}, superseded_by: {form: text}}\n";
    let stop = "enforce: block\nchecks: {orphans: stop}\n";
    for (place, settings, name) in [
        (
            "own-links",
            format!("types: {{decision: {own}, note: {{}}}}\n{labels}{stop}"),
            "decision",
        ),
        (
            "own-links-codeflow",
            format!("extends: codeflow\ntypes: {{offer: {own}}}\n{stop}"),
            "offer",
        ),
    ] {
        let page = format!("---\ntype: {name}\ntitle: A\ndate: 2026-06-01\nid: A-1\n---\n\n# A\n");
        let root = tree(
            place,
            &settings,
            &[("README.md", "# Project\n"), ("offers/a.md", &page)],
        );
        let out = check(&root, &[]);
        let line = "stops   offers/a.md: no other document links to this one.";
        assert!(out.stdout.contains(line), "{}{}", out.stdout, out.stderr);
        assert_eq!(out.code, 1, "{}", out.stdout);
    }
}

#[test]
fn the_examples_of_the_set_answer_its_questions() {
    let set = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sets/codeflow");
    let root = scratch("layers-examples");
    common::copy_tree(&set.join("examples"), &root);
    write(&root, "lore.yaml", "extends: codeflow\n");
    let out = check(&root, &["--as-of", "2026-12-24"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert!(
        out.stdout.starts_with("14 documents checked, 0 stop, 0 "),
        "{}",
        out.stdout
    );
    let questions = std::fs::read_to_string(set.join("questions.yaml")).unwrap();
    let answers: Vec<Vec<&str>> = questions
        .split("  - id: ")
        .skip(1)
        .map(|question| {
            let answer = question.split("    wrong:").next().unwrap();
            let lines = answer.lines();
            lines
                .filter_map(|line| line.trim().strip_prefix("- document: "))
                .collect()
        })
        .collect();
    let asked: [&[&str]; 5] = [
        &["--type", "decision", "--where", "status=accepted"],
        &["--type", "decision", "--where", "id=ADR-0002"],
        &["--type", "task", "--where", "status=todo"],
        &["battery"],
        &["--type", "plan", "--where", "progress=active"],
    ];
    for (n, (question, answer)) in asked.iter().zip(&answers).enumerate() {
        let out = ask(
            &root,
            "find",
            &[question, &["--format", "json"][..]].concat(),
        );
        let found: Value = serde_json::from_str(&out.stdout).expect(&out.stderr);
        let mut found: Vec<&str> = found["results"]
            .as_array()
            .unwrap_or_else(|| panic!("{found}"))
            .iter()
            .filter(|doc| {
                // The fourth question is about the title alone.
                n != 3
                    || doc["title"]
                        .as_str()
                        .unwrap()
                        .to_lowercase()
                        .contains("batter")
            })
            .map(|doc| doc["path"].as_str().unwrap())
            .collect();
        let mut answer = answer.clone();
        found.sort_unstable();
        answer.sort_unstable();
        assert_eq!(found, answer, "question {}", n + 1);
    }
}

#[test]
fn codeflow_set_excludes_generated_docs_portal_and_keeps_privacy() {
    let root = tree(
        "codeflow-docs-portal",
        "extends: codeflow\nenforce: block\nchecks: {style: list}\n",
        &[
            ("README.md", "# Home\n\nSee [Guide](docs/guides/setup.md).\n"),
            (
                "docs/guides/setup.md",
                "---\ntype: guide\ntitle: Setup\ndate: 2026-12-20\nstatus: stable\n---\n\n# Setup\n\nText.\n",
            ),
            (
                "docs-portal/dist/markdown/guides/setup.md",
                "---\ntitle: Setup\n---\n\n## Generated copy without H1\n",
            ),
            (
                "docs-portal/.portal/generated/out.md",
                "---\ntitle: Out\n---\n\n## Generated portal scratch without H1\n",
            ),
        ],
    );
    let clean = common::check(&root, &["--style", "--as-of", "2026-12-28"]);
    assert_eq!(
        clean.stdout, "2 documents checked, 0 stop, 0 listed\n",
        "{}{}",
        clean.stdout, clean.stderr
    );
    assert_eq!(clean.code, 0);

    // Every one of the eight docs-portal folders left out of link/label/style
    // checks stays scanned by `lore privacy` and `lore check` for private data.
    let portal_leaks = [
        ("docs-portal/dist/leak.md", "dist@corp.test"),
        ("docs-portal/.astro/leak.md", "astro@corp.test"),
        ("docs-portal/.portal/generated/leak.md", "gen@corp.test"),
        (
            "docs-portal/.portal/browser-evidence/leak.md",
            "browser@corp.test",
        ),
        (
            "docs-portal/.portal/.workflow-lock-candidate-personal/leak.md",
            "lock@corp.test",
        ),
        ("docs-portal/src/content/docs/leak.md", "content@corp.test"),
        ("docs-portal/public/markdown/leak.md", "markdown@corp.test"),
        ("docs-portal/public/media/leak.md", "media@corp.test"),
    ];
    for (path, email) in portal_leaks {
        write(&root, path, &format!("## Generated\n\nContact {email}.\n"));
    }

    let priv_out = lore([
        "privacy".as_ref(),
        root.as_os_str(),
        "--format".as_ref(),
        "json".as_ref(),
    ]);
    assert_eq!(priv_out.code, 1, "{}{}", priv_out.stdout, priv_out.stderr);
    let priv_json: Value = serde_json::from_str(&priv_out.stdout).expect("privacy json");
    let leaked_paths: Vec<&str> = priv_json["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["code"] == "email-address")
        .map(|f| f["path"].as_str().expect("path"))
        .collect();
    for (path, _) in portal_leaks {
        assert!(
            leaked_paths.contains(&path),
            "{path} missing in {leaked_paths:?}"
        );
    }

    let checked_leaks = common::check(&root, &["--style", "--as-of", "2026-12-28"]);
    assert_eq!(checked_leaks.code, 1, "{}", checked_leaks.stdout);
    for (path, _) in portal_leaks {
        assert!(
            checked_leaks
                .stdout
                .contains(&format!("{path}:3: email (email-address).")),
            "{path} missing in {}",
            checked_leaks.stdout
        );
    }

    // Hand-written files under docs-portal/ and directly under docs-portal/.portal/
    // stay checked and privacy-scanned.
    write(
        &root,
        "docs-portal/README.md",
        "# Portal Notes\n\nContact alice@corp.test.\n",
    );
    write(
        &root,
        "docs-portal/.portal/notes.md",
        "# Unignored Portal File\n\nContact bob@corp.test.\n",
    );
    let portal_handwritten = common::check(&root, &["--style", "--as-of", "2026-12-28"]);
    assert_eq!(portal_handwritten.code, 1, "{}", portal_handwritten.stdout);
    assert!(
        portal_handwritten
            .stdout
            .contains("docs-portal/README.md:3: email (email-address)."),
        "{}",
        portal_handwritten.stdout
    );
    assert!(
        portal_handwritten
            .stdout
            .contains("docs-portal/.portal/notes.md:3: email (email-address)."),
        "{}",
        portal_handwritten.stdout
    );

    // True faults in source docs under docs/ still stop.
    write(
        &root,
        "docs/guides/setup.md",
        "---\ntype: guide\ntitle: Setup\ndate: 2026-12-20\nstatus: stable\n---\n\n# Setup\n\nSee [missing](gone.md).\n",
    );
    let broken = common::check(&root, &["--style", "--as-of", "2026-12-28"]);
    assert_eq!(broken.code, 1, "{}", broken.stdout);
    assert!(
        broken.stdout.contains("gone.md not found"),
        "{}",
        broken.stdout
    );
}

#[test]
fn check_39_supersedes_in_codeflow_takes_identifiers() {
    let root = tree(
        "codeflow-supersedes",
        "extends: codeflow\nenforce: block\n",
        &[
            (
                "docs/decisions/ADR-0066-old.md",
                "---\nid: ADR-0066\ntitle: Old decision\ndate: 2026-12-20\nstatus: superseded\nsuperseded_by: ADR-0075\n---\n\n# Old decision\n\n## Context\n\nA.\n\n## Decision\n\nB.\n\n## Consequences\n\nC.\n",
            ),
            (
                "docs/decisions/ADR-0075-new.md",
                "---\nid: ADR-0075\ntitle: New decision\ndate: 2026-12-24\nstatus: accepted\nsupersedes: [ADR-0066]\n---\n\n# New decision\n\n## Context\n\nA.\n\n## Decision\n\nB.\n\n## Consequences\n\nC.\n",
            ),
        ],
    );
    let out = common::check(&root, &["--as-of", "2026-12-24"]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.contains(", 0 stop, "), "{}", out.stdout);

    // An identifier with invalid characters is still rejected.
    write(
        &root,
        "docs/decisions/ADR-0076-bad.md",
        "---\nid: ADR-0076\ntitle: Bad id\ndate: 2026-12-24\nstatus: accepted\nsupersedes: [bad id!]\n---\n\n# Bad id\n\n## Context\n\nA.\n\n## Decision\n\nB.\n\n## Consequences\n\nC.\n",
    );
    let bad = common::check(&root, &["--as-of", "2026-12-24"]);
    assert_eq!(bad.code, 1, "{}", bad.stdout);
    assert!(
        bad.stdout.contains("supersedes \"bad id!\" is not an id."),
        "{}",
        bad.stdout
    );
}
