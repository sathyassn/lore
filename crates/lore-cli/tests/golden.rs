//! Golden fixtures for the five checks. Each check has a `fail` tree that
//! must produce exactly its findings and a `pass` tree, the same tree with
//! the findings fixed, that must be clean.
//!
//! The JSON report of every tree is compared byte for byte with
//! `fixtures/check/<check>/<fail|pass>.expected.json`. Set `LORE_BLESS=1` to
//! rewrite those files after an intended change, then review the diff.

mod common;

use std::fs;

use common::{check, codes, fixtures};

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(p, c)| (p.to_string(), c.to_string()))
        .collect()
}

fn golden(case: &str, expected_fail: &[(&str, &str)]) {
    for (variant, want_code) in [("fail", 1), ("pass", 0)] {
        let root = fixtures().join("check").join(case).join(variant);
        let json = check(&root, &["--format", "json"]);
        assert_eq!(
            json.code, want_code,
            "{case}/{variant}: {}{}",
            json.stdout, json.stderr
        );
        assert!(
            json.stderr.is_empty(),
            "{case}/{variant} stderr: {}",
            json.stderr
        );

        let golden = fixtures()
            .join("check")
            .join(case)
            .join(format!("{variant}.expected.json"));
        if std::env::var_os("LORE_BLESS").is_some() {
            fs::write(&golden, &json.stdout_bytes).expect("bless golden");
        }
        let expected =
            fs::read(&golden).unwrap_or_else(|_| panic!("missing golden {}", golden.display()));
        assert!(
            expected == json.stdout_bytes,
            "{case}/{variant} report differs from {}:\n{}",
            golden.display(),
            json.stdout
        );

        let want = if variant == "fail" {
            pairs(expected_fail)
        } else {
            Vec::new()
        };
        assert_eq!(codes(&json.stdout), want, "{case}/{variant}");

        // Hidden, the report names no document and has the same findings.
        let hidden = check(&root, &["--format", "json", "--hide-paths"]);
        assert!(!hidden.stdout.contains(".md"), "{}", hidden.stdout);
        assert_eq!(hidden.code, want_code);
        assert_eq!(codes(&hidden.stdout).len(), want.len());
    }
}

#[test]
fn frontmatter_golden() {
    golden(
        "frontmatter",
        &[
            ("a.md", "frontmatter/missing-frontmatter"),
            ("b.md", "frontmatter/malformed-frontmatter"),
            ("c.md", "frontmatter/duplicate-field"),
            ("d.md", "frontmatter/malformed-frontmatter"),
        ],
    );
}

#[test]
fn provenance_golden() {
    golden(
        "provenance",
        &[
            ("a.md", "labels/missing-label"),
            ("a.md", "labels/missing-label"),
            ("b.md", "labels/not-a-date"),
            ("c.md", "labels/not-a-date"),
            ("d.md", "labels/not-a-date"),
            ("e.md", "labels/missing-label"),
            ("e.md", "labels/missing-label"),
        ],
    );
}

#[test]
fn freshness_golden() {
    // notes/boundary.md is exactly max_age_days old and old-boundary.md
    // exactly 365 days old: both fresh. notes/archived.md is exempt.
    golden(
        "freshness",
        &[
            ("notes/future.md", "freshness/future-date"),
            ("notes/stale.md", "freshness/stale"),
            ("old.md", "freshness/stale"),
        ],
    );
}

#[test]
fn links_golden() {
    golden(
        "links",
        &[
            ("guide.md", "links/broken-anchor"),
            ("guide.md", "links/broken-anchor"),
            ("guide.md", "links/broken-link"),
            ("guide.md", "links/link-escapes-root"),
            ("guide.md", "links/wikilink-ambiguous"),
            ("guide.md", "links/wikilink-unresolved"),
            ("guide.md", "links/broken-link"),
        ],
    );
}

#[test]
fn orphans_golden() {
    // index.md is an entry point; drafts/ is excluded, so its link to
    // from-draft.md does not count; notes.txt is no document and not read.
    golden(
        "orphans",
        &[
            ("from-draft.md", "orphans/orphan"),
            ("from-text.md", "orphans/orphan"),
            ("lonely.md", "orphans/orphan"),
            ("selfish.md", "orphans/orphan"),
        ],
    );
}
