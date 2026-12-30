//! Ceiling test for false reports and sentinel check for true reports.
//!
//! Any increase in wrong reports on `lore/docs` or `fixtures/false-reports/clean`
//! turns this suite red. `fixtures/false-reports/true-faults` guards that no
//! repair drops a true report in any of Lore's eight checks.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use common::{fixtures, lore};

const AS_OF: &str = "2026-12-28";

fn check_json(dir: &Path) -> (i32, Value) {
    let out = lore([
        "check".as_ref(),
        dir.as_os_str(),
        "--style".as_ref(),
        "--as-of".as_ref(),
        AS_OF.as_ref(),
        "--format".as_ref(),
        "json".as_ref(),
    ]);
    let report: Value = serde_json::from_str(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "invalid json ({e}): stdout={} stderr={}",
            out.stdout, out.stderr
        )
    });
    (out.code, report)
}

fn by_check_counts(report: &Value) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for check in [
        "frontmatter",
        "labels",
        "links",
        "orphans",
        "freshness",
        "privacy",
        "files",
        "style",
    ] {
        counts.insert(check.to_string(), 0);
    }
    for finding in report["findings"].as_array().expect("findings array") {
        let check = finding["check"].as_str().expect("check string").to_string();
        *counts.entry(check).or_default() += 1;
    }
    counts
}

#[test]
fn false_reports_stay_at_or_below_ceiling_on_lore_docs_and_invented_clean() {
    let repo_docs = fixtures().join("../docs");
    let invented_clean = fixtures().join("false-reports/clean");

    for (label, dir) in [
        ("lore/docs", repo_docs.as_path()),
        ("fixtures/false-reports/clean", invented_clean.as_path()),
    ] {
        let (code, report) = check_json(dir);
        let findings = report["findings"].as_array().expect("findings");
        let counts = by_check_counts(&report);
        assert_eq!(
            code, 0,
            "{label} exited with {code}; findings: {findings:#?}"
        );
        assert_eq!(
            report["summary"]["not_read"].as_u64(),
            Some(0),
            "{label} had unreadable files: {}",
            report["not_read"]
        );
        assert_eq!(
            report["summary"]["not_labelled"].as_u64(),
            Some(0),
            "{label} had unlabelled files: {}",
            report["not_labelled"]
        );
        for (check, count) in &counts {
            assert_eq!(
                *count, 0,
                "{label} exceeded false-report ceiling (0) for check `{check}`: {findings:#?}"
            );
        }
    }
}

#[test]
fn true_report_sentinels_stay_caught_across_all_eight_checks() {
    let dir = fixtures().join("false-reports/true-faults");
    let (code, report) = check_json(&dir);
    assert_eq!(code, 1, "expected stopping faults in true-faults corpus");

    let mut actual: Vec<(String, String)> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| {
            (
                f["path"].as_str().unwrap().to_string(),
                format!(
                    "{}/{}",
                    f["check"].as_str().unwrap(),
                    f["code"].as_str().unwrap()
                ),
            )
        })
        .collect();
    actual.sort();

    let mut expected: Vec<(String, String)> = [
        ("docs/decisions/ADR-0001-old.md", "labels/status-still-open"),
        ("docs/decisions/ADR-0001-old.md", "links/links-to-replaced"),
        ("docs/decisions/ADR-0002-new.md", "style/missing-section"),
        (
            "docs/guides/bad-frontmatter.md",
            "frontmatter/duplicate-field",
        ),
        ("docs/guides/bad-labels.md", "labels/missing-label"),
        ("docs/guides/bad-labels.md", "labels/unknown-label"),
        ("docs/guides/broken.md", "freshness/stale"),
        ("docs/guides/broken.md", "links/broken-anchor"),
        ("docs/guides/broken.md", "links/broken-link"),
        ("docs/guides/broken.md", "style/code-without-language"),
        ("docs/guides/broken.md", "style/empty-section"),
        ("docs/guides/broken.md", "style/title-not-first"),
        ("docs/guides/code-cited-orphan.md", "orphans/orphan"),
        ("docs/guides/fenced-only-orphan.md", "orphans/orphan"),
        ("docs/guides/private-leaks.md", "privacy/cgnat-ip"),
        ("docs/guides/private-leaks.md", "privacy/cgnat-ip"),
        ("docs/guides/private-leaks.md", "privacy/email-address"),
        ("docs/guides/private-leaks.md", "privacy/linux-home-path"),
        ("docs/guides/private-leaks.md", "privacy/rfc1918-ip"),
        ("docs/guides/private-leaks.md", "privacy/rfc1918-ip"),
        ("docs/guides/private-leaks.md", "privacy/rfc1918-ip"),
        ("docs/guides/private-leaks.md", "privacy/rfc1918-ip"),
        ("docs/guides/private-leaks.md", "privacy/rfc1918-ip"),
        ("docs/guides/private-leaks.md", "privacy/tailscale-host"),
        ("docs/guides/truly-orphan.md", "orphans/orphan"),
        ("docs/guides/unfiled.pdf", "files/without-note"),
    ]
    .into_iter()
    .map(|(p, c)| (p.to_string(), c.to_string()))
    .collect();
    expected.sort();

    assert_eq!(actual, expected);

    // Confirm prose link, table row without successor, and table row with only
    // plain-text successor id (`ADR-0002`) were all counted (3 links).
    let replaced = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["code"] == "links-to-replaced")
        .expect("links-to-replaced finding");
    assert_eq!(replaced["matches"].as_u64(), Some(3), "{replaced}");

    // Confirm code-cited orphan stays reported and names where it is mentioned.
    let code_orphan = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "docs/guides/code-cited-orphan.md" && f["code"] == "orphan")
        .expect("code-cited-orphan finding");
    assert!(
        code_orphan["message"]
            .as_str()
            .unwrap()
            .contains("(mentioned in code in README.md)"),
        "{code_orphan}"
    );
}

#[cfg(unix)]
#[test]
fn count_false_reports_script_enforces_guards_and_match_counts() {
    use std::fs;
    use std::process::Command;

    let repo = fixtures().join("..");
    let script = repo.join("scripts/count-false-reports.sh");
    let lore_bin = env!("CARGO_BIN_EXE_lore");
    let scratch = common::scratch("false-reports-script");

    // 1. Unknown argument with spaces/control characters is shell-quoted via printf %q.
    let bad_flag = "--bad arg\nline";
    let mut cmd = Command::new(&script);
    cmd.arg(bad_flag);
    let bad_arg = common::run_lore(&mut cmd);
    assert_eq!(bad_arg.status.code(), Some(2));
    let bad_err = String::from_utf8_lossy(&bad_arg.stderr);
    assert!(
        bad_err.contains("unknown argument: $'--bad arg\\nline'"),
        "expected quoted error, got: {bad_err}"
    );

    // 2. --emit-true-list refuses to overwrite an existing file (O_EXCL).
    let existing = scratch.join("existing.tsv");
    fs::write(&existing, "sentinel\n").unwrap();
    let mut cmd = Command::new(&script);
    cmd.args(["--lore", lore_bin, "--codeflow", "", "--emit-true-list"])
        .arg(&existing);
    let overwrite = common::run_lore(&mut cmd);
    assert_eq!(
        overwrite.status.code(),
        Some(2),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&overwrite.stdout),
        String::from_utf8_lossy(&overwrite.stderr)
    );
    assert!(
        String::from_utf8_lossy(&overwrite.stderr).contains("refusing to overwrite existing file"),
        "{}",
        String::from_utf8_lossy(&overwrite.stderr)
    );
    assert_eq!(fs::read_to_string(&existing).unwrap(), "sentinel\n");

    // 3. Missing --true-list file fails with exit 2 (never silently passes).
    let missing = scratch.join("does-not-exist.tsv");
    let mut cmd = Command::new(&script);
    cmd.args(["--lore", lore_bin, "--codeflow", "", "--true-list"])
        .arg(&missing);
    let no_list = common::run_lore(&mut cmd);
    assert_eq!(
        no_list.status.code(),
        Some(2),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&no_list.stdout),
        String::from_utf8_lossy(&no_list.stderr)
    );
    assert!(
        String::from_utf8_lossy(&no_list.stderr).contains("baseline true-report list not found"),
        "{}",
        String::from_utf8_lossy(&no_list.stderr)
    );

    // 4. Dropped `matches` count on a finding fails the proof check (exit 1).
    let higher_matches = scratch.join("higher-matches.tsv");
    fs::write(
        &higher_matches,
        "suite\tpath\tline\tcode\tcount\tmatches\n\
         invented-true\tdocs/decisions/ADR-0001-old.md\t-\tlinks/links-to-replaced\t1\t4\n",
    )
    .unwrap();
    let mut cmd = Command::new(&script);
    cmd.args(["--lore", lore_bin, "--codeflow", "", "--true-list"])
        .arg(&higher_matches);
    let drop_matches = common::run_lore(&mut cmd);
    assert_eq!(
        drop_matches.status.code(),
        Some(1),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&drop_matches.stdout),
        String::from_utf8_lossy(&drop_matches.stderr)
    );
    let drop_out = String::from_utf8_lossy(&drop_matches.stdout);
    assert!(
        drop_out.contains("MISSING TRUE [invented-true] docs/decisions/ADR-0001-old.md (links/links-to-replaced): reports baseline=1 now=1, matches baseline=4 now=3"),
        "{drop_out}"
    );

    // 5. Empty baseline TSV fails with exit 2 (never silently passes 0/0).
    let empty_tsv = scratch.join("empty.tsv");
    fs::write(&empty_tsv, "").unwrap();
    let mut cmd = Command::new(&script);
    cmd.args(["--lore", lore_bin, "--codeflow", "", "--true-list"])
        .arg(&empty_tsv);
    let empty_run = common::run_lore(&mut cmd);
    assert_eq!(
        empty_run.status.code(),
        Some(2),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&empty_run.stdout),
        String::from_utf8_lossy(&empty_run.stderr)
    );

    // 6. Header-only baseline TSV fails with exit 2 (never silently passes 0/0).
    let header_only = scratch.join("header-only.tsv");
    fs::write(&header_only, "suite\tpath\tline\tcode\tcount\tmatches\n").unwrap();
    let mut cmd = Command::new(&script);
    cmd.args(["--lore", lore_bin, "--codeflow", "", "--true-list"])
        .arg(&header_only);
    let header_run = common::run_lore(&mut cmd);
    assert_eq!(
        header_run.status.code(),
        Some(2),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&header_run.stdout),
        String::from_utf8_lossy(&header_run.stderr)
    );

    // 7. The real committed baseline TSV passes with every report and match preserved.
    let real_tsv = repo.join("docs/reports/2026-12-28-baseline-true-reports.tsv");
    let mut cmd = Command::new(&script);
    cmd.args(["--lore", lore_bin, "--codeflow", "", "--true-list"])
        .arg(&real_tsv);
    let real_run = common::run_lore(&mut cmd);
    assert_eq!(
        real_run.status.code(),
        Some(0),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&real_run.stdout),
        String::from_utf8_lossy(&real_run.stderr)
    );
    let real_out = String::from_utf8_lossy(&real_run.stdout);
    assert!(
        real_out.contains("29/29 reports preserved (0 missing)")
            && real_out.contains("31/31 matches preserved (0 missing)"),
        "{real_out}"
    );
}
