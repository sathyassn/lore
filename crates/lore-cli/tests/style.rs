//! The style check as `lore check` shows it. The numbers in the names are
//! those of the list of cases.

mod common;

use std::path::PathBuf;

use common::{check, codes, fixtures, scratch, write};

const TYPES: &str = "\
types:
  guide: {folder: guides}
  decision: {folder: decisions, sections: [Context, Decision, Consequences]}
";

/// A guide with each fault of style once.
const GUIDE: &str = "\
---
type: guide
title: Set up the station
date: 2026-06-01
---

# Set up

## Tools

A screwdriver.

#### Screws

```
two
```

# Afterwards
";

const DECISION: &str = "\
---
type: decision
title: Store readings in a database
date: 2026-06-01
---

# Store readings in a database

## DECISION

They go into a database.

## context

One file grew too large.
";

/// A collection whose settings begin with `checks`.
fn tree(name: &str, checks: &str) -> PathBuf {
    let root = scratch(name);
    write(&root, "lore.yaml", format!("{checks}{TYPES}"));
    write(&root, "guides/setup.md", GUIDE);
    write(&root, "decisions/store.md", DECISION);
    // It carries no labels, so only its links count.
    let readme = "## [a](guides/setup.md)\n\n#### [b](decisions/store.md)\n\n```\nc\n```\n";
    write(&root, "README.md", readme);
    root
}

/// The lines for `GUIDE` and `DECISION`, in the order of the report.
const FOUND: [&str; 6] = [
    "decisions/store.md: A decision needs the section Consequences.",
    "guides/setup.md:7: the first heading is not the title \"Set up the station\". Give both the \
     same words.",
    "guides/setup.md:13: the heading jumps from level 2 to level 4",
    "guides/setup.md:15: the code block names no language. Write one behind the opening signs; \
     text is one too.",
    "guides/setup.md:19: nothing stands below the heading \"Afterwards\". Write the section, or \
     remove the heading.",
    "guides/setup.md:19: another heading of level 1. Only the title has level 1.",
];

fn lines(first: &str, word: &str) -> String {
    let lines = FOUND.map(|line| format!("{word}{line}\n"));
    format!("{first}\n{}", lines.concat())
}

#[test]
fn check_36_each_fault_of_style_is_listed_on_one_line() {
    let out = check(&tree("check-36", "checks: {style: list}\n"), &[]);
    let wanted = lines("3 documents checked, 0 stop, 6 listed", "listed  ");
    assert_eq!(out.stdout, wanted);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

#[test]
fn check_36_the_word_stop_makes_them_stop() {
    let root = tree("check-36-stop", "checks: {style: stop}\n");
    let wanted = lines("3 documents checked, 6 stop, 0 listed", "stops   ");
    for extra in [&[][..], &["--style"]] {
        let out = check(&root, extra);
        assert_eq!((out.code, out.stdout.as_str()), (1, wanted.as_str()));
    }
}

#[test]
fn check_36_style_is_off_until_the_settings_or_the_option_ask_for_it() {
    for (name, checks) in [
        ("check-36-unset", ""),
        ("check-36-off", "checks: {style: off}\n"),
    ] {
        let root = tree(name, checks);
        let out = check(&root, &[]);
        assert_eq!(out.stdout, "3 documents checked, 0 stop, 0 listed\n");
        let out = check(&root, &["--style"]);
        let wanted = lines("3 documents checked, 0 stop, 6 listed", "listed  ");
        assert_eq!((out.code, out.stdout.as_str()), (0, wanted.as_str()));
    }
    let out = check(&tree("check-36-value", ""), &["--style=list"]);
    assert_eq!(out.code, 2);
}

#[test]
fn check_37_a_missing_section_is_listed() {
    let root = tree("check-37", "checks: {style: list}\n");
    let file = root.join("decisions/store.md");
    let out = check(&file, &[]);
    assert_eq!(
        out.stdout,
        format!(
            "1 document checked, 0 stop, 1 listed\nlisted  {}\n",
            FOUND[0]
        )
    );
    let whole = format!("{DECISION}\n## Consequences\n\nIt needs a backup.\n");
    write(&root, "decisions/store.md", whole);
    let out = check(&file, &[]);
    assert_eq!(out.stdout, "1 document checked, 0 stop, 0 listed\n");
}

#[test]
fn the_json_report_names_the_rule() {
    let root = tree("style-json", "");
    let out = check(&root, &["--style", "--format=json"]);
    let found = codes(&out.stdout);
    let found: Vec<&str> = found.iter().map(|(_, code)| code.as_str()).collect();
    assert_eq!(
        found,
        [
            "style/missing-section",
            "style/title-not-first",
            "style/heading-jump",
            "style/code-without-language",
            "style/empty-section",
            "style/second-title",
        ]
    );
    let report: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(report["summary"]["by_check"]["style"], 6);
}

#[test]
fn a_page_whose_labels_cannot_be_read_gets_no_hint_about_style() {
    let root = tree("style-broken-labels", "checks: {style: list}\n");
    write(
        &root,
        "guides/setup.md",
        "---\ntype: guide\ntitle: [\n---\n\n#### A\n",
    );
    let out = check(&root.join("guides/setup.md"), &[]);
    assert!(
        out.stdout.contains(", 1 stop, 0 listed\n"),
        "{}",
        out.stdout
    );
}

/// A type and a record of CodeFlow in a layer below, whose `checks` hold this.
fn tree_on_a_layer(name: &str, below: &str) -> PathBuf {
    let root = tree(name, "");
    let owned = "  task: {folder: project-management/tasks, by_folder: true, owner: CodeFlow}\n";
    write(
        &root,
        ".codeflow/lore.yaml",
        format!("checks: {{style: {below}}}\n{TYPES}{owned}"),
    );
    write(&root, "lore.yaml", "extends: .codeflow/lore.yaml\n");
    let record = "---\ntitle: Battery\n---\n\n#### Another heading\n\n```\na\n```\n";
    write(&root, "project-management/tasks/TSK-012.md", record);
    root
}

/// The lines about style, without the word in front.
fn listed(root: &std::path::Path, args: &[&str]) -> Vec<String> {
    let out = check(root, args);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let lines = out.stdout.lines();
    let lines = lines.filter_map(|line| line.strip_prefix("listed  "));
    lines.map(str::to_string).collect()
}

const FROM: &str = " (rule from .codeflow/lore.yaml)";

/// A record belongs to CodeFlow, which writes it and checks its form.
#[test]
fn g19_the_style_of_a_record_of_codeflow_is_not_judged() {
    let root = tree_on_a_layer("style-record", "list");
    let found = listed(&root, &[]);
    assert_eq!(found.len(), FOUND.len(), "{found:?}");
    assert!(found.iter().all(|line| !line.contains("TSK-012")));
    assert_eq!(listed(&root, &["--style"]), found);
}

#[test]
fn a_rule_of_style_names_the_layer_it_comes_from() {
    let root = tree_on_a_layer("style-layer", "list");
    let from_below = FOUND.map(|line| format!("{line}{FROM}"));
    assert_eq!(listed(&root, &[]), from_below);

    // Where the settings themselves or the call ask for the style, only the
    // sections of the type come from below.
    let only_sections = FOUND.map(|line| match line.contains("needs the section") {
        true => format!("{line}{FROM}"),
        false => line.to_string(),
    });
    let nearer = "extends: .codeflow/lore.yaml\nchecks: {style: list}\n";
    write(&root, "lore.yaml", nearer);
    assert_eq!(listed(&root, &[]), only_sections);
    let root = tree_on_a_layer("style-layer-off", "off");
    assert_eq!(listed(&root, &[]), [""; 0]);
    assert_eq!(listed(&root, &["--style"]), only_sections);
}

/// `lore init` writes the first text into a new collection.
#[test]
fn the_sets_say_which_call_checks_the_sections() {
    let sets = fixtures().join("../sets");
    for file in ["technical-project/lore.yaml", "README.md"] {
        let text = std::fs::read_to_string(sets.join(file)).unwrap();
        assert!(text.contains("lore check --style"), "{file}");
        assert!(!text.to_lowercase().contains("no command checks"), "{file}");
    }
}

/// The examples that people copy keep to the style that Lore checks.
#[test]
fn the_examples_of_the_three_sets_have_no_fault_of_style() {
    for set in ["personal-affairs", "personal-project", "technical-project"] {
        let folder = fixtures().join("../sets").join(set);
        let settings = folder.join("lore.yaml");
        let settings = format!("--config={}", settings.display());
        let out = check(
            &folder.join("examples"),
            &["--style", "--format=json", &settings],
        );
        let found = codes(&out.stdout);
        let style: Vec<_> = found
            .iter()
            .filter(|(_, code)| code.starts_with("style/"))
            .collect();
        assert!(style.is_empty(), "{set}: {style:?}");
    }
}
