//! Edge cases, each on a tree built in a scratch folder.

mod common;

use common::{check, codes, doc, note_reviewed, scratch, snapshot, write, CONFIG};

fn revealed(root: &std::path::Path) -> (i32, Vec<(String, String)>) {
    let out = check(root, &["--format", "json"]);
    assert!(out.stderr.is_empty(), "stderr: {}", out.stderr);
    (out.code, codes(&out.stdout))
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(p, c)| (p.to_string(), c.to_string()))
        .collect()
}

#[test]
fn empty_tree_is_clean() {
    let root = scratch("empty");
    write(&root, "lore.yaml", CONFIG);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout, "0 documents checked, 0 stop, 0 listed\n");
}

#[test]
fn tree_without_config_is_bad_input() {
    let root = scratch("no-config");
    write(&root, "README.md", doc("# Home\n"));
    let out = check(&root, &[]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("no lore.yaml in "), "{}", out.stderr);
    assert!(out.stdout.is_empty());
}

#[test]
fn missing_tree_is_bad_input() {
    let root = scratch("missing-tree").join("nope");
    let config = scratch("missing-tree-config").join("lore.yaml");
    write(config.parent().unwrap(), "lore.yaml", CONFIG);
    let out = check(&root, &["--config", config.to_str().unwrap()]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("cannot open tree"), "{}", out.stderr);
}

#[test]
fn malformed_configs_are_bad_input() {
    let cases = [
        ("not-yaml", "types: {doc: {}"),
        ("not-mapping", "[]"),
        ("no-types", "{}"),
        ("unknown-key", "types: {doc: {}}\ntypo: true\n"),
        ("bad-glob", "types: {doc: {}}\nexclude: ['[md']\n"),
        ("negative-age", "types: {doc: {max_age_days: -1}}\n"),
        ("age-without-number", "types: {doc: {max_age_days: }}\n"),
        ("dup-type", "types:\n  doc: {}\n  doc: {}\n"),
        ("required-not-list", "types: {doc: {required: owner}}\n"),
    ];
    for (name, config) in cases {
        let root = scratch(&format!("bad-config-{name}"));
        write(&root, "lore.yaml", config);
        write(&root, "README.md", doc("# Home\n"));
        let out = check(&root, &[]);
        assert_eq!(out.code, 2, "{name}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{name}");
        assert!(
            out.stderr.starts_with("lore: lore.yaml:"),
            "{name}: {}",
            out.stderr
        );
    }
    let root = scratch("bad-config-binary");
    write(&root, "lore.yaml", [0xff, 0xfe, 0x00]);
    assert_eq!(check(&root, &[]).code, 2);
}

#[test]
fn non_utf8_document_is_reported_and_the_rest_still_checked() {
    let root = scratch("non-utf8");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[bin](bin.md) [gone](gone.md)\n"),
    );
    let mut bytes = doc("# Latin-1 \n").into_bytes();
    bytes.extend_from_slice(&[0xe9, 0xff, b'\n']);
    write(&root, "bin.md", bytes);
    let (code, found) = revealed(&root);
    assert_eq!(code, 2);
    assert_eq!(
        found,
        pairs(&[
            ("README.md", "links/broken-link"),
            ("bin.md", "input/not-utf8")
        ])
    );
}

#[test]
fn empty_lists_and_mappings_are_missing_fields() {
    let root = scratch("empty-collections");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[empty](empty.md) [full](full.md)\n"),
    );
    write(
        &root,
        "empty.md",
        "---\ntype: doc\ntitle: Empty\ndate: 2026-06-01\nowner: []\nstatus: active\nsource: {}\nlast_reviewed: 2026-06-01\n---\n# Empty\n",
    );
    write(
        &root,
        "full.md",
        "---\ntype: doc\ntitle: Full\ndate: 2026-06-01\nowner: [docs-team]\nstatus: active\nsource: {repo: synthetic}\nlast_reviewed: 2026-06-01\n---\n# Full\n",
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    let lines: Vec<&str> = out.stdout.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "stops   empty.md:1: owner is missing. A doc needs: type, title, date, owner, status, source, last_reviewed",
            "stops   empty.md:1: source is missing. A doc needs: type, title, date, owner, status, source, last_reviewed",
            // Not missing, but the settings ask for a text and not for a list.
            "stops   full.md:5: owner needs one value.",
            "stops   full.md:7: source needs one value.",
        ],
        "{}",
        out.stdout
    );
}

#[test]
fn bom_and_crlf_documents_parse_cleanly() {
    let root = scratch("bom-crlf");
    write(&root, "lore.yaml", CONFIG);
    let text = "\u{feff}---\r\ntype: doc\r\ntitle: Home\r\ndate: 2026-06-01\r\nowner: docs-team\r\nstatus: active\r\nsource: synthetic\r\nlast_reviewed: 2026-06-01\r\n---\r\n\r\n# Home\r\n\r\n## Next step\r\n\r\n[other](other.md#part-two) [self](#next-step)\r\n";
    write(&root, "README.md", text);
    write(
        &root,
        "other.md",
        "\u{feff}---\r\ntype: doc\r\ntitle: Other\r\ndate: 2026-06-01\r\nowner: a\r\nstatus: active\r\nsource: b\r\nlast_reviewed: 2026-06-01\r\n---\r\n# Part two\r\n[missing](nowhere.md)\r\n",
    );
    let out = check(&root, &[]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    // Line numbers count from the first line of the file, BOM included.
    assert!(
        out.stdout
            .contains("stops   other.md:11: nowhere.md not found"),
        "{}",
        out.stdout
    );
    assert_eq!(out.stdout.lines().count(), 2, "{}", out.stdout);
}

#[cfg(unix)]
#[test]
fn symlink_loops_do_not_hang_and_break_links() {
    use std::os::unix::fs::symlink;
    let root = scratch("symlink-loops");
    write(&root, "lore.yaml", CONFIG);
    write(&root, "README.md", doc("# Home\n\n[loop](a.md) [deep](sub/loop/sub/loop/README.md) [via](sub/loop/README.md)\n"));
    std::fs::create_dir_all(root.join("sub")).unwrap();
    // A directory link back to its parent, and two file links to each other.
    symlink("..", root.join("sub/loop")).unwrap();
    symlink("b.md", root.join("a.md")).unwrap();
    symlink("a.md", root.join("b.md")).unwrap();
    let (code, found) = revealed(&root);
    assert_eq!(code, 1);
    // The walk does not follow links, so there is one document. Resolving
    // through `sub/loop` lands back on README.md, a self link.
    assert_eq!(found, pairs(&[("README.md", "links/broken-link")]));
}

#[cfg(unix)]
#[test]
fn escapes_are_reported_lexically_and_through_symlinks() {
    use std::os::unix::fs::symlink;
    let base = scratch("symlink-escapes");
    let root = base.join("tree");
    let outside = base.join("outside");
    write(&outside, "hidden.md", doc("# Outside\n"));
    // The tree is a repository of its own, so all else lies outside of it.
    write(&root, ".git/HEAD", "ref\n");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[up](../outside/hidden.md) [deep](docs/../../tree/README.md) [abs](/docs/inner.md) [link](ext/hidden.md) [ok](docs/../docs/inner.md)\n"),
    );
    write(
        &root,
        "docs/inner.md",
        doc("# Inner\n\n[root](../README.md) [far](../../../../etc/hosts)\n"),
    );
    symlink(&outside, root.join("ext")).unwrap();
    let (code, found) = revealed(&root);
    assert_eq!(code, 1);
    assert_eq!(
        found,
        pairs(&[
            ("README.md", "links/link-escapes-root"),
            ("README.md", "links/link-escapes-root"),
            ("README.md", "links/link-escapes-root"),
            ("docs/inner.md", "links/link-escapes-root"),
            ("ext", "links/symlink-leaves-collection"),
        ])
    );
}

#[test]
fn duplicate_headings_take_numbered_anchors() {
    let root = scratch("dup-anchors");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n## Setup\n\n## Setup\n\n## Setup\n\n[a](#setup) [b](#setup-1) [c](#setup-2) [d](#setup-3) [e](other.md#faq-1) [f](other.md#faq-2)\n"),
    );
    write(&root, "other.md", doc("# Other\n\n## FAQ\n\n## FAQ\n"));
    let out = check(&root, &[]);
    assert_eq!(out.code, 1);
    let lines: Vec<&str> = out.stdout.lines().skip(1).collect();
    assert_eq!(
        lines,
        vec![
            "stops   README.md:19: #setup-3 leads to no heading or name of this form. Write the \
             heading as it is.",
            "stops   README.md:19: other.md#faq-2 leads to no heading or name of this form. Write \
             the heading as it is.",
        ]
    );
}

#[test]
fn every_folder_on_the_way_of_a_link_must_exist() {
    let root = scratch("missing-folder");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[ok](docs/../guide.md)\n[no folder](gone/../guide.md)\n[a file](guide.md/../docs/a.md)\n[case](Docs/../guide.md)\n[a](docs/a.md)\n"),
    );
    write(&root, "guide.md", doc("# Guide\n"));
    write(
        &root,
        "docs/a.md",
        doc("# A\n\n[up](../docs/../guide.md)\n"),
    );
    let out = check(&root, &[]);
    let lines: Vec<&str> = out.stdout.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "stops   README.md:14: gone/../guide.md not found. Correct the address, or remove the \
             link.",
            "stops   README.md:15: guide.md/../docs/a.md not found. Correct the address, or \
             remove the link.",
            "stops   README.md:16: Docs/../guide.md not found. Correct the address, or remove the \
             link.",
        ],
        "{}",
        out.stdout
    );
}

#[test]
fn a_link_may_pass_through_a_folder_the_walk_skips() {
    let root = scratch("skipped-folder");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[ok](.git/../guide.md) [deep](.git/hooks/../../guide.md)\n[no](.git/gone/../../guide.md)\n[a file](.git/HEAD/../../guide.md)\n[case](.GIT/../guide.md)\n"),
    );
    write(&root, "guide.md", doc("# Guide\n"));
    write(&root, ".git/HEAD", "ref\n");
    std::fs::create_dir_all(root.join(".git/hooks")).unwrap();
    let out = check(&root, &[]);
    let lines: Vec<&str> = out.stdout.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "stops   README.md:14: .git/gone/../../guide.md not found. Correct the address, or \
             remove the link.",
            "stops   README.md:15: .git/HEAD/../../guide.md not found. Correct the address, or \
             remove the link.",
            "stops   README.md:16: .GIT/../guide.md not found. Correct the address, or remove \
             the link.",
        ],
        "{}",
        out.stdout
    );
}

#[test]
fn unused_reference_definitions_neither_link_nor_break() {
    let root = scratch("unused-definitions");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[used][u]\n\n[u]: used.md\n[x]: lonely.md\n[y]: missing.md\n"),
    );
    write(&root, "used.md", doc("# Used\n"));
    write(&root, "lonely.md", doc("# Lonely\n"));
    let (code, found) = revealed(&root);
    assert_eq!(code, 1);
    assert_eq!(found, pairs(&[("lonely.md", "orphans/orphan")]));
}

#[test]
fn letter_case_must_match_on_every_file_system() {
    let root = scratch("case");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[guide](Guide.md) [ok](guide.md)\n"),
    );
    write(&root, "guide.md", doc("# Guide\n"));
    let (code, found) = revealed(&root);
    assert_eq!(code, 1);
    assert_eq!(found, pairs(&[("README.md", "links/broken-link")]));
}

#[test]
fn huge_file_is_checked_and_a_cap_is_enforced() {
    let root = scratch("huge");
    write(&root, "lore.yaml", CONFIG);
    let mut body = String::from("# Home\n\n");
    let paragraph = "Lorem ipsum dolor sit amet, [a link](README.md#home) and `code` here.\n\n";
    while body.len() < 8 * 1024 * 1024 {
        body.push_str(paragraph);
    }
    body.push_str("[last](missing.md)\n");
    write(&root, "README.md", doc(&body));
    let started = std::time::Instant::now();
    let (code, found) = revealed(&root);
    assert_eq!(code, 1);
    assert_eq!(found, pairs(&[("README.md", "links/broken-link")]));
    assert!(
        started.elapsed().as_secs() < 30,
        "8 MiB took {:?}",
        started.elapsed()
    );

    let capped = scratch("huge-capped");
    write(
        &capped,
        "lore.yaml",
        format!("{CONFIG}max_file_bytes: 1024\n"),
    );
    write(&capped, "README.md", doc("# Home\n\n[big](big.md)\n"));
    write(&capped, "big.md", doc(&"x".repeat(2048)));
    let (code, found) = revealed(&capped);
    assert_eq!(code, 2);
    assert_eq!(found, pairs(&[("big.md", "input/file-too-large")]));
}

#[test]
fn boundary_ages_and_future_dates() {
    // max_age_days is 30 for a note: 30 days old is fresh, 31 is stale.
    let root = scratch("ages");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[a](notes/at-max.md) [b](notes/max-plus-one.md) [c](notes/today.md) [d](notes/tomorrow.md) [e](notes/far-future.md)\n"),
    );
    write(
        &root,
        "notes/at-max.md",
        note_reviewed("2026-05-31", "# At max\n"),
    );
    write(
        &root,
        "notes/max-plus-one.md",
        note_reviewed("2026-05-30", "# Max plus one\n"),
    );
    write(
        &root,
        "notes/today.md",
        note_reviewed("2026-06-30", "# Today\n"),
    );
    write(
        &root,
        "notes/tomorrow.md",
        note_reviewed("2026-07-01", "# Tomorrow\n"),
    );
    write(
        &root,
        "notes/far-future.md",
        note_reviewed("2099-01-01", "# Far\n"),
    );
    let out = check(&root, &["--format", "json"]);
    assert_eq!(out.code, 1);
    let report: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    let found: Vec<(String, String, i64)> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["path"].as_str().unwrap().to_string(),
                f["code"].as_str().unwrap().to_string(),
                f["age_days"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        found,
        vec![
            ("notes/far-future.md".into(), "future-date".into(), -26_483),
            ("notes/tomorrow.md".into(), "future-date".into(), -1),
            // A document that is due for a review is a hint, so it comes last.
            ("notes/max-plus-one.md".into(), "stale".into(), 31),
        ]
    );
}

#[test]
fn excluded_files_and_other_files_are_not_read() {
    let root = scratch("scope");
    write(
        &root,
        "lore.yaml",
        format!("{CONFIG}exclude: ['docs/private/**', 'other/**']\n"),
    );
    write(&root, "README.md", doc("# Home\n\n[docs](docs/a.md)\n"));
    write(&root, "docs/a.md", doc("# A\n"));
    // None of these is a document, so their problems are not findings.
    write(
        &root,
        "docs/private/broken.md",
        "no frontmatter [x](missing.md)\n",
    );
    write(&root, "other/loose.md", "no frontmatter\n");
    write(&root, "docs/data.bin", [0xff, 0xfe]);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.stdout, "2 documents checked, 0 stop, 0 listed\n");
}

#[test]
fn wikilinks_resolve_by_stem_path_and_extension() {
    let root = scratch("wikilinks");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[[guide]] [[guide#Setup]] [[guide|the guide]] [[a/topic]] [[b/topic.md]] [[diagram.png]] [[topic]] [[missing]] `[[in-code]]`\n"),
    );
    write(&root, "guide.md", doc("# Guide\n\n## Setup\n"));
    write(&root, "a/topic.md", doc("# A topic\n"));
    write(&root, "b/topic.md", doc("# B topic\n"));
    write(&root, "diagram.png", [0x89, b'P', b'N', b'G']);
    let (code, found) = revealed(&root);
    assert_eq!(code, 1);
    assert_eq!(
        found,
        pairs(&[
            ("README.md", "links/wikilink-ambiguous"),
            ("README.md", "links/wikilink-unresolved"),
            // A link leads to the picture, but no document shows it.
            ("diagram.png", "files/without-note"),
        ])
    );
}

#[test]
fn svg_image_naming_a_pdf_without_a_note_still_reports_without_note() {
    let root = scratch("svg-image-pdf-without-note");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n<svg><image href=\"scan.pdf\"/></svg>\n"),
    );
    write(&root, "scan.pdf", "%PDF-1.4\n");
    let (code, found) = revealed(&root);
    assert_eq!(code, 0);
    assert_eq!(found, pairs(&[("scan.pdf", "files/without-note")]));
}

#[test]
fn a_check_writes_nothing() {
    let root = scratch("read-only");
    write(&root, "lore.yaml", CONFIG);
    write(&root, "README.md", doc("# Home\n\n[gone](gone.md)\n"));
    write(&root, "lonely.md", "no frontmatter\n");
    let before = snapshot(&root);
    for format in ["text", "json"] {
        let out = check(&root, &["--format", format]);
        assert_eq!(out.code, 1);
    }
    assert_eq!(snapshot(&root), before);
}
