//! The command-line contract: arguments, defaults and exit codes.

mod common;

use common::{check, doc, lore, scratch, write, CONFIG};
use lore_core::Date;

fn clean_tree(name: &str) -> std::path::PathBuf {
    let root = scratch(name);
    write(&root, "lore.yaml", CONFIG);
    write(&root, "README.md", doc("# Home\n"));
    root
}

#[test]
fn help_and_version_exit_zero() {
    for args in [&["--help"][..], &["help"][..], &["check", "--help"][..]] {
        let out = lore(args);
        assert_eq!(out.code, 0);
        assert!(
            out.stdout.starts_with("usage: lore check"),
            "{}",
            out.stdout
        );
    }
    let out = lore(["--version"]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.starts_with("lore "));
}

#[test]
fn bad_arguments_exit_two() {
    let root = clean_tree("cli-bad-args");
    let r = root.to_str().unwrap();
    for args in [
        vec![],
        vec!["lint"],
        vec!["check", r, "--bogus"],
        vec!["check", r, "--as-of"],
        vec!["check", r, "--as-of", "2026-02-30"],
        vec!["check", r, "--as-of", "2026-06-30T00:00:00Z"],
        vec!["check", r, "--as-of", "30/06/2026"],
        vec!["check", r, "--format", "yaml"],
        vec!["check", r, "second-path"],
        vec!["check", r, "--hide-paths=yes"],
        // The names of files are shown unless --hide-paths is given.
        vec!["check", r, "--reveal-paths"],
    ] {
        let out = lore(&args);
        assert_eq!(out.code, 2, "{args:?}: {}", out.stderr);
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(out.stderr.starts_with("lore: "), "{args:?}: {}", out.stderr);
    }
}

#[test]
fn exit_codes_follow_findings() {
    let root = clean_tree("cli-exit");
    assert_eq!(check(&root, &[]).code, 0);
    write(&root, "orphan.md", doc("# Orphan\n"));
    assert_eq!(check(&root, &[]).code, 1);
}

#[test]
fn inline_values_and_config_override() {
    let root = scratch("cli-config");
    write(&root, "README.md", doc("# Home\n"));
    let config_dir = scratch("cli-config-elsewhere");
    write(&config_dir, "custom.yaml", CONFIG);
    let config = config_dir.join("custom.yaml");
    let out = lore([
        "check".as_ref(),
        root.as_os_str(),
        "--as-of=2026-06-30".as_ref(),
        "--format=json".as_ref(),
        format!("--config={}", config.display()).as_ref(),
    ]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.contains("\"as_of\": \"2026-06-30\""));
}

#[test]
fn as_of_defaults_to_today_in_utc() {
    let root = clean_tree("cli-today");
    let before = Date::today_utc().to_string();
    let out = lore([
        "check".as_ref(),
        root.as_os_str(),
        "--format".as_ref(),
        "json".as_ref(),
    ]);
    let after = Date::today_utc().to_string();
    assert_eq!(out.code, 0, "{}", out.stderr);
    let report: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    let as_of = report["as_of"].as_str().unwrap();
    assert!(as_of == before || as_of == after, "{as_of}");
}

#[test]
fn path_defaults_to_the_current_folder() {
    let root = clean_tree("cli-cwd");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(["check", "--as-of", "2026-06-30"])
        .current_dir(&root);
    let out = common::run_lore(&mut cmd);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("1 document checked, "));
}

#[test]
fn help_comes_from_one_source_and_check_help_shows_only_check() {
    let top = lore(["--help"]);
    assert_eq!(top.code, 0);
    let check_help = lore(["check", "--help"]);
    assert_eq!(check_help.code, 0);
    assert!(
        check_help.stdout.starts_with("usage: lore check"),
        "{}",
        check_help.stdout
    );
    for other in [
        "lore index",
        "lore find",
        "lore due",
        "lore privacy",
        "lore set",
        "lore adopt",
        "lore new",
        "lore move",
        "lore put",
        "lore replace",
    ] {
        assert!(
            !check_help.stdout.contains(other),
            "check --help must not list {other}:\n{}",
            check_help.stdout
        );
    }
    // Every command's usage header lines appear verbatim in top-level --help.
    for cmd in [
        "check", "index", "find", "due", "privacy", "set", "init", "adopt", "new", "move", "put",
        "replace",
    ] {
        let sub = lore([cmd, "--help"]);
        assert_eq!(sub.code, 0, "{cmd}");
        let header = sub.stdout.split("\n\n").next().unwrap();
        for line in header.lines() {
            let sig = line
                .strip_prefix("usage: ")
                .or_else(|| line.strip_prefix("       "))
                .unwrap_or(line);
            assert!(
                top.stdout.contains(sig),
                "top --help missing `{sig}` from `{cmd} --help`:\n{}",
                top.stdout
            );
        }
    }
    assert!(
        top.stdout.contains("--or-missing") && top.stdout.contains("--as-of"),
        "{}",
        top.stdout
    );
}
