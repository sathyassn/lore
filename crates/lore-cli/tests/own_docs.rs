//! Lore keeps its own documents: `docs/` of this repository is a collection
//! without a fault, and every document in it has its labels.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{copy_tree, lore, scratch, write};

fn docs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")
}

/// The lines that stop `lore check` in a copy of the documents, in which the
/// file `name` has the text that `change` makes of it. The copy lies as deep as
/// the original, so that its links to other folders hold.
fn stops_with(test: &str, name: &str, change: impl Fn(&str) -> String) -> Vec<String> {
    let place = name.replace(['/', '.'], "-");
    let root = scratch(&format!("own-docs-{test}-{place}"));
    for folder in ["docs", "sets"] {
        fs::create_dir(root.join(folder)).unwrap();
        copy_tree(&docs().join("..").join(folder), &root.join(folder));
    }
    let text = fs::read_to_string(docs().join(name)).unwrap();
    let new = change(&text);
    assert_ne!(new, text, "{name}");
    write(&root, &format!("docs/{name}"), new);
    let out = lore([Path::new("check"), &root.join("docs")]);
    let stops = out.stdout.lines().filter(|line| line.starts_with("stops "));
    let stops: Vec<String> = stops.map(str::to_string).collect();
    assert_eq!(out.code, i32::from(!stops.is_empty()), "{}", out.stderr);
    stops
}

#[test]
fn a_decision_of_lore_that_loses_a_section_stops() {
    let name = "decisions/ADR-0004-rustix-for-open-folders-and-exchanging-files.md";
    let stops = stops_with("section", name, |text| {
        text.replace("## Consequences\n", "")
    });
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert!(stops[0].contains("Consequences"), "{stops:?}");
}

/// The address block that a page explains is allowed, and no other address.
#[test]
fn a_private_address_in_the_documents_of_lore_stops() {
    let real = format!("100.{}.7.9", 101);
    let line = format!("\nThe server is {real}.\n");
    for name in ["capabilities.md", "decisions/template.md"] {
        let stops = stops_with("private", name, |text| format!("{text}{line}"));
        assert_eq!(stops.len(), 1, "{stops:?}");
        let start = format!("stops   {name}:");
        assert!(stops[0].starts_with(&start), "{stops:?}");
        assert!(stops[0].contains("network (cgnat-ip)"), "{stops:?}");
    }
}

#[test]
fn a_broken_link_in_the_template_of_lore_stops() {
    let name = "decisions/template.md";
    let stops = stops_with("link", name, |text| format!("{text}\n[gone](gone.md)\n"));
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert!(stops[0].contains("gone.md not found"), "{stops:?}");
}

/// Today counts, so that a review of today is not in the future.
#[test]
fn the_documents_of_lore_pass_lore_check() {
    let out = lore([Path::new("check"), &docs()]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.contains(", 0 stop, "), "{}", out.stdout);
    // With `enforce: list` a fault would end with 0 too.
    assert!(!out.stdout.contains("would stop"), "{}", out.stdout);
    assert!(!out.stdout.contains("Not labelled yet"), "{}", out.stdout);
}
