//! AC-2: the end-to-end journey a maintainer follows, run through the real
//! binary on a synthetic tree.
//!
//! 1. Check a tree with one problem per check: exit 1, a text summary that
//!    counts each check, and a redacted `lore-report/v1` JSON report.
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

    // 1. Text summary.
    let text = check(&root, &[]);
    assert_eq!(text.code, 1, "{}{}", text.stdout, text.stderr);
    let mut lines = text.stdout.lines();
    assert_eq!(
        lines.next(),
        Some("lore check: 5 findings in 5 documents (as of 2026-06-30)")
    );
    assert_eq!(
        lines.next(),
        Some("input 0, frontmatter 1, provenance 1, freshness 1, links 1, orphans 1")
    );
    let finding_lines: Vec<&str> = lines.collect();
    assert_eq!(finding_lines.len(), 5);
    assert!(
        finding_lines.iter().all(|l| l.starts_with("path#")),
        "text output must redact paths by default: {finding_lines:?}"
    );
    assert!(
        !text.stdout.contains("guide.md"),
        "a raw path leaked: {}",
        text.stdout
    );

    // 1. JSON report.
    let first = check(&root, &["--format", "json"]);
    assert_eq!(first.code, 1);
    let report: serde_json::Value = serde_json::from_str(&first.stdout).expect("JSON report");
    assert_eq!(report["schema"], "lore-report/v1");
    assert_eq!(report["as_of"], "2026-06-30");
    assert_eq!(report["paths"], "redacted");
    assert_eq!(report["summary"]["documents"], 5);
    assert_eq!(report["summary"]["findings"], 5);
    for check_name in ["frontmatter", "provenance", "freshness", "links", "orphans"] {
        assert_eq!(report["summary"]["by_check"][check_name], 1, "{check_name}");
    }
    for finding in report["findings"].as_array().expect("findings") {
        let path = finding["path"].as_str().expect("path");
        assert!(path.starts_with("path#") && path.len() == 17, "{path}");
        if let Some(target) = finding.get("target") {
            assert!(target.as_str().expect("target").starts_with("path#"));
        }
    }

    // 2. Determinism.
    let second = check(&root, &["--format", "json"]);
    assert_eq!(first.stdout_bytes, second.stdout_bytes, "two runs differ");

    // 3. Read-only.
    assert_eq!(snapshot(&root), before, "lore check changed the tree");

    // 4. Fix, 5. recheck.
    copy_tree(&fixtures().join("journey/after"), &root);
    let fixed = check(&root, &[]);
    assert_eq!(fixed.code, 0, "{}", fixed.stdout);
    assert_eq!(
        fixed.stdout,
        "lore check: 0 findings in 5 documents (as of 2026-06-30)\n\
         input 0, frontmatter 0, provenance 0, freshness 0, links 0, orphans 0\n"
    );
    let clean = check(&root, &["--format", "json"]);
    assert_eq!(clean.code, 0);
    let report: serde_json::Value = serde_json::from_str(&clean.stdout).expect("JSON report");
    assert_eq!(report["findings"], serde_json::json!([]));
    assert_eq!(report["summary"]["findings"], 0);
}
