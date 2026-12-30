//! Paths that are not valid UTF-8: as arguments and as names in the tree.
//!
//! Some file systems (APFS, for one) refuse such names. A test that needs one
//! on disk says so on standard error and stops there; the argument checks run
//! everywhere.

#![cfg(unix)]

mod common;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use common::{doc, lore, scratch, write, AS_OF, CONFIG};

fn os(bytes: &[u8]) -> OsString {
    OsString::from_vec(bytes.to_vec())
}

fn joined(base: &Path, name: &[u8]) -> PathBuf {
    base.join(OsStr::from_bytes(name))
}

fn assert_bad_input(out: &common::Output, needle: &str) {
    assert_eq!(out.code, 2, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
    assert!(out.stderr.contains(needle), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
}

#[test]
fn non_utf8_path_arguments_are_bad_input_not_a_panic() {
    let base = scratch("non-utf8-args");
    write(&base, "lore.yaml", CONFIG);
    let config: OsString = base.join("lore.yaml").into();

    // A tree path that does not exist.
    let tree = joined(&base, b"tree-\xff");
    let out = lore([
        OsString::from("check"),
        tree.into(),
        "--as-of".into(),
        AS_OF.into(),
        "--config".into(),
        config.clone(),
    ]);
    assert_bad_input(&out, "cannot open tree");

    // A config path that does not exist, as a separate and an inline value.
    let missing_path = joined(&base, b"config-\xfe.json");
    let shown =
        lore_core::privacy::show_native_path(lore_core::report::Paths::Revealed, &missing_path);
    assert!(shown.ends_with("/config-\\xfe.json"), "{shown}");
    let expected = format!("lore: cannot read {shown}:");
    let missing: OsString = missing_path.clone().into();
    let out = lore([
        OsString::from("check"),
        base.clone().into(),
        "--config".into(),
        missing.clone(),
    ]);
    assert_bad_input(&out, &expected);
    let mut inline = OsString::from("--config=");
    inline.push(&missing);
    let out = lore([OsString::from("check"), base.clone().into(), inline]);
    assert_bad_input(&out, &expected);
    // When the folder lies inside HOME, only the home prefix becomes `~` and
    // the non-UTF-8 file name keeps its `\xfe` form.
    if let Some(parent) = base.parent() {
        let rel = missing_path.strip_prefix(parent).unwrap();
        let rel_shown =
            lore_core::report::TreePath::from_bytes(rel.as_os_str().as_encoded_bytes().to_vec());
        let home_expected = format!("lore: cannot read ~/{}:", rel_shown.display());
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_lore"))
            .args([
                OsString::from("check"),
                base.clone().into(),
                "--config".into(),
                missing.clone(),
            ])
            .env("HOME", parent)
            .output()
            .expect("run lore");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{stderr}");
        assert!(
            stderr.contains(&home_expected),
            "expected {home_expected} in {stderr}"
        );
    }

    // Values and flags that must be text are refused with the usage.
    for args in [
        vec![os(b"check"), os(b"--format"), os(b"js\xffon")],
        vec![os(b"check"), os(b"--format=js\xffon")],
        vec![os(b"check"), os(b"--as-of"), os(b"2026-\xff")],
        vec![os(b"check"), os(b"--\xffreveal")],
        vec![os(b"check"), os(b"--\xff=x")],
        vec![os(b"ch\xffeck")],
    ] {
        let out = lore(&args);
        assert_eq!(out.code, 2, "{args:?}: {}", out.stderr);
        assert!(!out.stderr.contains("panicked"), "{args:?}: {}", out.stderr);
        assert!(out.stderr.contains("usage: lore check"), "{}", out.stderr);
    }
}

#[test]
fn a_non_utf8_tree_and_config_path_are_checked() {
    let base = scratch("non-utf8-tree");
    let tree = joined(&base, b"tree-\xff");
    if let Err(e) = fs::create_dir_all(&tree) {
        eprintln!("skipped: this file system refuses non-UTF-8 names ({e})");
        return;
    }
    write(&tree, "README.md", doc("# Home\n"));
    let config = joined(&base, b"config-\xfe.json");
    fs::write(&config, CONFIG).expect("write config");
    let out = lore([
        OsString::from("check"),
        tree.clone().into(),
        "--as-of".into(),
        AS_OF.into(),
        "--config".into(),
        config.into(),
    ]);
    assert_eq!(out.code, 0, "stdout: {} stderr: {}", out.stdout, out.stderr);
    assert_eq!(out.stdout, "1 document checked, 0 stop, 0 listed\n");
}

#[test]
fn distinct_non_utf8_names_keep_distinct_identities() {
    let root = scratch("non-utf8-names");
    write(&root, "lore.yaml", CONFIG);
    write(&root, "README.md", doc("# Home\n"));
    // Both names display as `a\u{FFFD}.md` when decoded lossily.
    let good = joined(&root, b"a\xff.md");
    if let Err(e) = fs::write(&good, doc("# Good\n")) {
        eprintln!("skipped: this file system refuses non-UTF-8 names ({e})");
        return;
    }
    fs::write(joined(&root, b"a\xfe.md"), "no frontmatter\n").expect("write");

    // Each file is read from its own name: one has frontmatter, one has not,
    // and neither is reported unreadable.
    let out = common::check(&root, &["--format", "json"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    let found = common::codes(&out.stdout);
    // By path bytes, then line: a finding about the whole file has none and
    // comes before one at line 1.
    assert_eq!(
        found,
        [
            ("a\\xfe.md", "orphans/orphan"),
            ("a\\xfe.md", "frontmatter/missing-frontmatter"),
            ("a\\xff.md", "orphans/orphan"),
        ]
        .map(|(p, c)| (p.to_string(), c.to_string()))
    );

    // Hidden, the two names hash to different identities.
    let out = common::check(&root, &["--format", "json", "--hide-paths"]);
    let report: serde_json::Value = serde_json::from_str(&out.stdout).expect("json");
    let mut orphans: Vec<&str> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["code"] == "orphan")
        .map(|f| f["path"].as_str().expect("path"))
        .collect();
    orphans.dedup();
    assert_eq!(orphans.len(), 2, "{}", out.stdout);
    assert!(orphans.iter().all(|p| p.starts_with("path#")));
}
