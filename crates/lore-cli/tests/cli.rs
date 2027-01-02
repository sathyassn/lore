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
    assert!(
        put_help
            .stdout
            .contains("copies and hashes\nthe paper without reading labels from inside it"),
        "{}",
        put_help.stdout
    );

    let set_help = lore(["set", "--help"]);
    assert_eq!(set_help.code, 0);
    let set_header = set_help.stdout.split("\n\n").next().unwrap();
    assert!(
        set_header.contains("(LABEL=VALUE | --rename OLD=NEW)...")
            && set_header.contains("[--save-preview FILE | [--preview FILE] [--write]]"),
        "{set_header}"
    );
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

#[test]
fn refusals_mask_user_name_in_put_init_set_and_unknown_args() {
    let root = clean_tree("cli-mask-refusals");
    let empty_dir = scratch("cli-mask-init");
    let r = root.to_str().unwrap();
    let e = empty_dir.to_str().unwrap();
    let secret = "alice99secret";

    // Real unsupported file under a fake HOME: exercises `put::has_a_note` masking.
    let home_base = scratch("cli-mask-home");
    let fake_home = home_base.join(secret);
    std::fs::create_dir_all(&fake_home).unwrap();
    let home_exe = fake_home.join("file.exe");
    std::fs::write(&home_exe, b"bin").unwrap();
    let mut put_home_cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
    put_home_cmd
        .args([
            "put",
            home_exe.to_str().unwrap(),
            "--type",
            "note",
            "--name",
            "a",
            "--folder",
            r,
        ])
        .env("HOME", &fake_home)
        .env("USERPROFILE", &fake_home);
    let put_home = common::run_lore(&mut put_home_cmd);
    let put_home_err = String::from_utf8_lossy(&put_home.stderr);
    assert_eq!(put_home.status.code(), Some(2), "{put_home_err}");
    assert!(
        put_home_err.contains("this kind of file gets no note") && !put_home_err.contains(secret),
        "put leaked HOME user name:\n{put_home_err}"
    );

    // Real unsupported file in a private email-named folder.
    let priv_dir = home_base.join(format!("{secret}@corp.test"));
    std::fs::create_dir_all(&priv_dir).unwrap();
    let priv_exe = priv_dir.join("file.exe");
    std::fs::write(&priv_exe, b"bin").unwrap();
    let put_priv = lore([
        "put",
        priv_exe.to_str().unwrap(),
        "--type",
        "note",
        "--name",
        "a",
        "--folder",
        r,
    ]);
    assert_eq!((put_priv.code, put_priv.stdout.as_str()), (2, ""));
    assert!(
        put_priv.stderr.contains("this kind of file gets no note")
            && !put_priv.stderr.contains(secret),
        "put leaked private folder name:\n{}",
        put_priv.stderr
    );

    let bad_set = format!("foo=/Users/{secret}/myset");
    let bad_opt = format!("--/Users/{secret}/opt");
    let bad_short_eq = format!("-f=/Users/{secret}/opt");
    let bad_cmd = format!("--/Users/{secret}/cmd=/home/{secret}/x");

    for (args, expected) in [
        (
            vec!["init", e, "--set", &bad_set],
            "foo=/Users/[hidden]/myset",
        ),
        (vec!["set", "README.md", &bad_opt], "--/Users/[hidden]/opt"),
        (
            vec!["set", "README.md", &bad_short_eq],
            "-f=/Users/[hidden]/opt",
        ),
        (vec![&bad_cmd], "--/Users/[hidden]/cmd=/home/[hidden]/x"),
    ] {
        let out = lore(&args);
        assert_eq!((out.code, out.stdout.as_str()), (2, ""), "{args:?}");
        assert!(
            !out.stderr.contains(secret) && out.stderr.contains(expected),
            "{args:?} did not mask user name cleanly in stderr:\n{}",
            out.stderr
        );
    }
}

#[test]
fn init_preview_masks_agents_line_and_git_hook_hint_for_private_paths() {
    let base = scratch("cli-init-mask-hints");
    let repo = base.join("repo");
    let secret_folder = "alice%40corp.test";
    let other_user = "bob99other";
    let col = repo.join(secret_folder).join("docs");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(&col).unwrap();
    // Keep hooksPath inside the temporary folder so nothing outside scratch is touched.
    std::fs::write(
        repo.join(".git/config"),
        format!("[core]\n\thooksPath = home/{other_user}/hooks\n"),
    )
    .unwrap();

    let out = lore(["init", col.to_str().unwrap(), "--set", "personal-affairs"]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    let combined = format!("{}{}", out.stdout, out.stderr);
    assert!(
        !combined.contains(secret_folder) && !combined.contains(other_user),
        "init leaked private folder or hooksPath user:\n{combined}"
    );
    assert!(
        !out.stdout.contains("#!/bin/sh"),
        "must not print a copyable hook line when paths are hidden:\n{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("home/[hidden]/hooks")
            && out.stdout.contains("pre-commit")
            && out.stdout.contains("no line to copy is printed"),
        "expected masked hook guidance:\n{}",
        out.stdout
    );
}
