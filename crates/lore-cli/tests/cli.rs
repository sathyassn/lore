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

#[test]
fn usage_lists_all_parsed_options_across_commands() {
    let top = lore(["--help"]);
    assert_eq!(top.code, 0);
    assert!(top.stdout.contains("--version"), "{}", top.stdout);

    let check_help = lore(["check", "--help"]);
    assert_eq!(check_help.code, 0);
    let fix_line = check_help
        .stdout
        .lines()
        .find(|line| line.contains("--fix") && line.contains("--accept"))
        .expect("check --fix usage line");
    assert!(fix_line.contains("--as-of"), "{fix_line}");

    let index_help = lore(["index", "--help"]);
    assert_eq!(index_help.code, 0);
    assert!(
        index_help.stdout.contains("--reveal-paths"),
        "{}",
        index_help.stdout
    );

    let find_help = lore(["find", "--help"]);
    assert_eq!(find_help.code, 0);
    let find_header = find_help.stdout.split("\n\n").next().unwrap();
    assert!(
        find_header.contains("--LABEL-before") && find_header.contains("--LABEL-after"),
        "{find_header}"
    );

    let init_help = lore(["init", "--help"]);
    assert_eq!(init_help.code, 0);
    let moved_line = init_help
        .stdout
        .lines()
        .find(|line| line.contains("--moved") && line.contains("lore init"))
        .expect("init --moved usage line");
    assert!(
        moved_line.contains("--set NAME") && moved_line.contains("--preview FILE"),
        "{moved_line}"
    );

    let put_help = lore(["put", "--help"]);
    assert_eq!(put_help.code, 0);
    let put_header = put_help.stdout.split("\n\n").next().unwrap();
    assert!(put_header.contains("FILE.md"), "{put_header}");

    let set_help = lore(["set", "--help"]);
    assert_eq!(set_help.code, 0);
    let set_header = set_help.stdout.split("\n\n").next().unwrap();
    assert!(set_header.contains("[LABEL=VALUE]..."), "{set_header}");
}

#[test]
fn refusals_state_cause_and_next_command() {
    let root = clean_tree("cli-refusals");
    let file = root.join("README.md");
    let cfg = root.join("lore.yaml");
    let out_dir = scratch("cli-refusals-out");
    let md_out = out_dir.join("index.md");
    let json_out = out_dir.join("manifest.json");
    let other_json = out_dir.join("other.json");
    write(&out_dir, "plain.txt", "hello");
    let plain = out_dir.join("plain.txt");

    let r = root.to_str().unwrap();
    let f = file.to_str().unwrap();
    let c = cfg.to_str().unwrap();
    let m = md_out.to_str().unwrap();
    let j = json_out.to_str().unwrap();
    let o = other_json.to_str().unwrap();
    let p = plain.to_str().unwrap();

    for (args, expected) in [
        (
            vec!["init", f, "--set", "personal-affairs"],
            "Pass a folder path to lore init.",
        ),
        (vec!["privacy", f], "Pass a folder path to lore privacy."),
        (vec!["check", f, "--config", c], "Pass a folder path."),
        (
            vec!["index", f, "--config", c, "--check"],
            "Pass a folder path.",
        ),
        (
            vec!["index", r, "--check", "--format", "json"],
            "Pass --output PATH or --manifest FILE, or leave out --format.",
        ),
        (
            vec!["index", r, "--check", "--output", m, "--format", "json"],
            "Use --format markdown, or give a .json path with --output.",
        ),
        (
            vec!["index", r, "--check", "--output", j, "--format", "markdown"],
            "Use --format json, or give a .md path with --output.",
        ),
        (
            vec!["index", r, "--check", "--output", j, "--manifest", o],
            "Use a Markdown or folder --output, or leave out --manifest.",
        ),
        (
            vec!["index", r, "--check", "--output", p],
            "Give a .md or .json file with --format, or another folder with --output.",
        ),
    ] {
        let out = lore(&args);
        assert_eq!((out.code, out.stdout.as_str()), (2, ""), "{args:?}");
        assert!(
            out.stderr.contains(expected),
            "{args:?}: expected `{expected}` in:\n{}",
            out.stderr
        );
    }
}
