//! Edge cases, each on a tree built in a scratch folder.

mod common;

use common::{check, codes, doc, doc_reviewed, scratch, snapshot, write, CONFIG};

fn revealed(root: &std::path::Path) -> (i32, Vec<(String, String)>) {
    let out = check(root, &["--format", "json", "--reveal-paths"]);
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
    write(&root, "lore.json", CONFIG);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out
        .stdout
        .starts_with("lore check: 0 findings in 0 documents"));
}

#[test]
fn tree_without_config_is_bad_input() {
    let root = scratch("no-config");
    write(&root, "README.md", doc("# Home\n"));
    let out = check(&root, &[]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("cannot read config"), "{}", out.stderr);
    assert!(out.stdout.is_empty());
}

#[test]
fn missing_tree_is_bad_input() {
    let root = scratch("missing-tree").join("nope");
    let config = scratch("missing-tree-config").join("lore.json");
    write(config.parent().unwrap(), "lore.json", CONFIG);
    let out = check(&root, &["--config", config.to_str().unwrap()]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("cannot open tree"), "{}", out.stderr);
}

#[test]
fn malformed_configs_are_bad_input() {
    let cases = [
        ("not-json", "{ types: [] "),
        ("not-object", "[]"),
        ("no-types", "{}"),
        ("unknown-key", r#"{"types": [], "typo": true}"#),
        (
            "bad-glob",
            r#"{"types": [{"name": "d", "include": ["[md"], "max_age_days": 1}]}"#,
        ),
        (
            "negative-age",
            r#"{"types": [{"name": "d", "include": ["*.md"], "max_age_days": -1}]}"#,
        ),
        (
            "missing-age",
            r#"{"types": [{"name": "d", "include": ["*.md"]}]}"#,
        ),
        (
            "dup-type",
            r#"{"types": [{"name": "d", "include": ["*.md"], "max_age_days": 1}, {"name": "d", "include": ["*.md"], "max_age_days": 1}]}"#,
        ),
        ("required-not-list", r#"{"types": [], "required": "owner"}"#),
    ];
    for (name, config) in cases {
        let root = scratch(&format!("bad-config-{name}"));
        write(&root, "lore.json", config);
        write(&root, "README.md", doc("# Home\n"));
        let out = check(&root, &[]);
        assert_eq!(out.code, 2, "{name}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{name}");
        assert!(
            out.stderr.starts_with("lore: config"),
            "{name}: {}",
            out.stderr
        );
    }
    let root = scratch("bad-config-binary");
    write(&root, "lore.json", [0xff, 0xfe, 0x00]);
    assert_eq!(check(&root, &[]).code, 2);
}

#[test]
fn non_utf8_document_is_reported_and_the_rest_still_checked() {
    let root = scratch("non-utf8");
    write(&root, "lore.json", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[bin](bin.md) [gone](gone.md)\n"),
    );
    let mut bytes = doc("# Latin-1 \n").into_bytes();
    bytes.extend_from_slice(&[0xe9, 0xff, b'\n']);
    write(&root, "bin.md", bytes);
    let (code, found) = revealed(&root);
    assert_eq!(code, 1);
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
    write(&root, "lore.json", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[empty](empty.md) [full](full.md)\n"),
    );
    write(
        &root,
        "empty.md",
        "---\nowner: []\nstatus: active\nsource: {}\nlast_reviewed: 2026-06-01\n---\n# Empty\n",
    );
    write(
        &root,
        "full.md",
        "---\nowner: [docs-team]\nstatus: active\nsource: {repo: synthetic}\nlast_reviewed: 2026-06-01\n---\n# Full\n",
    );
    let out = check(&root, &["--reveal-paths"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    let lines: Vec<&str> = out.stdout.lines().skip(2).collect();
    assert_eq!(
        lines,
        [
            "empty.md provenance/missing-field field=owner",
            "empty.md provenance/missing-field field=source",
        ],
        "{}",
        out.stdout
    );
}

#[test]
fn bom_and_crlf_documents_parse_cleanly() {
    let root = scratch("bom-crlf");
    write(&root, "lore.json", CONFIG);
    let text = "\u{feff}---\r\nowner: docs-team\r\nstatus: active\r\nsource: synthetic\r\nlast_reviewed: 2026-06-01\r\n---\r\n\r\n# Home\r\n\r\n## Next step\r\n\r\n[other](other.md#part-two) [self](#next-step)\r\n";
    write(&root, "README.md", text);
    write(
        &root,
        "other.md",
        "\u{feff}---\r\nowner: a\r\nstatus: active\r\nsource: b\r\nlast_reviewed: 2026-06-01\r\n---\r\n# Part two\r\n[missing](nowhere.md)\r\n",
    );
    let out = check(&root, &["--reveal-paths"]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    // Line numbers count from the first line of the file, BOM included.
    assert!(
        out.stdout
            .contains("other.md:8 links/broken-link target=nowhere.md"),
        "{}",
        out.stdout
    );
    assert_eq!(out.stdout.lines().count(), 3, "{}", out.stdout);
}

#[cfg(unix)]
#[test]
fn symlink_loops_do_not_hang_and_break_links() {
    use std::os::unix::fs::symlink;
    let root = scratch("symlink-loops");
    write(&root, "lore.json", CONFIG);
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
    write(&root, "lore.json", CONFIG);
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
        ])
    );
}

#[test]
fn duplicate_headings_take_numbered_anchors() {
    let root = scratch("dup-anchors");
    write(&root, "lore.json", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n## Setup\n\n## Setup\n\n## Setup\n\n[a](#setup) [b](#setup-1) [c](#setup-2) [d](#setup-3) [e](other.md#faq-1) [f](other.md#faq-2)\n"),
    );
    write(&root, "other.md", doc("# Other\n\n## FAQ\n\n## FAQ\n"));
    let out = check(&root, &["--reveal-paths"]);
    assert_eq!(out.code, 1);
    let lines: Vec<&str> = out.stdout.lines().skip(2).collect();
    assert_eq!(
        lines,
        vec![
            "README.md:16 links/broken-anchor target=#setup-3",
            "README.md:16 links/broken-anchor target=other.md#faq-2",
        ]
    );
}

#[test]
fn every_folder_on_the_way_of_a_link_must_exist() {
    let root = scratch("missing-folder");
    write(&root, "lore.json", CONFIG);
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
    let out = check(&root, &["--reveal-paths"]);
    let lines: Vec<&str> = out.stdout.lines().skip(2).collect();
    assert_eq!(
        lines,
        [
            "README.md:11 links/broken-link target=gone/../guide.md",
            "README.md:12 links/broken-link target=guide.md/../docs/a.md",
            "README.md:13 links/broken-link target=Docs/../guide.md",
        ],
        "{}",
        out.stdout
    );
}

#[test]
fn a_link_may_pass_through_a_folder_the_walk_skips() {
    let root = scratch("skipped-folder");
    write(&root, "lore.json", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[ok](.git/../guide.md) [deep](.git/hooks/../../guide.md)\n[no](.git/gone/../../guide.md)\n[a file](.git/HEAD/../../guide.md)\n[case](.GIT/../guide.md)\n"),
    );
    write(&root, "guide.md", doc("# Guide\n"));
    write(&root, ".git/HEAD", "ref\n");
    std::fs::create_dir_all(root.join(".git/hooks")).unwrap();
    let out = check(&root, &["--reveal-paths"]);
    let lines: Vec<&str> = out.stdout.lines().skip(2).collect();
    assert_eq!(
        lines,
        [
            "README.md:11 links/broken-link target=.git/gone/../../guide.md",
            "README.md:12 links/broken-link target=.git/HEAD/../../guide.md",
            "README.md:13 links/broken-link target=.GIT/../guide.md",
        ],
        "{}",
        out.stdout
    );
}

#[test]
fn unused_reference_definitions_neither_link_nor_break() {
    let root = scratch("unused-definitions");
    write(&root, "lore.json", CONFIG);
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
    write(&root, "lore.json", CONFIG);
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
    write(&root, "lore.json", CONFIG);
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
        "lore.json",
        r#"{"types": [{"name": "doc", "include": ["**/*.md"], "max_age_days": 365}], "max_file_bytes": 1024}"#,
    );
    write(&capped, "README.md", doc("# Home\n\n[big](big.md)\n"));
    write(&capped, "big.md", doc(&"x".repeat(2048)));
    let (code, found) = revealed(&capped);
    assert_eq!(code, 1);
    assert_eq!(found, pairs(&[("big.md", "input/file-too-large")]));
}

#[test]
fn boundary_ages_and_future_dates() {
    // max_age_days is 30 for notes/: 30 days old is fresh, 31 is stale.
    let root = scratch("ages");
    write(&root, "lore.json", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[a](notes/at-max.md) [b](notes/max-plus-one.md) [c](notes/today.md) [d](notes/tomorrow.md) [e](notes/far-future.md)\n"),
    );
    write(
        &root,
        "notes/at-max.md",
        doc_reviewed("2026-05-31", "# At max\n"),
    );
    write(
        &root,
        "notes/max-plus-one.md",
        doc_reviewed("2026-05-30", "# Max plus one\n"),
    );
    write(
        &root,
        "notes/today.md",
        doc_reviewed("2026-06-30", "# Today\n"),
    );
    write(
        &root,
        "notes/tomorrow.md",
        doc_reviewed("2026-07-01", "# Tomorrow\n"),
    );
    write(
        &root,
        "notes/far-future.md",
        doc_reviewed("2099-01-01", "# Far\n"),
    );
    let out = check(&root, &["--format", "json", "--reveal-paths"]);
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
            ("notes/max-plus-one.md".into(), "stale".into(), 31),
            ("notes/tomorrow.md".into(), "future-date".into(), -1),
        ]
    );
}

#[test]
fn excluded_and_out_of_scope_files_are_not_read() {
    let root = scratch("scope");
    write(
        &root,
        "lore.json",
        r#"{"types": [{"name": "doc", "include": ["docs/**/*.md", "README.md"], "max_age_days": 365}], "exclude": ["docs/private/**"]}"#,
    );
    write(&root, "README.md", doc("# Home\n\n[docs](docs/a.md)\n"));
    write(&root, "docs/a.md", doc("# A\n"));
    // Neither of these is in scope, so their problems are not findings.
    write(
        &root,
        "docs/private/broken.md",
        "no frontmatter [x](missing.md)\n",
    );
    write(&root, "other/loose.md", "no frontmatter\n");
    write(&root, "docs/data.bin", [0xff, 0xfe]);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert!(out
        .stdout
        .starts_with("lore check: 0 findings in 2 documents"));
}

#[test]
fn wikilinks_resolve_by_stem_path_and_extension() {
    let root = scratch("wikilinks");
    write(&root, "lore.json", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\n[[guide]] [[guide#Setup]] [[guide|the guide]] [[a/topic]] [[b/topic.md]] [[diagram.png]] [[topic]] [[missing]] `[[in-code]]`\n"),
    );
    write(&root, "guide.md", doc("# Guide\n"));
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
        ])
    );
}

#[test]
fn a_check_writes_nothing() {
    let root = scratch("read-only");
    write(&root, "lore.json", CONFIG);
    write(&root, "README.md", doc("# Home\n\n[gone](gone.md)\n"));
    write(&root, "lonely.md", "no frontmatter\n");
    let before = snapshot(&root);
    for format in ["text", "json"] {
        let out = check(&root, &["--format", format]);
        assert_eq!(out.code, 1);
    }
    assert_eq!(snapshot(&root), before);
}
