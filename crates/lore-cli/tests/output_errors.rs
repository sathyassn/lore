//! What a command does when its output does not arrive: a full disk is an
//! error, a reader that stops reading is not.
#![cfg(unix)]

mod common;

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::{doc, scratch, write, AS_OF, CONFIG};

/// A tree with one orphan and one private address, so `check`, `index` and
/// `privacy` all have findings.
fn tree_with_findings(name: &str) -> PathBuf {
    let root = scratch(name);
    write(&root, "lore.yaml", CONFIG);
    write(&root, "README.md", doc("# Home\n"));
    // Built from parts, so that this file holds no private address itself.
    let address = ["10", "0", "0", "1"].join(".");
    write(
        &root,
        "lonely.md",
        doc(&format!("# Lonely\n\nHost {address}\n")),
    );
    root
}

fn clean_tree(name: &str) -> PathBuf {
    let root = scratch(name);
    write(&root, "lore.yaml", CONFIG);
    write(&root, "README.md", doc("# Home\n"));
    root
}

fn args(command: &str, root: &Path, extra: &[&str]) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![command.into(), root.into()];
    if command != "privacy" {
        args.extend(["--as-of".into(), AS_OF.into()]);
    }
    args.extend(extra.iter().map(Into::into));
    args
}

/// Runs `lore` where a file can grow to `blocks` blocks and no further, which
/// is how a full disk looks to it.
fn limited(blocks: u32, args: &[OsString]) -> Command {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!(
            "trap '' XFSZ; ulimit -f {blocks}; exec \"$0\" \"$@\""
        ))
        .arg(env!("CARGO_BIN_EXE_lore"))
        .args(args);
    command
}

#[test]
fn a_report_that_cannot_be_written_exits_two() {
    let clean = clean_tree("output-full-clean");
    let findings = tree_with_findings("output-full-findings");
    let base = scratch("output-full-reports");
    let mut wrong = Vec::new();
    for (n, args) in [
        args("check", &clean, &[]),
        args("check", &clean, &["--format", "json"]),
        args("check", &findings, &[]),
        args("index", &clean, &["--format", "markdown"]),
        args("index", &clean, &["--format", "json"]),
        args("privacy", &clean, &[]),
        args("privacy", &findings, &["--format", "json"]),
        vec!["--help".into()],
        vec!["index".into(), "--help".into()],
        vec!["privacy".into(), "--help".into()],
        vec!["--version".into()],
    ]
    .into_iter()
    .enumerate()
    {
        let report = File::create(base.join(format!("report-{n}"))).unwrap();
        let mut cmd = limited(0, &args);
        cmd.stdin(Stdio::null())
            .stdout(report)
            .stderr(Stdio::piped());
        let out = common::wait_output(common::spawn_lore(&mut cmd), common::LORE_TIMEOUT);
        let error = String::from_utf8_lossy(&out.stderr).into_owned();
        if out.status.code() != Some(2)
            || !error.starts_with("lore: cannot write to standard output: ")
        {
            wrong.push(format!("{args:?}: {} {error}", out.status));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_report_that_is_cut_off_exits_two() {
    let root = clean_tree("output-cut-off");
    let many: String = (0..200).map(|n| format!("[x](gone-{n}.md)\n")).collect();
    write(&root, "README.md", doc(&many));
    let path = scratch("output-cut-off-report").join("report.json");
    let args = args("check", &root, &["--format", "json"]);
    let mut cmd = limited(1, &args);
    cmd.stdin(Stdio::null())
        .stdout(File::create(&path).unwrap())
        .stderr(Stdio::piped());
    let out = common::wait_output(common::spawn_lore(&mut cmd), common::LORE_TIMEOUT);
    assert!(
        fs::metadata(&path).unwrap().len() > 0,
        "nothing was cut off"
    );
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn findings_of_index_that_cannot_be_written_exit_two() {
    let root = tree_with_findings("output-full-stderr");
    let errors = scratch("output-full-stderr-file").join("errors");
    for args in [args("index", &root, &[]), vec!["bogus".into()]] {
        let mut cmd = limited(0, &args);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(File::create(&errors).unwrap());
        let out = common::wait_output(common::spawn_lore(&mut cmd), common::LORE_TIMEOUT);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn a_closed_pipe_keeps_the_exit_status_of_the_command() {
    let clean = clean_tree("output-pipe-clean");
    let findings = tree_with_findings("output-pipe-findings");
    let mut wrong = Vec::new();
    for (args, code) in [
        (args("check", &clean, &[]), 0),
        (args("check", &findings, &["--format", "json"]), 1),
        (args("index", &clean, &["--format", "markdown"]), 0),
        (args("privacy", &findings, &[]), 1),
        (vec!["--help".into()], 0),
        (vec!["--version".into()], 0),
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(Stdio::piped());
        let out = common::wait_output(common::spawn_lore(&mut cmd), common::LORE_TIMEOUT);
        if out.status.code() != Some(code) || !out.stderr.is_empty() {
            let error = String::from_utf8_lossy(&out.stderr);
            wrong.push(format!("{args:?}: {} {error}", out.status));
        }
    }
    // The findings of `lore index` go to standard error.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(args("index", &findings, &[]))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(writer);
    let index = common::wait_output(common::spawn_lore(&mut cmd), common::LORE_TIMEOUT).status;
    if index.code() != Some(0) {
        wrong.push(format!("index findings: {index}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
