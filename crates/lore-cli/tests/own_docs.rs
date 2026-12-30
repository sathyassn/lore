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

/// TSK-015 AC-2: adding a document with the right type into Lore's own `docs/`
/// passes `lore check` and is listed by `lore find` among all documents of
/// that type.
#[test]
fn an_added_document_with_the_right_type_is_found_among_its_type() {
    let root = scratch("own-docs-find-journey");
    for folder in ["docs", "sets"] {
        fs::create_dir(root.join(folder)).unwrap();
        copy_tree(&docs().join("..").join(folder), &root.join(folder));
    }
    let added = "references/path-rules.md";
    write(
        &root,
        &format!("docs/{added}"),
        "---\n\
         type: reference\n\
         title: Path rules for collections\n\
         date: 2026-12-28\n\
         status: stable\n\
         ---\n\n\
         # Path rules for collections\n\n\
         Synthetic reference document added to verify `lore find` on Lore's own docs.\n",
    );

    let copy_docs = root.join("docs");
    let checked = lore([Path::new("check"), &copy_docs]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    assert!(checked.stdout.contains(", 0 stop, "), "{}", checked.stdout);
    assert!(!checked.stdout.contains("would stop"), "{}", checked.stdout);
    assert!(
        !checked.stdout.contains("Not labelled yet"),
        "{}",
        checked.stdout
    );

    let text_out = lore([
        "find".as_ref(),
        "--folder".as_ref(),
        copy_docs.as_os_str(),
        "--type".as_ref(),
        "reference".as_ref(),
        "--limit".as_ref(),
        "1000".as_ref(),
    ]);
    assert_eq!(text_out.code, 0, "{}{}", text_out.stdout, text_out.stderr);
    assert!(text_out.stderr.is_empty(), "{}", text_out.stderr);
    assert!(text_out.stdout.contains(added), "{}", text_out.stdout);
    assert!(
        text_out.stdout.contains("cases/every-command.md"),
        "{}",
        text_out.stdout
    );

    let json_out = lore([
        "find".as_ref(),
        "--folder".as_ref(),
        copy_docs.as_os_str(),
        "--type".as_ref(),
        "reference".as_ref(),
        "--limit".as_ref(),
        "1000".as_ref(),
        "--format".as_ref(),
        "json".as_ref(),
    ]);
    assert_eq!(json_out.code, 0, "{}{}", json_out.stdout, json_out.stderr);
    assert!(json_out.stderr.is_empty(), "{}", json_out.stderr);
    let report: serde_json::Value = serde_json::from_str(&json_out.stdout).expect("valid json");
    let paths: Vec<&str> = report["results"]
        .as_array()
        .expect("results array")
        .iter()
        .map(|entry| entry["path"].as_str().expect("path"))
        .collect();
    assert!(paths.contains(&added), "{paths:?}");
    assert!(paths.contains(&"cases/every-command.md"), "{paths:?}");
    assert!(paths.contains(&"cases/check.md"), "{paths:?}");
    assert!(
        report["matched"].as_u64().unwrap_or(0) >= paths.len() as u64,
        "{report}"
    );

    // Existing decisions and reports in `docs/` are also found by type.
    for (doc_type, expected) in [
        (
            "decision",
            "decisions/ADR-0003-rust-workspace-and-parser-dependencies.md",
        ),
        ("report", "reports/2026-12-28-false-reports.md"),
    ] {
        let out = lore([
            "find".as_ref(),
            "--folder".as_ref(),
            copy_docs.as_os_str(),
            "--type".as_ref(),
            doc_type.as_ref(),
            "--limit".as_ref(),
            "1000".as_ref(),
            "--format".as_ref(),
            "json".as_ref(),
        ]);
        assert_eq!(out.code, 0, "{doc_type}: {}{}", out.stdout, out.stderr);
        let found: serde_json::Value = serde_json::from_str(&out.stdout).expect("valid json");
        let found_paths: Vec<&str> = found["results"]
            .as_array()
            .expect("results array")
            .iter()
            .map(|entry| entry["path"].as_str().expect("path"))
            .collect();
        assert!(
            found_paths.contains(&expected),
            "{doc_type}: {found_paths:?}"
        );
    }
}

#[test]
fn own_docs_exempts_rfc_cgnat_block_and_stops_bare_or_narrower_subnet() {
    // Lore's own docs/ names `100.64.0.0/10` in capabilities.md with no
    // allow_private_ips override in docs/lore.yaml.
    let clean = lore([Path::new("check"), &docs()]);
    assert_eq!(clean.code, 0, "{}{}", clean.stdout, clean.stderr);

    // Bare `100.64.0.0` and a narrower block `100.64.0.0/24` still stop.
    for (label, addr) in [
        ("bare-cgnat", "100.64.0.0"),
        ("narrow-cgnat", "100.64.0.0/24"),
    ] {
        let stops = stops_with(label, "capabilities.md", |text| {
            format!("{text}\nHost {addr}.\n")
        });
        assert_eq!(stops.len(), 1, "{label}: {stops:?}");
        assert!(
            stops[0].contains("network (cgnat-ip)"),
            "{label}: {stops:?}"
        );
    }
}
