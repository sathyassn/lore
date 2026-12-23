//! A config or an output that is not a regular file is an input error. Reading
//! a named pipe would wait for a writer that may never come.
#![cfg(unix)]

mod common;

use std::io::Read;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{doc, scratch, write, CONFIG};

fn tree(name: &str) -> PathBuf {
    let root = scratch(name);
    write(&root, "lore.json", CONFIG);
    write(&root, "README.md", doc("# Home\n"));
    root
}

fn make_pipe(path: &Path) {
    let made = Command::new("mkfifo").arg(path).status().unwrap();
    assert!(made.success());
}

/// The exit status and error text, or `None` if the command still waits after
/// ten seconds.
fn run(args: &[&str]) -> Option<(Option<i32>, String)> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_lore"))
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut error = String::new();
            child.stderr.unwrap().read_to_string(&mut error).unwrap();
            return Some((status.code(), error));
        }
        if started.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            child.wait().unwrap();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_config_that_is_not_a_regular_file_is_refused() {
    let root = tree("special-config");
    let base = scratch("special-config-files");
    let piped = tree("special-config-default");
    std::fs::remove_file(piped.join("lore.json")).unwrap();
    make_pipe(&piped.join("lore.json"));
    make_pipe(&base.join("pipe.json"));
    symlink(base.join("pipe.json"), base.join("link.json")).unwrap();

    let tree = root.to_str().unwrap();
    let mut wrong = Vec::new();
    for command in ["check", "index", "privacy"] {
        let pipe = base.join("pipe.json");
        let link = base.join("link.json");
        for args in [
            vec![command, tree, "--config", pipe.to_str().unwrap()],
            vec![command, tree, "--config", link.to_str().unwrap()],
            vec![command, tree, "--config", base.to_str().unwrap()],
            vec![command, piped.to_str().unwrap()],
        ] {
            match run(&args) {
                Some((Some(2), error)) if error.contains("is not a regular file") => {}
                other => wrong.push(format!("{args:?}: {other:?}")),
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_config_behind_a_symbolic_link_is_still_read() {
    let root = tree("special-config-link");
    let base = scratch("special-config-link-files");
    symlink(root.join("lore.json"), base.join("link.json")).unwrap();
    let link = base.join("link.json");
    let link = link.to_str().unwrap();
    for command in ["index", "privacy"] {
        let out = run(&[command, root.to_str().unwrap(), "--config", link]);
        // `index` finds the fixed date too old on a later day; it read the config.
        let (code, error) = out.expect("the command ends");
        assert!(matches!(code, Some(0 | 1)), "{command}: {error}");
    }
}

#[test]
fn a_drift_check_of_a_special_file_is_refused() {
    let root = tree("special-drift");
    let base = scratch("special-drift-files");
    make_pipe(&base.join("index.md"));
    make_pipe(&base.join("only.json"));
    let tree = root.to_str().unwrap();
    let only = base.join("only.json");
    let mut wrong = Vec::new();
    for output in [
        ["--output", base.to_str().unwrap()],
        ["--manifest", only.to_str().unwrap()],
    ] {
        let mut args = vec!["index", tree, "--as-of", common::AS_OF, "--check"];
        args.extend(output);
        match run(&args) {
            Some((Some(2), error)) if error.contains("is not a regular file") => {}
            other => wrong.push(format!("{args:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn an_output_of_the_wrong_kind_is_refused_before_the_findings() {
    let root = tree("special-with-findings");
    write(&root, "lonely.md", doc("# Lonely\n"));
    let base = scratch("special-with-findings-files");
    std::fs::create_dir_all(base.join("folder/index.md")).unwrap();
    std::fs::create_dir(base.join("folder.json")).unwrap();
    std::fs::create_dir(base.join("pipe")).unwrap();
    make_pipe(&base.join("pipe/manifest.json"));
    let tree = root.to_str().unwrap();
    let mut wrong = Vec::new();
    for (option, name) in [
        ("--output", "folder"),
        ("--manifest", "folder.json"),
        ("--output", "pipe"),
    ] {
        let target = base.join(name);
        for check in [&["--check"][..], &[]] {
            let mut args = vec!["index", tree, "--as-of", common::AS_OF];
            args.extend([option, target.to_str().unwrap()]);
            args.extend(check);
            match run(&args) {
                Some((Some(2), error)) if error.contains("is not a regular file") => {}
                other => wrong.push(format!("{args:?}: {other:?}")),
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(!base.join("pipe/index.md").exists());
}

#[test]
fn a_special_file_given_as_the_output_is_refused_before_the_findings() {
    let clean = tree("special-given-clean");
    let findings = tree("special-given-findings");
    write(&findings, "lonely.md", doc("# Lonely\n"));
    let base = scratch("special-given-files");
    for name in ["pipe", "pipe.md", "pipe.json"] {
        make_pipe(&base.join(name));
    }
    let base = base.to_str().unwrap();
    let pipe = &format!("{base}/pipe");
    let slash = &format!("{base}/pipe/");
    let mut wrong = Vec::new();
    for root in [&clean, &findings] {
        for output in [
            vec!["--output", pipe],
            vec!["--output", pipe, "--format", "markdown"],
            vec!["--output", pipe, "--format", "json"],
            vec!["--output", slash],
            vec!["--output", &format!("{base}/pipe.md")],
            vec!["--output", &format!("{base}/pipe.json")],
            vec!["--output", "/dev/null"],
            vec!["--manifest", pipe],
            vec!["--manifest", slash],
        ] {
            for check in [&["--check"][..], &[]] {
                let mut args = vec!["index", root.to_str().unwrap(), "--as-of", common::AS_OF];
                args.extend(&output);
                args.extend(check);
                match run(&args) {
                    Some((Some(2), error)) if error.contains("is not a regular file") => {}
                    other => wrong.push(format!("{args:?}: {other:?}")),
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(std::fs::read_dir(base).unwrap().count(), 3);
}
