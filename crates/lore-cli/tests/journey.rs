//! AC-2: the end-to-end journey a maintainer follows, run through the real
//! binary on a synthetic tree.
//!
//! 1. Check a tree with one problem per check: exit 1, one line of text for
//!    each problem, and a `lore-report/v2` JSON report that counts each check.
//!    With `--hide-paths` neither names a file.
//! 2. Run the JSON check again: the bytes are identical.
//! 3. Confirm the runs changed nothing in the tree.
//! 4. Fix the documents (copy in `fixtures/journey/after`).
//! 5. Check again: exit 0 and a clean report.

mod common;

use common::{check, copy_tree, fixtures, scratch, snapshot};

#[test]
fn check_fix_recheck_journey() {
    let root = scratch("journey");
    copy_tree(&fixtures().join("journey/before"), &root);
    let before = snapshot(&root);

    // 1. Text.
    let text = check(&root, &[]);
    assert_eq!(text.code, 1, "{}{}", text.stdout, text.stderr);
    let mut lines = text.stdout.lines();
    assert_eq!(lines.next(), Some("5 documents checked, 4 stop, 1 listed"));
    let starts: Vec<&str> = lines
        .map(|line| line.split_once(": ").expect("a place").0)
        .collect();
    assert_eq!(
        starts,
        [
            "stops   guide.md:1",
            "stops   guide.md:12",
            "stops   old-plan.md",
            "stops   setup.md:1",
            "listed  notes/today.md:8",
        ]
    );

    // 1. JSON report.
    let first = check(&root, &["--format", "json"]);
    assert_eq!(first.code, 1);
    let report: serde_json::Value = serde_json::from_str(&first.stdout).expect("JSON report");
    assert_eq!(report["schema"], "lore-report/v2");
    assert_eq!(report["as_of"], "2026-06-30");
    assert_eq!(report["paths"], "shown");
    assert_eq!(report["summary"]["documents"], 5);
    assert_eq!(report["summary"]["stop"], 4);
    assert_eq!(report["summary"]["listed"], 1);
    for check_name in ["frontmatter", "labels", "freshness", "links", "orphans"] {
        assert_eq!(report["summary"]["by_check"][check_name], 1, "{check_name}");
    }

    // 1. Without names.
    let hidden = check(&root, &["--hide-paths"]);
    assert_eq!(hidden.code, 1);
    for line in hidden.stdout.lines().skip(1) {
        assert!(line[8..].starts_with("path#"), "{line}");
        assert!(!line.contains(".md"), "a name leaked: {line}");
    }
    let hidden = check(&root, &["--format", "json", "--hide-paths"]);
    let report: serde_json::Value = serde_json::from_str(&hidden.stdout).expect("JSON report");
    assert_eq!(report["paths"], "hidden");
    for finding in report["findings"].as_array().expect("findings") {
        let path = finding["path"].as_str().expect("path");
        assert!(path.starts_with("path#") && path.len() == 17, "{path}");
        if let Some(target) = finding.get("target") {
            assert!(target.as_str().expect("target").starts_with("path#"));
        }
    }
    assert!(!hidden.stdout.contains(".md"), "{}", hidden.stdout);

    // 2. Determinism.
    let second = check(&root, &["--format", "json"]);
    assert_eq!(first.stdout_bytes, second.stdout_bytes, "two runs differ");

    // 3. Read-only.
    assert_eq!(snapshot(&root), before, "lore check changed the tree");

    // 4. Fix, 5. recheck.
    copy_tree(&fixtures().join("journey/after"), &root);
    let fixed = check(&root, &[]);
    assert_eq!(fixed.code, 0, "{}", fixed.stdout);
    assert_eq!(fixed.stdout, "5 documents checked, 0 stop, 0 listed\n");
    let clean = check(&root, &["--format", "json"]);
    assert_eq!(clean.code, 0);
    let report: serde_json::Value = serde_json::from_str(&clean.stdout).expect("JSON report");
    assert_eq!(report["findings"], serde_json::json!([]));
    assert_eq!(report["summary"]["stop"], 0);
    assert_eq!(report["summary"]["listed"], 0);
}
