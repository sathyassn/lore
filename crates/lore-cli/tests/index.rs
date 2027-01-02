//! Integration and journey tests for Slice 2: `lore index`.

mod common;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{
    copy_tree, doc, fixtures, lore, note_reviewed, scratch, shown_path, snapshot, write, AS_OF,
    CONFIG,
};

/// What a run says about the faults of a collection without one.
const NONE: &str = "lore check finds 0 faults. Private data and a last_reviewed in the future \
                    are not counted.\n";

fn index_cmd(root: &Path, extra: &[&str]) -> common::Output {
    let mut args: Vec<OsString> = vec!["index".into(), root.into(), "--as-of".into(), AS_OF.into()];
    args.extend(extra.iter().map(Into::into));
    lore(args)
}

fn valid_tree(name: &str) -> PathBuf {
    let root = scratch(name);
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\nSee [Guide](guide.md) and [[plan]].\n"),
    );
    write(
        &root,
        "guide.md",
        "---\ntype: doc\ntitle: Operations Guide\ndate: 2026-06-01\nowner: ops-team\nstatus: active\nsource: handbook\nlast_reviewed: 2026-06-10\n---\n\n# Ignored H1\n\n## Setup\n\nBack to [Home](README.md#home).\n",
    );
    write(
        &root,
        "notes/plan.md",
        note_reviewed(
            "2026-06-20",
            "## No H1 Here\n\nSee [Guide](../guide.md#setup).\n",
        )
        .replace("title: Untitled", "title: plan"),
    );
    root
}

#[test]
fn documents_without_labels_stand_in_the_last_part() {
    let root = valid_tree("index-without-labels");
    write(&root, "lore.yaml", CONFIG.replace(", unlabelled: stop", ""));
    write(&root, "a/rain.md", "# Rain\n\n[Home](../README.md)\n");
    write(&root, "a/wind.md", "## No H1 Here\n");
    write(
        &root,
        "README.md",
        doc("# Home\n\n[1](guide.md) [2](notes/plan.md) [3](a/rain.md) [4](a/wind.md)\n"),
    );
    let out = index_cmd(&root, &["--format", "markdown"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let (_, last) = out.stdout.split_once("## Not labelled yet (2)").unwrap();
    assert_eq!(last, "\n\n- [rain.md](a/rain.md)\n- [wind.md](a/wind.md)\n");
    // Without a title in the labels the heading counts, then the file name.
    let out = index_cmd(&root, &["--format", "json"]);
    let manifest: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    let title = |n: usize| manifest["documents"][n]["title"].as_str().unwrap();
    assert_eq!([title(1), title(2)], ["Rain", "wind"]);
}

#[test]
fn index_help_and_bad_arguments() {
    let help = lore(["index", "--help"]);
    assert_eq!(help.code, 0);
    assert!(
        help.stdout.starts_with("usage: lore index"),
        "{}",
        help.stdout
    );

    let root = valid_tree("index-bad-args");
    let r = root.to_str().unwrap();
    let md_out = scratch("index-bad-args-out").join("index.md");
    let json_out = scratch("index-bad-args-out2").join("manifest.json");
    let existing_txt = scratch("index-bad-args-txt").join("plain.txt");
    fs::write(&existing_txt, "hello").unwrap();

    for args in [
        vec!["index", r, "--bogus"],
        vec!["index", r, "--check", "--format", "json"],
        vec!["index", r, "--check=yes"],
        vec!["index", r, "--hide-paths=yes"],
        vec!["index", r, "--reveal-paths=yes"],
        vec!["index", r, "--format", "yaml"],
        vec!["index", r, "--as-of", "2026-02-30"],
        vec!["index", r, "--output"],
        vec!["index", r, "--manifest"],
        vec!["index", r, "--output="],
        vec!["index", r, "--manifest="],
        vec!["index", r, "extra-arg"],
        vec![
            "index",
            r,
            "--output",
            md_out.to_str().unwrap(),
            "--format",
            "json",
        ],
        vec![
            "index",
            r,
            "--output",
            json_out.to_str().unwrap(),
            "--format",
            "markdown",
        ],
        vec![
            "index",
            r,
            "--output",
            json_out.to_str().unwrap(),
            "--manifest",
            md_out.to_str().unwrap(),
        ],
        vec![
            "index",
            r,
            "--output",
            md_out.to_str().unwrap(),
            "--manifest",
            md_out.to_str().unwrap(),
        ],
        vec!["index", r, "--output", existing_txt.to_str().unwrap()],
    ] {
        let out = lore(&args);
        assert_eq!(
            out.code, 2,
            "{args:?}: stdout={} stderr={}",
            out.stdout, out.stderr
        );
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(out.stderr.starts_with("lore: "), "{args:?}: {}", out.stderr);
    }
}

#[test]
fn stdout_modes_render_markdown_and_manifest_without_writing() {
    let root = valid_tree("index-stdout");
    let before = snapshot(&root);

    let md = index_cmd(&root, &["--format", "markdown"]);
    assert_eq!(md.code, 0, "{}", md.stderr);
    assert!(md.stderr.is_empty());
    let expected_md = "\
<!-- Made by lore index on 2026-06-30 from 3 documents and 0 files. Do not edit. -->

# Index

3 documents and 0 files. lore check finds 0 faults. Private data and a last_reviewed in the future are not counted.

| Type | Title | State or date | Links |
| --- | --- | --- | --- |
| note | plan | active | [plan.md](notes/plan.md) |
| doc | Home | active | [README.md](README.md) |
| doc | Operations Guide | active | [guide.md](guide.md) |
";
    assert_eq!(md.stdout, expected_md);

    let manifest_out = index_cmd(&root, &["--format", "json"]);
    assert_eq!(manifest_out.code, 0, "{}", manifest_out.stderr);
    assert!(manifest_out.stderr.is_empty());

    let parsed: serde_json::Value = serde_json::from_str(&manifest_out.stdout).expect("valid JSON");
    // Canonical formatting check.
    let mut canonical = serde_json::to_string_pretty(&parsed).unwrap();
    canonical.push('\n');
    assert_eq!(manifest_out.stdout, canonical);

    assert_eq!(parsed["schema"], "lore-manifest/v2");
    assert_eq!(parsed["summary"]["documents"], 3);
    assert_eq!(parsed["summary"]["links"], 4);
    assert_eq!(parsed["summary"]["by_type"]["doc"], 2);
    assert_eq!(parsed["summary"]["by_type"]["note"], 1);

    let docs = parsed["documents"].as_array().unwrap();
    assert_eq!(docs.len(), 3);
    // Sorted by TreePath bytes: README.md, guide.md, notes/plan.md.
    assert_eq!(docs[0]["path"], "README.md");
    assert_eq!(docs[0]["title"], "Home");
    assert_eq!(docs[0]["type"], "doc");
    assert_eq!(docs[0]["entry_point"], true);
    assert_eq!(docs[0]["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(docs[0]["headings"], serde_json::json!(["home"]));
    assert_eq!(
        docs[0]["links_out"],
        serde_json::json!(["guide.md", "notes/plan.md"])
    );
    assert_eq!(docs[0]["links_in"], serde_json::json!(["guide.md"]));

    assert_eq!(docs[1]["path"], "guide.md");
    assert_eq!(docs[1]["title"], "Operations Guide");
    assert_eq!(docs[1]["entry_point"], false);
    assert_eq!(docs[1]["frontmatter"]["owner"], "ops-team");
    assert_eq!(
        docs[1]["headings"],
        serde_json::json!(["ignored-h1", "setup"])
    );
    assert_eq!(docs[1]["links_out"], serde_json::json!(["README.md"]));
    assert_eq!(
        docs[1]["links_in"],
        serde_json::json!(["README.md", "notes/plan.md"])
    );

    assert_eq!(docs[2]["path"], "notes/plan.md");
    assert_eq!(docs[2]["title"], "plan");
    assert_eq!(docs[2]["type"], "note");
    assert_eq!(docs[2]["links_out"], serde_json::json!(["guide.md"]));
    assert_eq!(docs[2]["links_in"], serde_json::json!(["README.md"]));

    // Neither stdout run touched the tree.
    assert_eq!(snapshot(&root), before);
}

#[test]
fn output_directory_and_single_file_modes_and_drift_check() {
    let root = valid_tree("index-output-modes");
    let out_dir = scratch("index-output-dir").join("generated");
    let out_dir_str = out_dir.to_str().unwrap();
    let out_dir_shown = shown_path(&out_dir);

    // --check before generating reports missing files and writes nothing.
    let missing = index_cmd(&root, &["--output", out_dir_str, "--check"]);
    assert_eq!(missing.code, 1, "{}", missing.stderr);
    assert!(
        !out_dir.exists(),
        "--check must never create directories or files"
    );
    assert_eq!(
        missing.stdout,
        format!(
            "{out_dir_shown}/index.md is missing. Run lore index.\n\
             {out_dir_shown}/manifest.json is missing. Run lore index.\n{NONE}"
        )
    );

    // --reveal-paths of earlier versions asks for what happens anyway.
    let missing_revealed = index_cmd(
        &root,
        &["--output", out_dir_str, "--check", "--reveal-paths"],
    );
    assert_eq!(missing_revealed.stdout, missing.stdout);
    let missing_hidden = index_cmd(&root, &["--output", out_dir_str, "--check", "--hide-paths"]);
    assert_eq!(missing_hidden.code, 1);
    assert!(
        !missing_hidden.stdout.contains(out_dir_str)
            && !missing_hidden.stdout.contains(&out_dir_shown),
        "drift output must hide paths if asked to: {}",
        missing_hidden.stdout
    );

    // Generate into --output directory: writes both index.md and manifest.json.
    let wrote = index_cmd(&root, &["--output", out_dir_str]);
    assert_eq!(wrote.code, 0, "{}", wrote.stderr);
    assert_eq!(
        wrote.stdout,
        format!(
            "wrote {out_dir_shown}/index.md and {out_dir_shown}/manifest.json (3 documents)\n{NONE}"
        )
    );
    assert!(out_dir.join("index.md").is_file());
    assert!(out_dir.join("manifest.json").is_file());

    // Matches stdout outputs byte-for-byte, with links that count from there.
    let printed = index_cmd(&root, &["--format", "markdown"]).stdout;
    assert_eq!(
        fs::read_to_string(out_dir.join("index.md")).unwrap(),
        printed.replace("](", "](../../index-output-modes/")
    );
    assert_eq!(
        fs::read(out_dir.join("manifest.json")).unwrap(),
        index_cmd(&root, &["--format", "json"]).stdout_bytes
    );

    // --check is now clean.
    let clean = index_cmd(&root, &["--output", out_dir_str, "--check"]);
    assert_eq!(clean.code, 0, "{}", clean.stderr);
    assert_eq!(
        clean.stdout,
        format!(
            "{out_dir_shown}/index.md is up to date.\n{out_dir_shown}/manifest.json is up to date.\n\
             {NONE}"
        )
    );

    // Single-file --output FILE.md + --manifest FILE.json.
    let single = scratch("index-single-files");
    let custom_md = single.join("DOCS_INDEX.md");
    let custom_manifest = single.join("lore-manifest.json");
    let pair = index_cmd(
        &root,
        &[
            "--output",
            custom_md.to_str().unwrap(),
            "--manifest",
            custom_manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(pair.code, 0, "{}", pair.stderr);
    assert_eq!(
        fs::read_to_string(&custom_md).unwrap(),
        printed.replace("](", "](../index-output-modes/")
    );
    assert_eq!(
        fs::read(&custom_manifest).unwrap(),
        fs::read(out_dir.join("manifest.json")).unwrap()
    );
    assert_eq!(
        index_cmd(
            &root,
            &[
                "--output",
                custom_md.to_str().unwrap(),
                "--manifest",
                custom_manifest.to_str().unwrap(),
                "--check",
            ],
        )
        .code,
        0
    );

    // Standalone --output FILE.json and standalone --manifest FILE.
    let only_json = single.join("only.json");
    assert_eq!(
        index_cmd(&root, &["--output", only_json.to_str().unwrap()]).code,
        0
    );
    assert_eq!(
        fs::read(&only_json).unwrap(),
        fs::read(out_dir.join("manifest.json")).unwrap()
    );

    let only_manifest = single.join("standalone.manifest");
    assert_eq!(
        index_cmd(&root, &["--manifest", only_manifest.to_str().unwrap()]).code,
        0
    );
    assert_eq!(
        fs::read(&only_manifest).unwrap(),
        fs::read(out_dir.join("manifest.json")).unwrap()
    );
    assert_eq!(
        index_cmd(
            &root,
            &["--manifest", only_manifest.to_str().unwrap(), "--check"]
        )
        .code,
        0
    );
}

#[test]
fn in_tree_output_is_self_excluded_and_idempotent() {
    let root = valid_tree("index-in-tree");
    let in_tree_md = root.join("INDEX.md");
    let in_tree_manifest = root.join("manifest.json");

    let first = index_cmd(
        &root,
        &[
            "--output",
            in_tree_md.to_str().unwrap(),
            "--manifest",
            in_tree_manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(first.code, 0, "{}", first.stderr);
    assert!(first.stdout.starts_with("wrote "), "{}", first.stdout);
    assert!(
        first.stdout.contains("manifest.json (3 documents)\n"),
        "{}",
        first.stdout
    );

    // Re-running --check immediately succeeds and does not index INDEX.md itself.
    let check_ok = index_cmd(
        &root,
        &[
            "--output",
            in_tree_md.to_str().unwrap(),
            "--manifest",
            in_tree_manifest.to_str().unwrap(),
            "--check",
        ],
    );
    assert_eq!(check_ok.code, 0, "{}{}", check_ok.stdout, check_ok.stderr);
    let md = fs::read_to_string(&in_tree_md).unwrap();
    assert!(!md.contains("INDEX.md"), "index must not list itself: {md}");
}

#[test]
fn two_outputs_that_reach_one_file_are_refused() {
    let root = valid_tree("index-one-target");
    let base = scratch("index-one-target-out");
    let md = base.join("new/out.md");
    #[allow(unused_mut)]
    let mut pairs = vec![
        (md.clone(), base.join("new/deeper/../out.md")),
        (base.join("new"), base.join("new/./sub/../index.md")),
    ];
    #[cfg(unix)]
    {
        fs::create_dir_all(base.join("real")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("alias")).unwrap();
        pairs.push((base.join("real/a.md"), base.join("alias/a.md")));
        fs::write(base.join("one.md"), "keep").unwrap();
        fs::hard_link(base.join("one.md"), base.join("two.json")).unwrap();
        pairs.push((base.join("one.md"), base.join("two.json")));
    }
    let before = snapshot(&base);
    for (output, manifest) in &pairs {
        for extra in [&[][..], &["--check"][..]] {
            let mut args = vec![
                "--output",
                output.to_str().unwrap(),
                "--manifest",
                manifest.to_str().unwrap(),
            ];
            args.extend(extra);
            let out = index_cmd(&root, &args);
            assert_eq!(out.code, 2, "{args:?}: {}{}", out.stdout, out.stderr);
            assert!(
                out.stderr
                    .contains(" would be the same file. Nothing written."),
                "{args:?}"
            );
        }
    }
    assert_eq!(snapshot(&base), before);
}

#[test]
fn the_file_system_decides_whether_two_output_names_are_one_file() {
    let root = valid_tree("index-folded-names");
    let mut wrong = Vec::new();
    // Letter case, Unicode form, and case pairs newer than some disks know.
    for (n, (first, second)) in [
        ("out.md", "OUT.md"),
        ("caf\u{e9}.md", "cafe\u{301}.md"),
        ("\u{10d0}.md", "\u{1c90}.md"),
        ("\u{10597}.md", "\u{10570}.md"),
        ("\u{10d70}.md", "\u{10d50}.md"),
    ]
    .into_iter()
    .enumerate()
    {
        let base = scratch(&format!("index-folded-names-{n}"));
        for folder in ["probe", "new", "old"] {
            fs::create_dir(base.join(folder)).unwrap();
        }
        if fs::write(base.join("probe").join(first), "").is_err() {
            continue; // this file system refuses the name
        }
        let one_file = base.join("probe").join(second).exists();
        // The first file does not exist yet in `new`, and does in `old`.
        let first_alone = base.join("old").join(first);
        let made = index_cmd(&root, &["--output", first_alone.to_str().unwrap()]);
        assert_eq!(made.code, 0, "{}", made.stderr);
        for folder in ["new", "old"] {
            let at = |name: &str| base.join(folder).join(name).to_str().unwrap().to_string();
            let before = snapshot(&base.join(folder));
            let out = index_cmd(&root, &["--output", &at(first), "--manifest", &at(second)]);
            let made = fs::read_dir(base.join(folder)).unwrap().count();
            let right = if one_file {
                out.code == 2
                    && out.stderr.contains(" would be the same file.")
                    && snapshot(&base.join(folder)) == before
            } else {
                out.code == 0 && made == 2
            };
            if !right {
                wrong.push(format!(
                    "{folder} {first} {second} one_file={one_file} code={} files={made} {}",
                    out.code, out.stderr
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_failed_run_removes_the_files_it_reserved() {
    let root = valid_tree("index-reserved");
    let base = scratch("index-reserved-out");
    write(&base, "plain.txt", "not a folder\n");
    let before = snapshot(&base);
    let output = base.join("index.md");
    let blocked = base.join("plain.txt/manifest.json");
    let args = [
        "--output",
        output.to_str().unwrap(),
        "--manifest",
        blocked.to_str().unwrap(),
    ];
    let out = index_cmd(&root, &args);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert_eq!(snapshot(&base), before);
}

#[test]
fn an_empty_file_an_interrupted_run_left_is_replaced() {
    let root = valid_tree("index-left-empty");
    write(&root, "site/index.md", "");
    let target = root.join("site/index.md");
    let out = index_cmd(&root, &["--output", target.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(fs::metadata(&target).unwrap().len() > 0);
}

#[test]
fn a_source_document_or_config_is_never_overwritten() {
    let root = valid_tree("index-source-target");
    write(&root, "area/index.md", doc("# Hand-written\n"));
    write(
        &root,
        "README.md",
        doc("# Home\n\n[Guide](guide.md) [[plan]] [Area](area/index.md)\n"),
    );
    let base = scratch("index-source-target-out");
    write(&base, "lore.yaml", CONFIG);
    let at = |rel: &str| root.join(rel).to_str().unwrap().to_string();
    let outside = |rel: &str| base.join(rel).to_str().unwrap().to_string();

    #[allow(unused_mut)]
    let mut cases = vec![
        vec!["--output".to_string(), at("guide.md")],
        vec!["--output".to_string(), at("notes/../README.md")],
        vec!["--output".to_string(), at("area")],
        vec!["--manifest".to_string(), at("notes/plan.md")],
        vec!["--manifest".to_string(), at("lore.yaml")],
        vec![
            "--config".to_string(),
            outside("lore.yaml"),
            "--manifest".to_string(),
            outside("lore.yaml"),
        ],
    ];
    #[cfg(unix)]
    {
        // `door/..` is the tree root, whatever the path looks like as text.
        std::os::unix::fs::symlink(root.join("notes"), base.join("door")).unwrap();
        cases.push(vec!["--output".to_string(), outside("door/../guide.md")]);
        fs::hard_link(root.join("guide.md"), base.join("linked.md")).unwrap();
        cases.push(vec!["--output".to_string(), outside("linked.md")]);
    }
    let before = (snapshot(&root), snapshot(&base));
    for case in &cases {
        let args: Vec<&str> = case.iter().map(String::as_str).collect();
        let out = index_cmd(&root, &args);
        assert_eq!(out.code, 2, "{args:?}: {}{}", out.stdout, out.stderr);
        assert!(
            out.stderr
                .contains(" was not made by Lore. Nothing written."),
            "{args:?}: {}",
            out.stderr
        );
        assert_eq!((snapshot(&root), snapshot(&base)), before, "{args:?}");
    }

    // A generated index and manifest in the tree are still replaced.
    fs::remove_file(root.join("area/index.md")).unwrap();
    let area = at("area");
    for owner in ["first-team", "second-team"] {
        let home = doc("# Home\n\n[Guide](guide.md) [[plan]]\n");
        let title = format!("title: Home of {owner}");
        write(&root, "README.md", home.replace("title: Home", &title));
        let out = index_cmd(&root, &["--output", &area]);
        assert_eq!(out.code, 0, "{}", out.stderr);
        for name in ["area/index.md", "area/manifest.json"] {
            let text = fs::read_to_string(root.join(name)).unwrap();
            assert!(text.contains(owner), "{name}: {text}");
        }
    }
}

#[test]
fn an_ordinary_file_outside_the_tree_is_never_overwritten() {
    let root = valid_tree("index-ordinary-target");
    let base = scratch("index-ordinary-target-out");
    write(&base, "site/index.md", "# My own page\n");
    write(&base, "notes.md", "# Notes\n");
    write(&base, "package.json", "{\"name\": \"site\"}\n");
    write(
        &base,
        "nested.json",
        "{\"a\": {\"schema\": \"lore-manifest/v1\"}}\n",
    );
    write(&base, "plain.txt", "text\n");
    write(&base, "blank.md", "\n");
    let at = |rel: &str| base.join(rel).to_str().unwrap().to_string();
    let before = snapshot(&base);
    let mut wrong = Vec::new();
    for case in [
        vec!["--output", &at("notes.md")],
        vec!["--output", &at("blank.md")],
        vec!["--output", &at("site")],
        vec!["--output", &at("package.json")],
        vec!["--output", &at("nested.json")],
        vec!["--output", &at("plain.txt"), "--format", "markdown"],
        vec!["--manifest", &at("package.json")],
        // The first output could be written, the second could not.
        vec!["--output", &at("new.md"), "--manifest", &at("package.json")],
    ] {
        let out = index_cmd(&root, &case);
        if out.code != 2
            || !out
                .stderr
                .contains(" was not made by Lore. Nothing written.")
        {
            wrong.push(format!("{case:?}: {} {}", out.code, out.stderr));
        }
        if snapshot(&base) != before {
            wrong.push(format!("{case:?} changed a file"));
            break;
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    // An empty and a generated file are still replaced, by either kind.
    write(&base, "empty.md", "");
    for _ in 0..2 {
        let out = index_cmd(&root, &["--output", &at("empty.md")]);
        assert_eq!(out.code, 0, "{}", out.stderr);
    }
    let out = index_cmd(&root, &["--manifest", &at("empty.md")]);
    assert_eq!(out.code, 0, "{}", out.stderr);
}

#[test]
fn a_file_that_only_looks_generated_keeps_every_byte() {
    let root = valid_tree("index-looks-generated");
    let base = scratch("index-looks-generated-out");
    let site = base.join("site");
    assert_eq!(
        index_cmd(&root, &["--output", site.to_str().unwrap()]).code,
        0
    );
    let md = fs::read_to_string(site.join("index.md")).unwrap();
    let json = fs::read_to_string(site.join("manifest.json")).unwrap();
    let first_line = md.lines().next().unwrap();
    let row = md.lines().last().unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&json).unwrap();
    let digest = manifest["documents"][0]["sha256"].as_str().unwrap();
    assert_ne!(digest, digest.to_uppercase());
    let mut wrong = Vec::new();
    for (name, text) in [
        ("index.md", format!("{first_line}\n\nMy own notes.\n")),
        ("index.md", format!("{md}\nMy own notes.\n")),
        ("index.md", format!("{md}{row}\n")),
        ("index.md", md.replace("| active |", "| active | mine |")),
        (
            "manifest.json",
            "{\"schema\": \"lore-manifest/v1\"}\n".to_string(),
        ),
        (
            "manifest.json",
            json.replacen("{\n", "{\n  \"notes\": \"mine\",\n", 1),
        ),
        // JSON readers keep only the last of two equal fields.
        (
            "manifest.json",
            json.replacen("{\n", "{\n  \"schema\": \"mine\",\n", 1),
        ),
        (
            "manifest.json",
            json.replace("\"links\": 4", "\"links\": 4, \"mine\": 1"),
        ),
        (
            "manifest.json",
            json.replace("\"title\": \"plan\"", "\"title\": [\"mine\"]"),
        ),
        // Lore writes a digest as 64 lowercase hexadecimal digits.
        ("manifest.json", json.replace(digest, "my own note")),
        (
            "manifest.json",
            json.replace(digest, &digest.to_uppercase()),
        ),
    ] {
        for folder in [base.join("own"), root.join("own")] {
            write(&folder, name, &text);
            let target = folder.join(name);
            let out = index_cmd(&root, &["--output", target.to_str().unwrap()]);
            let kept = fs::read_to_string(&target).unwrap() == text;
            let is_refused = [" was not made by Lore.", " was changed by hand."]
                .iter()
                .any(|reason| out.stderr.contains(reason));
            if out.code != 2 || !is_refused || !kept {
                wrong.push(format!("kept={kept} {} {}: {text}", out.code, out.stderr));
            }
            fs::remove_dir_all(&folder).unwrap();
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    // Git may have given a generated file other line ends.
    for name in ["index.md", "manifest.json"] {
        let text = fs::read_to_string(site.join(name)).unwrap();
        write(&site, name, text.replace('\n', "\r\n"));
    }
    let again = index_cmd(&root, &["--output", site.to_str().unwrap()]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert_eq!(fs::read_to_string(site.join("index.md")).unwrap(), md);
    assert_eq!(
        fs::read_to_string(site.join("manifest.json")).unwrap(),
        json
    );
}

#[test]
fn links_of_an_index_in_a_subfolder_resolve_from_that_folder() {
    let root = valid_tree("index-subfolder-links");
    let target = root.join("notes/deep/index.md");
    let out = index_cmd(&root, &["--output", target.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let md = fs::read_to_string(&target).unwrap();
    for link in [
        "[README.md](../../README.md)",
        "[guide.md](../../guide.md)",
        "[plan.md](../plan.md)",
    ] {
        assert!(md.contains(link), "{link}: {md}");
    }
    let again = index_cmd(&root, &["--output", target.to_str().unwrap(), "--check"]);
    assert_eq!(again.code, 0, "{}", again.stdout);

    // Lore's own link check accepts the generated links.
    let table = md.split_once("are not counted.\n").unwrap().1;
    write(
        &root,
        "notes/deep/index.md",
        doc(&format!("# List\n{table}")),
    );
    let report = common::check(&root, &["--format", "json"]);
    assert_eq!(
        common::codes(&report.stdout),
        [(
            "notes/deep/index.md".to_string(),
            "orphans/orphan".to_string()
        )]
    );
}

/// Puts `owner` into the title of README.md, so two runs write different
/// content.
#[cfg(unix)]
fn set_owner(root: &Path, owner: &str) {
    let sections: String = (0..200).map(|n| format!("## Section {n}\n\n")).collect();
    let text = format!("# Home\n\n[Guide](guide.md) [[plan]]\n\n{sections}");
    let title = format!("title: Home of {owner}");
    write(root, "README.md", doc(&text).replace("title: Home", &title));
}

#[cfg(unix)]
#[test]
fn an_interrupted_run_leaves_the_old_file_whole() {
    let root = valid_tree("index-interrupted");
    let target = scratch("index-interrupted-out").join("manifest.json");
    let target_text = target.to_str().unwrap();
    set_owner(&root, "first-team");
    let out = index_cmd(&root, &["--manifest", target_text]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let old = fs::read(&target).unwrap();

    // The system kills the run once it writes past the file size limit.
    set_owner(&root, "second-team");
    let mut cmd = std::process::Command::new("sh");
    cmd.args(["-c", "ulimit -f 1; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_lore"))
        .args(["index", root.to_str().unwrap(), "--as-of", AS_OF])
        .args(["--manifest", target_text]);
    let killed = common::run_lore(&mut cmd);
    assert!(!killed.status.success());
    assert!(
        fs::read(&target).unwrap() == old,
        "the old manifest changed: {} of {} bytes left",
        fs::metadata(&target).unwrap().len(),
        old.len()
    );

    // What the killed run left does not stop the next one.
    let out = index_cmd(&root, &["--manifest", target_text]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(fs::read_to_string(&target).unwrap().contains("second-team"));
}

#[cfg(unix)]
#[test]
fn outputs_are_replaced_only_when_all_are_complete() {
    use std::os::unix::fs::PermissionsExt;

    let root = valid_tree("index-replaced");
    let base = scratch("index-replaced-out");
    write(&base, "plain.txt", "not a folder\n");
    let target = base.join("index.md");
    let target_text = target.to_str().unwrap();
    set_owner(&root, "first-team");
    assert_eq!(index_cmd(&root, &["--output", target_text]).code, 0);
    let mode = |mode| fs::set_permissions(&target, fs::Permissions::from_mode(mode)).unwrap();

    // The second output cannot be written, so the first stays as it was.
    set_owner(&root, "second-team");
    let before = snapshot(&base);
    let blocked = base.join("plain.txt/manifest.json");
    let args = [
        "--output",
        target_text,
        "--manifest",
        blocked.to_str().unwrap(),
    ];
    let out = index_cmd(&root, &args);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(snapshot(&base) == before, "a failed run changed a file");

    // A read-only file is not replaced; a private one stays private.
    mode(0o444);
    let out = index_cmd(&root, &["--output", target_text]);
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    mode(0o600);
    let out = index_cmd(&root, &["--output", target_text]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let meta = fs::metadata(&target).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert!(fs::read_to_string(&target).unwrap().contains("second-team"));
    // No temporary file is left.
    assert_eq!(fs::read_dir(&base).unwrap().count(), 2);
}

#[test]
fn an_invalid_tree_gets_its_index_and_every_fault_is_named() {
    let root = scratch("index-invalid");
    copy_tree(&fixtures().join("journey/before"), &root);
    let out_dir = scratch("index-invalid-out").join("dist");
    let before_tree = snapshot(&root);
    let hidden = [
        "--output",
        out_dir.to_str().unwrap(),
        "--check",
        "--hide-paths",
    ];

    let out = index_cmd(&root, &hidden);
    assert_eq!(out.code, 1);
    assert!(!out_dir.exists(), "--check must not write output files");
    assert!(out.stderr.contains("lore check says the following."));
    assert!(out.stderr.contains("path#"), "{}", out.stderr);
    assert!(
        !out.stderr.contains("guide.md"),
        "raw path leaked: {}",
        out.stderr
    );

    let written = index_cmd(&root, &hidden[..2]);
    assert_eq!(written.code, 0);
    assert!(written.stderr.contains("guide.md"), "{}", written.stderr);
    let text = fs::read_to_string(out_dir.join("index.md")).unwrap();
    assert!(text.contains("](../../index-invalid/guide.md)"), "{text}");
    assert!(text.contains(" lore check finds 4 faults. "), "{text}");
    assert_eq!(snapshot(&root), before_tree);
}

/// An output below an ordinary file can never be there, so `--check` does
/// not call it missing: the call is refused before the documents are read,
/// which the faults of this tree would show.
#[test]
fn an_output_below_an_ordinary_file_is_refused_before_the_documents_are_read() {
    let root = scratch("index-below-file");
    copy_tree(&fixtures().join("journey/before"), &root);
    let base = scratch("index-below-file-out");
    write(&base, "plain.txt", "not a folder\n");
    let before = snapshot(&base);
    let blocked = base.join("plain.txt/index.md");
    for check in [true, false] {
        let mut args = vec!["--output", blocked.to_str().unwrap()];
        if check {
            args.push("--check");
        }
        let out = index_cmd(&root, &args);
        assert_eq!(out.code, 2, "check={check} {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "check={check} {}", out.stdout);
        assert!(
            out.stderr.contains("plain.txt is a file. Nothing written."),
            "{}",
            out.stderr
        );
        assert!(!out.stderr.contains("validation failed"), "{}", out.stderr);
        assert_eq!(snapshot(&base), before, "check={check}");
    }
}

/// A folder on the way to an output that is a link before the run is refused
/// with its name, also when the run would make the output new, and nothing
/// lands behind the link.
#[cfg(unix)]
#[test]
fn a_link_on_the_way_to_an_output_is_refused_with_its_name() {
    let root = valid_tree("index-link-on-the-way");
    let elsewhere = scratch("index-link-on-the-way-elsewhere");
    std::os::unix::fs::symlink(&elsewhere, root.join("out")).unwrap();
    // Also with the collection named through a link, as `/tmp` is on macOS.
    let alias = root.with_file_name("index-link-on-the-way-alias");
    let _ = fs::remove_file(&alias);
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    for named in [&root, &alias] {
        for target in ["out/index.md", "out/new/index.md"] {
            let target = named.join(target);
            let out = index_cmd(named, &["--output", target.to_str().unwrap()]);
            assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
            let refused = format!(
                "refusing to write through symbolic link {}",
                shown_path(&named.join("out"))
            );
            assert!(out.stderr.contains(&refused), "{}", out.stderr);
            assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        }
    }
}

/// A collection that lies behind a link itself, as `/tmp` does on macOS, is
/// written as before: only below it no link is followed.
#[cfg(unix)]
#[test]
fn a_collection_behind_a_link_gets_its_outputs() {
    let root = valid_tree("index-behind-a-link");
    let alias = root.with_file_name("index-behind-a-link-alias");
    let _ = fs::remove_file(&alias);
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    let target = alias.join("site/index.md");
    let out = index_cmd(&alias, &["--output", target.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(root.join("site/index.md").is_file());
}

#[test]
fn an_index_outside_the_collection_links_from_its_own_folder() {
    let root = valid_tree("index-outside-links-docs");
    let site = scratch("index-outside-links-site");
    let target = site.join("public/index.md");
    let out = index_cmd(&root, &["--output", target.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    let text = fs::read_to_string(&target).unwrap();
    let guide = "(../../index-outside-links-docs/guide.md)";
    let plan = "(../../index-outside-links-docs/notes/plan.md)";
    assert!(text.contains(guide) && text.contains(plan), "{text}");
    // Each link leads to its document from the folder of the index.
    for link in [guide, plan] {
        let rel = link.trim_matches(['(', ')']);
        assert!(target.parent().unwrap().join(rel).is_file(), "{rel}");
    }
}

#[test]
fn index_generate_drift_regenerate_journey() {
    // End-to-end journey:
    // 1. Index an invalid tree -> exit 0, the index counts the faults.
    // 2. Fix the tree -> generate Markdown index + JSON manifest -> exit 0.
    // 3. Verify --check -> exit 0, files untouched.
    // 4. Modify a document -> --check detects drift -> exit 1, files untouched.
    // 5. Regenerate -> exit 0; second run is byte-identical; --check exits 0.
    let root = scratch("index-journey-tree");
    let out_dir = scratch("index-journey-out").join("index");
    let out_str = out_dir.to_str().unwrap();
    let out_shown = shown_path(&out_dir);
    copy_tree(&fixtures().join("journey/before"), &root);

    // 1. The faults of an invalid tree are counted.
    let faulty = index_cmd(&root, &["--output", out_str]);
    assert_eq!(faulty.code, 0);
    let md = fs::read_to_string(out_dir.join("index.md")).unwrap();
    assert!(md.contains(" lore check finds 4 faults. "), "{md}");

    // 2. Fix tree and generate.
    copy_tree(&fixtures().join("journey/after"), &root);
    let generated = index_cmd(&root, &["--output", out_str]);
    assert_eq!(
        generated.code, 0,
        "{}{}",
        generated.stdout, generated.stderr
    );
    assert_eq!(
        generated.stdout,
        format!("wrote {out_shown}/index.md and {out_shown}/manifest.json (5 documents)\n{NONE}")
    );
    let md = fs::read_to_string(out_dir.join("index.md")).unwrap();
    assert!(md.contains(NONE), "{md}");
    let snap_after_gen = snapshot(&out_dir);

    // 3. Verify --check passes and is read-only.
    let up_to_date = index_cmd(&root, &["--output", out_str, "--check"]);
    assert_eq!(up_to_date.code, 0, "{}", up_to_date.stdout);
    assert_eq!(snapshot(&out_dir), snap_after_gen);

    // Different --as-of while still fresh stays byte-identical (no calendar drift).
    let next_day = lore([
        "index".as_ref(),
        root.as_os_str(),
        "--as-of".as_ref(),
        "2026-07-01".as_ref(),
        "--output".as_ref(),
        out_dir.as_os_str(),
        "--check".as_ref(),
    ]);
    assert_eq!(next_day.code, 0, "{}{}", next_day.stdout, next_day.stderr);

    // 4. Modify a document -> --check detects drift on both markdown and manifest.
    let guide = fs::read_to_string(root.join("guide.md")).unwrap();
    fs::write(
        root.join("guide.md"),
        guide.replace("title: Guide", "title: Updated Guide"),
    )
    .unwrap();

    let drifted = index_cmd(&root, &["--output", out_str, "--check"]);
    assert_eq!(drifted.code, 1, "{}", drifted.stdout);
    assert_eq!(
        drifted.stdout,
        format!(
            "{out_shown}/index.md is out of date: 1 document changed.\n\
             {out_shown}/manifest.json is out of date: 1 document changed.\n{NONE}"
        )
    );
    assert_eq!(
        snapshot(&out_dir),
        snap_after_gen,
        "--check must never modify generated outputs"
    );

    // 5. Regenerate -> byte-identical on repeat -> --check passes.
    let regen_one = index_cmd(&root, &["--output", out_str]);
    assert_eq!(regen_one.code, 0, "{}", regen_one.stderr);
    let md_one = fs::read(out_dir.join("index.md")).unwrap();
    let json_one = fs::read(out_dir.join("manifest.json")).unwrap();
    assert!(String::from_utf8_lossy(&md_one).contains("Updated Guide"));

    let regen_two = index_cmd(&root, &["--output", out_str]);
    assert_eq!(regen_two.code, 0);
    assert_eq!(fs::read(out_dir.join("index.md")).unwrap(), md_one);
    assert_eq!(fs::read(out_dir.join("manifest.json")).unwrap(), json_one);

    let rechecked = index_cmd(&root, &["--output", out_str, "--check"]);
    assert_eq!(rechecked.code, 0, "{}", rechecked.stdout);
}

#[test]
fn empty_tree_generates_empty_index_and_manifest() {
    let root = scratch("index-empty");
    write(&root, "lore.yaml", CONFIG);
    let out_dir = scratch("index-empty-out").join("empty");

    let out = index_cmd(&root, &["--output", out_dir.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stdout.contains("manifest.json (0 documents)\n"),
        "{}",
        out.stdout
    );
    let md = fs::read_to_string(out_dir.join("index.md")).unwrap();
    assert!(md.contains(&format!("\n0 documents and 0 files. {NONE}")));
    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["summary"]["documents"], 0);
    assert_eq!(manifest["summary"]["links"], 0);
    assert_eq!(manifest["documents"], serde_json::json!([]));
    assert_eq!(
        index_cmd(&root, &["--output", out_dir.to_str().unwrap(), "--check"]).code,
        0
    );
}

#[test]
fn index_on_two_thousand_clean_documents_is_deterministic_and_fast() {
    let root = scratch("index-bench");
    write(&root, "lore.yaml", CONFIG);
    const DOCS: usize = 2_000;
    const AREAS: usize = 20;
    let mut readme = String::from(
        "---\ntype: doc\ntitle: Bench\ndate: 2026-06-01\nowner: bench\nstatus: active\nsource: generator\nlast_reviewed: 2026-06-01\n---\n\n# Bench\n\n",
    );
    for area in 0..AREAS {
        let _ = writeln!(readme, "- [area {area}](area-{area:02}/doc-{area:04}.md)");
    }
    write(&root, "README.md", readme);
    for i in 0..DOCS {
        let next = (i + 1) % DOCS;
        let path = format!("area-{:02}/doc-{i:04}.md", i % AREAS);
        let next_path = format!("area-{:02}/doc-{next:04}.md", next % AREAS);
        let text = format!(
            "---\ntype: doc\ntitle: Document {i}\ndate: 2026-06-01\nowner: team-{}\nstatus: active\nsource: generator\nlast_reviewed: 2026-06-01\n---\n\n# Document {i}\n\nNext: [doc {next}](../{next_path}).\n",
            i % 7
        );
        write(&root, &path, text);
    }

    let out_dir = scratch("index-bench-out").join("dist");
    let warm = index_cmd(&root, &["--output", out_dir.to_str().unwrap()]);
    assert_eq!(warm.code, 0, "{}{}", warm.stdout, warm.stderr);
    let md_first = fs::read(out_dir.join("index.md")).unwrap();
    let json_first = fs::read(out_dir.join("manifest.json")).unwrap();

    let started = Instant::now();
    let check_run = index_cmd(&root, &["--output", out_dir.to_str().unwrap(), "--check"]);
    let elapsed = started.elapsed();
    assert_eq!(
        check_run.code, 0,
        "{}{}",
        check_run.stdout, check_run.stderr
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "warm index --check on {} docs took {elapsed:?}",
        DOCS + 1
    );

    let second = index_cmd(&root, &["--output", out_dir.to_str().unwrap()]);
    assert_eq!(second.code, 0);
    assert_eq!(fs::read(out_dir.join("index.md")).unwrap(), md_first);
    assert_eq!(fs::read(out_dir.join("manifest.json")).unwrap(), json_first);
}

#[test]
fn directory_format_selection_manifest_override_and_cwd_default() {
    let root = valid_tree("index-dir-select");
    let only_md_dir = scratch("index-dir-only-md").join("out");
    let out = index_cmd(
        &root,
        &[
            "--output",
            only_md_dir.to_str().unwrap(),
            "--format",
            "markdown",
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(only_md_dir.join("index.md").is_file());
    assert!(!only_md_dir.join("manifest.json").exists());

    let only_json_dir = scratch("index-dir-only-json").join("out");
    let out = index_cmd(
        &root,
        &[
            "--output",
            only_json_dir.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(!only_json_dir.join("index.md").exists());
    assert!(only_json_dir.join("manifest.json").is_file());

    // --output DIR --manifest custom.json writes DIR/index.md + custom.json.
    let override_dir = scratch("index-dir-override").join("out");
    let override_manifest = scratch("index-dir-override-m").join("custom-manifest.json");
    let out = index_cmd(
        &root,
        &[
            "--output",
            override_dir.to_str().unwrap(),
            "--manifest",
            override_manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(override_dir.join("index.md").is_file());
    assert!(!override_dir.join("manifest.json").exists());
    assert!(override_manifest.is_file());
    assert_eq!(
        index_cmd(
            &root,
            &[
                "--output",
                override_dir.to_str().unwrap(),
                "--manifest",
                override_manifest.to_str().unwrap(),
                "--check",
            ],
        )
        .code,
        0
    );

    // Default PATH is current working directory.
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(["index", "--as-of", AS_OF, "--format", "json"])
        .current_dir(&root);
    let cwd_out = common::run_lore(&mut cmd);
    assert_eq!(
        cwd_out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&cwd_out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&cwd_out.stdout).unwrap();
    assert_eq!(parsed["schema"], "lore-manifest/v2");
    assert_eq!(parsed["summary"]["documents"], 3);
}

#[cfg(unix)]
#[test]
fn non_utf8_index_arguments_never_panic() {
    use std::os::unix::ffi::OsStringExt;

    let root = valid_tree("index-non-utf8");
    let os = |b: &[u8]| OsString::from_vec(b.to_vec());

    for args in [
        vec![
            os(b"index"),
            root.clone().into(),
            os(b"--format"),
            os(b"js\xffon"),
        ],
        vec![
            os(b"index"),
            root.clone().into(),
            os(b"--as-of"),
            os(b"2026-\xff"),
        ],
        vec![os(b"index"), root.clone().into(), os(b"--\xffflag")],
    ] {
        let out = lore(&args);
        assert_eq!(out.code, 2, "{args:?}: {}", out.stderr);
        assert!(!out.stderr.contains("panicked"), "{args:?}: {}", out.stderr);
        assert!(out.stderr.contains("usage: lore index"), "{}", out.stderr);
    }

    // Missing tree with non-UTF-8 path exits 2 cleanly.
    let missing_tree = root
        .join(std::ffi::OsStr::new("nope"))
        .with_file_name(os(b"tree-\xff"));
    let out = lore([
        os(b"index"),
        missing_tree.into(),
        os(b"--config"),
        root.join("lore.yaml").into(),
    ]);
    assert_eq!(out.code, 2);
    assert!(!out.stderr.contains("panicked"));
    assert!(out.stderr.contains("cannot open tree"), "{}", out.stderr);
}

#[test]
fn non_ascii_paths_render_valid_percent_encoded_links() {
    let root = scratch("index-non-ascii-path");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\nSee [Café](docs/caf%C3%A9.md).\n"),
    );
    write(
        &root,
        "docs/café.md",
        note_reviewed(
            "2026-06-15",
            "# Café Guide\n\nBack to [Home](../README.md).\n",
        ),
    );

    let out_dir = scratch("index-non-ascii-out").join("dist");
    let out_str = out_dir.to_str().unwrap();

    let md = index_cmd(&root, &["--format", "markdown"]);
    assert_eq!(md.code, 0, "{}", md.stderr);
    assert!(
        md.stdout
            .contains("| note | Café Guide | active | [café.md](docs/caf%C3%A9.md) |"),
        "unexpected markdown output:\n{}",
        md.stdout
    );
    assert!(
        !md.stdout.contains("cafÃ©"),
        "mojibake in markdown output:\n{}",
        md.stdout
    );

    let json_out = index_cmd(&root, &["--format", "json"]);
    assert_eq!(json_out.code, 0, "{}", json_out.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&json_out.stdout).expect("valid JSON");
    assert_eq!(parsed["documents"][1]["path"], "docs/café.md");
    assert_eq!(parsed["documents"][1]["title"], "Café Guide");
    assert_eq!(
        parsed["documents"][0]["links_out"],
        serde_json::json!(["docs/café.md"])
    );

    // Generating and immediately checking stays byte-identical and clean.
    let gen = index_cmd(&root, &["--output", out_str]);
    assert_eq!(gen.code, 0, "{}", gen.stderr);
    assert_eq!(
        fs::read_to_string(out_dir.join("index.md")).unwrap(),
        md.stdout.replace("](", "](../../index-non-ascii-path/")
    );
    let check_ok = index_cmd(&root, &["--output", out_str, "--check"]);
    assert_eq!(check_ok.code, 0, "{}{}", check_ok.stdout, check_ok.stderr);
}

#[cfg(unix)]
#[test]
fn symlink_output_targets_are_refused() {
    use std::os::unix::fs::symlink;

    let root = valid_tree("index-symlink-refusal");
    let base = scratch("index-symlink-targets");
    let victim = base.join("victim.txt");
    fs::write(&victim, "keep-me").unwrap();

    // 1. --output symlink to existing file.
    let link_md = base.join("link.md");
    symlink(&victim, &link_md).unwrap();
    let out = index_cmd(&root, &["--output", link_md.to_str().unwrap()]);
    assert_eq!(out.code, 2, "stdout={} stderr={}", out.stdout, out.stderr);
    assert!(out.stdout.is_empty());
    assert!(out.stderr.contains("symbolic link"), "{}", out.stderr);
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep-me");

    // 2. --output dangling symlink.
    let dangling_target = base.join("never-created.md");
    let dangling_link = base.join("dangling.md");
    symlink(&dangling_target, &dangling_link).unwrap();
    let out = index_cmd(&root, &["--output", dangling_link.to_str().unwrap()]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(out.stderr.contains("symbolic link"), "{}", out.stderr);
    assert!(!dangling_target.exists());

    // 3. --manifest symlink to existing file.
    let link_json = base.join("link.json");
    symlink(&victim, &link_json).unwrap();
    let out = index_cmd(&root, &["--manifest", link_json.to_str().unwrap()]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(out.stderr.contains("symbolic link"), "{}", out.stderr);
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep-me");

    // 4. --output symlink directory (with and without trailing slash).
    let real_dir = base.join("real-dir");
    fs::create_dir_all(&real_dir).unwrap();
    let link_dir = base.join("link-dir");
    symlink(&real_dir, &link_dir).unwrap();
    for arg in [
        link_dir.to_str().unwrap().to_string(),
        format!("{}/", link_dir.to_str().unwrap()),
    ] {
        let out = index_cmd(&root, &["--output", &arg]);
        assert_eq!(out.code, 2, "{arg}: {}", out.stderr);
        assert!(
            out.stderr.contains("symbolic link"),
            "{arg}: {}",
            out.stderr
        );
        assert!(!real_dir.join("index.md").exists());
        assert!(!real_dir.join("manifest.json").exists());
    }

    // 5. Real --output directory where manifest.json is a symlink -> refuse with no partial write.
    let partial_dir = base.join("partial-dir");
    fs::create_dir_all(&partial_dir).unwrap();
    symlink(&victim, partial_dir.join("manifest.json")).unwrap();
    let out = index_cmd(&root, &["--output", partial_dir.to_str().unwrap()]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(out.stderr.contains("symbolic link"), "{}", out.stderr);
    assert!(!partial_dir.join("index.md").exists());
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep-me");

    // 6. --check on a symlink target also refuses cleanly.
    let check_out = index_cmd(&root, &["--output", link_md.to_str().unwrap(), "--check"]);
    assert_eq!(check_out.code, 2, "{}", check_out.stderr);
    assert!(check_out.stdout.is_empty());
    assert!(
        check_out.stderr.contains("symbolic link"),
        "{}",
        check_out.stderr
    );
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep-me");

    // 7. Direct library call lore_core::index::check_drift refuses symlink targets too.
    let err = lore_core::index::check_drift(&[(
        lore_core::ArtifactKind::Markdown,
        link_md.clone(),
        "expected".into(),
    )])
    .expect_err("check_drift must refuse symlink target");
    assert!(
        err.to_string().contains("symbolic link"),
        "unexpected error: {err}"
    );
}

/// A document that `allow_paths` leaves out of the privacy search still gives
/// the index its title. A private value in it stops every output before
/// anything is written, and the message names the line, never the value.
#[test]
fn a_private_value_from_a_document_never_goes_into_the_index() {
    let root = valid_tree("index-private-value");
    write(
        &root,
        "lore.yaml",
        format!("{CONFIG}privacy: {{allow_paths: ['private/**']}}\n"),
    );
    let address = format!("jo{}corp.test", '@');
    write(
        &root,
        "private/contact.md",
        format!(
            "---\ntype: doc\ntitle: Write to {address}\ndate: 2026-06-01\nowner: ops-team\n\
             status: active\nsource: handbook\nlast_reviewed: 2026-06-10\n---\n\n\
             ## Mail {address}\n\n[Home](../README.md)\n"
        ),
    );
    write(
        &root,
        "README.md",
        doc("# Home\n\nSee [Guide](guide.md), [[plan]] and [Contact](private/contact.md).\n"),
    );
    let out_dir = scratch("index-private-value-out");
    let target = out_dir.join("site");
    let file = target.join("index.md");
    let calls: [(&[&str], String); 4] = [
        (&["--format", "markdown"], "the index:".to_string()),
        (&["--format", "json"], "the index:".to_string()),
        (&[], "index.md:".to_string()),
        (
            &["--output", file.to_str().unwrap()],
            format!("{}:", shown_path(&file)),
        ),
    ];
    for (extra, place) in calls {
        let out = index_cmd(&root, extra);
        assert_eq!(out.code, 2, "{extra:?}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{extra:?}: {}", out.stdout);
        assert!(out.stderr.contains(&place), "{extra:?}: {}", out.stderr);
        assert!(
            out.stderr
                .contains(": private data (email) from a document"),
            "{extra:?}: {}",
            out.stderr
        );
        assert!(!out.stderr.contains(&address), "{extra:?}: {}", out.stderr);
        assert!(
            !out.stderr.contains("corp.test"),
            "{extra:?}: {}",
            out.stderr
        );
    }
    assert!(!root.join("index.md").exists());
    assert!(!target.exists());
}

/// `--check` reads an output only where writing would put it: a link on the
/// way is refused the same way, and the file behind it is not compared.
#[cfg(unix)]
#[test]
fn a_check_refuses_a_link_on_the_way_as_writing_does() {
    let root = valid_tree("index-check-link-on-the-way");
    let elsewhere = scratch("index-check-link-on-the-way-elsewhere");
    write(&elsewhere, "index.md", "hand-written\n");
    std::os::unix::fs::symlink(&elsewhere, root.join("out")).unwrap();
    let target = root.join("out/index.md");
    let out = index_cmd(&root, &["--output", target.to_str().unwrap(), "--check"]);
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    let refused = format!(
        "refusing to write through symbolic link {}",
        shown_path(&root.join("out"))
    );
    assert!(out.stderr.contains(&refused), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert_eq!(
        fs::read_to_string(elsewhere.join("index.md")).unwrap(),
        "hand-written\n"
    );
}
