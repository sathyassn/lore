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
    write(&base, "lore.json", CONFIG);
    let config: OsString = base.join("lore.json").into();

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
    let missing: OsString = joined(&base, b"config-\xfe.json").into();
    let out = lore([
        OsString::from("check"),
        base.clone().into(),
        "--config".into(),
        missing.clone(),
    ]);
    assert_bad_input(&out, "cannot read config");
    let mut inline = OsString::from("--config=");
    inline.push(&missing);
    let out = lore([OsString::from("check"), base.clone().into(), inline]);
    assert_bad_input(&out, "cannot read config");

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
    assert!(out
        .stdout
        .starts_with("lore check: 0 findings in 1 document"));
}
