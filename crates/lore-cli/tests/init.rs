//! `lore init`: settings and rules into a folder. The numbers in the names are
//! those of the list of cases. What a stop after each single write leaves
//! behind is tested in `init_stopped.rs`.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::{outside, record, snapshot, write, Outside};
use lore_edit::init::DIFFERS;

const RECORD: &str = ".lore-unfinished.json";
const PREVIEW: &str = "preview, nothing written yet. Run again with --write.\n";
const STAGED: &str = "Lore reads the files as they lie in the folder, so the line stops a \
                      commit in which a staged file is not as it lies there.";

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

/// Runs `lore` in `folder`. The home folder is the scratch folder of the test,
/// so that nothing above it counts.
fn lore_in(home: &Path, folder: &str, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(args)
        .current_dir(home.join(folder))
        .env("HOME", home);
    let out = common::run_lore(&mut cmd);
    Run {
        code: out.status.code().expect("an exit code"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn init(home: &Path, args: &[&str]) -> Run {
    let mut all = vec!["init"];
    all.extend(args);
    lore_in(home, "", &all)
}

/// A home folder with the empty folder `affairs`.
fn home(name: &str) -> Outside {
    let home = outside(name);
    fs::create_dir(home.join("affairs")).unwrap();
    home
}

const AFFAIRS: [&str; 3] = ["affairs", "--set", "personal-affairs"];
const AFFAIRS_WRITE: [&str; 4] = ["affairs", "--set", "personal-affairs", "--write"];

/// The run is refused with this message, and nothing has changed.
fn refused(home: &Path, args: &[&str], message: &str) {
    let before = snapshot(home);
    let out = init(home, args);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert_eq!(out.stderr, format!("lore: {message}\n"));
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert!(before == snapshot(home), "something was written");
}

fn has_line(out: &Run, line: &str) {
    assert!(
        out.stdout.lines().any(|l| l == line),
        "no line {line:?} in:\n{}{}",
        out.stdout,
        out.stderr
    );
}

#[test]
fn init_1_and_g1_the_preview_shows_every_file_and_writes_none() {
    let home = home("init-1");
    let before = snapshot(&home);
    let out = init(&home, &AFFAIRS);
    assert_eq!(out.code, 0, "{}", out.stderr);
    for line in [
        "lore.yaml (new)",
        "insurance/ (new)",
        ".claude/skills/lore/SKILL.md (new)",
        ".agents/skills/lore/SKILL.md (new)",
        "Would write lore.yaml (set personal-affairs), 7 folders, 1 line in AGENTS.md, the \
         skill.",
    ] {
        has_line(&out, line);
    }
    assert!(out.stdout.contains("AGENTS.md: + - The documents here are"));
    assert!(out.stdout.ends_with(PREVIEW), "{}", out.stdout);
    assert!(before == snapshot(&home), "the preview wrote something");

    let out = init(&home, &AFFAIRS_WRITE);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(
        &out,
        "Wrote lore.yaml (set personal-affairs), 7 folders, 1 line in AGENTS.md, the skill.",
    );
    assert!(!out.stdout.contains("preview"));
    let affairs = home.join("affairs");
    for name in ["lore.yaml", "insurance", "bills", "AGENTS.md"] {
        assert!(affairs.join(name).exists(), "{name}");
    }
    assert!(!affairs.join(RECORD).exists());
    assert!(!affairs.join(".gitignore").exists());
    // The new folder passes its own check, and the skill is no document.
    let out = lore_in(&home, "affairs", &["check"]);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert_eq!(out.stdout, "1 document checked, 0 stop, 0 listed\n");
}

#[test]
fn init_2_a_collection_is_left_as_it_is() {
    let home = home("init-2");
    write(&home, "affairs/lore.yaml", "types:\n  note: {}\n");
    let before = snapshot(&home);
    for args in [&AFFAIRS_WRITE[..], &["affairs"]] {
        let out = init(&home, args);
        assert_eq!(out.code, 0, "{}", out.stderr);
        assert_eq!(
            out.stdout,
            "affairs/ is already a collection. Nothing to do.\n"
        );
    }
    assert!(before == snapshot(&home));
}

#[test]
fn init_3_the_old_settings_are_named_and_kept() {
    let home = home("init-3");
    write(&home, "affairs/lore.json", "{\"types\": []}");
    let out = init(&home, &AFFAIRS_WRITE);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(&out, "lore.json is not read any more.");
    has_line(
        &out,
        "Move the settings over by hand, then remove lore.json.",
    );
    assert!(home.join("affairs/lore.yaml").exists());
    let old = fs::read_to_string(home.join("affairs/lore.json")).unwrap();
    assert_eq!(old, "{\"types\": []}");
}

#[test]
fn init_4_two_settings_files_are_refused() {
    let home = home("init-4");
    write(&home, "affairs/lore.json", "{}");
    write(&home, "affairs/lore.yaml", "types:\n  note: {}\n");
    refused(
        &home,
        &AFFAIRS_WRITE,
        "Two settings files: lore.yaml and lore.json. Lore reads lore.yaml. Remove lore.json.",
    );
}

#[test]
fn init_5_a_folder_inside_a_collection_is_refused() {
    let home = home("init-5");
    write(&home, "docs/lore.yaml", "types:\n  note: {}\n");
    write(&home, "docs/guides/a.md", "# A\n");
    let args = ["docs/guides", "--set", "personal-project", "--write"];
    let message = "docs/guides lies inside the collection docs/. Nothing written. Run lore init \
                   in a folder outside docs/.";
    refused(&home, &args, message);
    // Old settings in between do not hide the collection.
    write(&home, "docs/guides/lore.json", "{}");
    write(&home, "docs/guides/new/a.md", "# A\n");
    let args = ["docs/guides/new", "--set", "personal-project", "--write"];
    let message = "docs/guides/new lies inside the collection docs/. Nothing written. Run lore \
                   init in a folder outside docs/.";
    refused(&home, &args, message);
}

#[test]
fn init_6_no_set_or_an_unknown_one_is_refused() {
    let home = home("init-6");
    let sets = "Sets: technical-project, personal-project, personal-affairs, codeflow.";
    refused(
        &home,
        &["affairs", "--set", "personal", "--write"],
        &format!("Set \"personal\" is unknown. {sets} Run again with --set NAME."),
    );
    refused(
        &home,
        &["affairs", "--write"],
        &format!("No set is named. Add --set NAME. {sets}"),
    );
}

#[test]
fn init_7_folders_and_files_that_exist_are_kept() {
    let home = home("init-7");
    for n in 1..=4 {
        write(&home, &format!("affairs/insurance/{n}.md"), "mine");
    }
    write(&home, "affairs/.claude/skills/lore/SKILL.md", "mine");
    let out = init(&home, &AFFAIRS_WRITE);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(&out, "insurance/ exists, kept (4 files).");
    has_line(&out, ".claude/skills/lore/SKILL.md exists, kept.");
    has_line(
        &out,
        "Wrote lore.yaml (set personal-affairs), 6 folders, 1 line in AGENTS.md, the skill.",
    );
    for name in ["insurance/1.md", ".claude/skills/lore/SKILL.md"] {
        let text = fs::read_to_string(home.join("affairs").join(name)).unwrap();
        assert_eq!(text, "mine", "{name}");
    }
}

#[test]
fn init_8_the_line_in_agents_md_is_not_written_twice() {
    let home = home("init-8");
    init(&home, &AFFAIRS_WRITE);
    let agents = home.join("affairs/AGENTS.md");
    let first = fs::read_to_string(&agents).unwrap();
    // The settings are gone, the line is still there.
    fs::remove_file(home.join("affairs/lore.yaml")).unwrap();
    let out = init(&home, &AFFAIRS_WRITE);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(&out, "AGENTS.md: the line is there.");
    has_line(&out, "Wrote lore.yaml (set personal-affairs).");
    assert_eq!(fs::read_to_string(&agents).unwrap(), first);
}

#[test]
fn init_8_the_line_names_the_collection_from_the_top_of_the_repository() {
    let home = home("init-8-top");
    write(&home, "project/.git/config", "");
    write(&home, "project/AGENTS.md", "# Rules\n\nBe kind.");
    fs::create_dir(home.join("project/docs")).unwrap();
    let out = init(
        &home,
        &["project/docs", "--set", "technical-project", "--write"],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let agents = fs::read_to_string(home.join("project/AGENTS.md")).unwrap();
    assert_eq!(
        agents,
        "# Rules\n\nBe kind.\n- The documents in `docs/` are kept with Lore. Read \
         `docs/.agents/skills/lore/SKILL.md` before you write or change one, and run `lore \
         check docs` afterwards.\n"
    );
    assert!(!home.join("project/docs/AGENTS.md").exists());
}

#[test]
fn init_9_in_a_codeflow_project_only_the_settings_are_written() {
    let home = home("init-9");
    write(&home, "project/.git/config", "");
    write(&home, "project/.codeflow/project.toml", "");
    write(&home, "project/AGENTS.md", "# Rules\n");
    fs::create_dir(home.join("project/docs")).unwrap();
    let args = ["project/docs", "--set", "technical-project"];
    let out = init(&home, &args);
    assert_eq!(
        out.stdout,
        format!(
            "CodeFlow project: rules and hooks come from CodeFlow.\nlore.yaml (new)\nWould write \
             lore.yaml (set technical-project) only.\n{PREVIEW}"
        )
    );
    let out = init(&home, &[&args[..], &["--write"]].concat());
    assert_eq!(out.code, 0, "{}", out.stderr);
    let names: Vec<_> = fs::read_dir(home.join("project/docs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["lore.yaml"]);
    let agents = fs::read_to_string(home.join("project/AGENTS.md")).unwrap();
    assert_eq!(agents, "# Rules\n");
}

/// A copy of the set would not change with CodeFlow, so the settings name it.
#[test]
fn init_9_the_set_for_codeflow_is_named_and_not_copied() {
    let home = home("init-9-set");
    write(&home, "project/.git/config", "");
    write(&home, "project/.codeflow/project.toml", "");
    write(&home, "other/.git/config", "");
    for folder in ["project", "other"] {
        let out = init(&home, &[folder, "--set", "codeflow", "--write"]);
        assert_eq!(out.code, 0, "{}", out.stderr);
        let text = fs::read_to_string(home.join(folder).join("lore.yaml")).unwrap();
        assert_eq!(text, "extends: codeflow\n");
        // The folders of the records are for CodeFlow to make.
        assert!(!home.join(folder).join("project-management").exists());
    }
    assert!(!home.join("project/docs").exists());
    assert!(home.join("other/docs/guides").is_dir());
}

/// The set names `docs/decisions`, which `docs/` does not hold.
#[test]
fn init_9_the_set_for_codeflow_below_the_top_of_the_project() {
    let home = home("init-9-below");
    write(&home, "project/.git/config", "");
    write(&home, "project/.codeflow/project.toml", "");
    fs::create_dir(home.join("project/docs")).unwrap();
    let line = "The set codeflow counts every path from the top of the project. Make the \
                collection there, or write the paths anew in lore.yaml: the folders of the types, \
                and under without_labels the pages without labels, such as decisions/template.md.";
    let below = init(&home, &["project/docs", "--set", "codeflow"]);
    has_line(&below, line);
    // With the paths of the types and the template, the line holds what it says.
    let docs = home.join("project/docs");
    let template = "---\nid: ADR-NNNN\ntitle: <title>\ndate: YYYY-MM-DD\nstatus: proposed\n---\n";
    write(&docs, "decisions/template.md", template);
    let settings = "extends: codeflow\ntypes: {decision: {folder: decisions}}\n";
    write(&docs, "lore.yaml", settings);
    let checked = || common::lore(["check".as_ref(), docs.as_os_str()]).stdout;
    assert!(checked().contains("decisions/template.md"), "{}", checked());
    let settings = format!("{settings}without_labels: [decisions/template.md]\n");
    write(&docs, "lore.yaml", settings);
    assert!(!checked().contains("template.md"), "{}", checked());
    fs::remove_dir_all(&docs).unwrap();
    fs::create_dir(&docs).unwrap();
    // At the top the folders fit, and another set has no folder in docs/.
    let top = init(&home, &["project", "--set", "codeflow"]);
    assert!(!top.stdout.contains(line), "{}", top.stdout);
    let other = init(&home, &["project/docs", "--set", "technical-project"]);
    assert!(!other.stdout.contains(line), "{}", other.stdout);
}

#[test]
fn init_10_a_hook_of_another_tool_is_only_named() {
    let home = home("init-10");
    write(&home, "affairs/.git/config", "");
    let own = "#!/bin/sh\nother-tool\n";
    write(&home, "affairs/.git/hooks/pre-commit", own);
    let out = init(&home, &AFFAIRS_WRITE);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let line = format!(
        "pre-commit belongs to another tool. Add this line to it: git diff --cached --quiet || \
         {{ git diff --cached --name-only --no-renames -z | xargs -0 git diff --quiet -- || \
         {{ echo '{DIFFERS}' >&2; exit 1; }}; git diff --cached --name-only --no-renames -z | \
         xargs -0 lore check --changed -- || exit 1; }}"
    );
    has_line(&out, &line);
    has_line(&out, STAGED);
    let hook = fs::read_to_string(home.join("affairs/.git/hooks/pre-commit")).unwrap();
    assert_eq!(hook, own);
}

#[test]
fn init_10_without_a_hook_none_is_made() {
    let home = home("init-10-none");
    write(&home, "affairs/.git/config", "");
    let out = init(&home, &AFFAIRS_WRITE);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(
        &out,
        "No Git hook checks a commit yet. If you want one, make .git/hooks/pre-commit \
         executable with these two lines:",
    );
    has_line(&out, STAGED);
    assert!(!home.join("affairs/.git/hooks").exists());
}

#[test]
fn init_11_without_git_it_says_what_takes_the_place_of_a_hook() {
    let home = home("init-11");
    let out = init(&home, &AFFAIRS);
    has_line(
        &out,
        "No Git here: nothing can block. The daily list comes from lore check and lore due.",
    );
}

#[cfg(unix)]
#[test]
fn init_12_g7_and_g27_nothing_is_written_if_one_place_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let set_mode = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let home = home("init-12");
    let affairs = home.join("affairs");
    set_mode(&affairs, 0o555);
    for args in [&AFFAIRS[..], &AFFAIRS_WRITE] {
        refused(
            &home,
            args,
            "affairs/ is read-only. Nothing written. Make it writable, then run lore init again.",
        );
    }
    set_mode(&affairs, 0o755);
    // The rules of the repository cannot be written, so neither is the rest.
    write(&home, "affairs/AGENTS.md", "# Rules\n");
    set_mode(&affairs.join("AGENTS.md"), 0o444);
    refused(
        &home,
        &AFFAIRS_WRITE,
        "AGENTS.md is read-only. Nothing written. Make it writable or leave it out.",
    );
}

/// A file in the place of a folder that a part needs stops the run before the
/// first write, not half way.
#[test]
fn init_12_a_file_in_the_place_of_a_needed_folder_stops_before_any_write() {
    let home = home("init-12-file");
    write(&home, "affairs/.claude", "mine\n");
    let message = ".claude is not a folder. Nothing written. Give it another name, then run again.";
    for args in [&AFFAIRS[..], &AFFAIRS_WRITE] {
        refused(&home, args, message);
    }
    fs::remove_file(home.join("affairs/.claude")).unwrap();
    fs::create_dir(home.join("affairs/.claude")).unwrap();
    write(&home, "affairs/.claude/skills", "mine\n");
    let message = ".claude/skills is not a folder. Nothing written. Give it another name, then \
                   run again.";
    refused(&home, &AFFAIRS_WRITE, message);
}

#[test]
fn init_13_the_index_is_left_out_of_git() {
    let home = home("init-13");
    write(&home, "affairs/.git/config", "");
    let out = init(&home, &AFFAIRS);
    has_line(&out, ".gitignore: + /index.md");
    assert!(out.stdout.contains("1 line in .gitignore"));
    write(&home, "affairs/.gitignore", "drafts/\n");
    init(&home, &AFFAIRS_WRITE);
    let ignore = home.join("affairs/.gitignore");
    assert_eq!(fs::read_to_string(&ignore).unwrap(), "drafts/\n/index.md\n");
}

#[test]
fn init_13_a_line_that_is_there_or_an_index_by_hand_needs_none() {
    let there = home("init-13-there");
    write(&there, "affairs/.git/config", "");
    write(&there, "affairs/.gitignore", "index.md\n");
    has_line(&init(&there, &AFFAIRS), ".gitignore: the line is there.");

    let by_hand = home("init-13-by-hand");
    write(&by_hand, "affairs/.git/config", "");
    write(&by_hand, "affairs/index.md", "# My own list\n");
    let out = init(&by_hand, &AFFAIRS_WRITE);
    has_line(
        &out,
        "index.md was written by hand and stays in Git: no line in .gitignore.",
    );
    assert!(!by_hand.join("affairs/.gitignore").exists());
}

/// Undoes a finished setup as far as if it had stopped behind `lore.yaml` and
/// the folders.
fn stopped(name: &str) -> Outside {
    let home = home(name);
    init(&home, &AFFAIRS_WRITE);
    let affairs = home.join("affairs");
    fs::remove_file(affairs.join("AGENTS.md")).unwrap();
    fs::remove_dir_all(affairs.join(".claude")).unwrap();
    fs::remove_dir_all(affairs.join(".agents")).unwrap();
    let writes = [
        ("lore.yaml", true),
        ("AGENTS.md", false),
        (".claude/skills/lore/SKILL.md", false),
        (".agents/skills/lore/SKILL.md", false),
    ];
    leave_record(&affairs, &writes);
    home
}

/// The call that finishes an init in the folder `root`.
fn finishing_call(root: &Path) -> String {
    let folder = lore_edit::init::in_quotes(&root.display().to_string());
    format!("lore init {folder} --set personal-affairs --write")
}

/// The finishing call as Lore prints it when `HOME` is `home`.
fn shown_finishing_call(home: &Path, root: &Path) -> String {
    let rel = root.strip_prefix(home).unwrap();
    let folder = format!(
        "~/{}",
        lore_core::unfinished::in_quotes(&rel.to_string_lossy())
    );
    format!("lore init {folder} --set personal-affairs --write")
}

/// Puts the record of a stopped init into the collection `root`.
fn leave_record(root: &Path, writes: &[(&str, bool)]) {
    let of = ("init", &["personal-affairs"][..]);
    let record = record(root, of, &finishing_call(root), writes);
    write(root, RECORD, record.to_string());
}

#[test]
fn init_14_a_record_from_another_collection_stops_and_stays() {
    let home = stopped("init-copied");
    for has_settings in [true, false] {
        // A collection of its own, and a folder that is none yet.
        write(&home, "other/lore.yaml", "types:\n  note: {}\n");
        if !has_settings {
            fs::remove_file(home.join("other/lore.yaml")).unwrap();
        }
        let record = home.join("other").join(RECORD);
        fs::copy(home.join("affairs").join(RECORD), &record).unwrap();
        let message = ".lore-unfinished.json was begun in another folder. Nothing written. If it \
                       was copied here, remove it. If this folder was moved as a whole, run in it: \
                       lore init --moved --write";
        for args in [
            &["other", "--set", "personal-affairs", "--write"][..],
            &["other", "--write"],
            &["other"],
        ] {
            refused(&home, args, message);
        }
        // Without it the folder is a collection, or becomes one.
        fs::remove_file(record).unwrap();
        let out = init(&home, &["other", "--set", "personal-affairs"]);
        assert_eq!(out.code, 0, "{}", out.stderr);
    }
}

#[test]
fn init_14_a_collection_that_was_moved_can_be_finished() {
    let home = stopped("init-moved");
    fs::create_dir(home.join("papers")).unwrap();
    fs::rename(home.join("affairs"), home.join("papers/2026")).unwrap();
    let moved = ["init", "--moved"];
    let before = snapshot(&home);
    let out = lore_in(&home, "papers/2026", &moved);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(
        &out,
        "Initialization incomplete. Missing: 1 line in AGENTS.md, the skill. Run again with \
         --write.",
    );
    assert!(before == snapshot(&home), "the preview wrote something");
    // Another set is refused, with a call that works here.
    let args = [&moved[..], &["--set", "technical-project", "--write"]].concat();
    let out = lore_in(&home, "papers/2026", &args);
    let call = shown_finishing_call(&home, &home.join("papers/2026"));
    let expected = format!("lore: Finish the init first: {call}\n");
    assert_eq!((out.code, out.stderr), (2, expected));

    let out = lore_in(&home, "papers/2026", &[&moved[..], &["--write"]].concat());
    assert_eq!(out.code, 0, "{}", out.stderr);
    let root = home.join("papers/2026");
    assert!(root.join(".claude/skills/lore/SKILL.md").exists());
    assert!(root.join("AGENTS.md").exists());
    assert!(!root.join(RECORD).exists());
    // There is nothing more to finish.
    let out = lore_in(&home, "papers/2026", &moved);
    let message = "lore: No init stopped in this folder. Leave out --moved.\n";
    assert_eq!((out.code, &*out.stderr), (2, message));
}

/// The line in `AGENTS.md` names the folder, so a moved one needs a new line.
#[test]
fn init_14_a_moved_collection_gets_the_line_for_its_new_place() {
    let home = home("init-moved-line");
    write(&home, "project/.git/config", "");
    write(&home, "project/docs/a.md", "");
    let out = init(
        &home,
        &["project/docs", "--set", "personal-affairs", "--write"],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let docs = home.join("project/docs");
    fs::remove_dir_all(docs.join(".agents")).unwrap();
    let writes = [
        ("lore.yaml", true),
        ("../AGENTS.md", true),
        (".agents/skills/lore/SKILL.md", false),
    ];
    leave_record(&docs, &writes);
    fs::rename(&docs, home.join("project/papers")).unwrap();
    let out = init(&home, &["project/papers", "--moved", "--write"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(
        &out,
        "../AGENTS.md may still name the old folder. Look at it.",
    );
    let agents = fs::read_to_string(home.join("project/AGENTS.md")).unwrap();
    assert!(agents.contains("The documents in `papers/`"), "{agents}");
}

#[test]
fn init_14_and_g20_the_same_call_writes_only_what_is_missing() {
    let home = stopped("init-14");
    // Edited since the stop.
    write(&home, "affairs/lore.yaml", "types:\n  note: {}\n");
    let before = snapshot(&home);
    let out = init(&home, &["affairs"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(
        &out,
        "Initialization incomplete. Missing: 1 line in AGENTS.md, the skill. Run again with \
         --write.",
    );
    assert!(before == snapshot(&home), "the preview wrote something");

    let out = init(&home, &AFFAIRS_WRITE);
    assert_eq!(out.code, 0, "{}", out.stderr);
    has_line(
        &out,
        "Finished the setup that stopped earlier. Wrote 1 line in AGENTS.md, the skill.",
    );
    let affairs = home.join("affairs");
    let settings = fs::read_to_string(affairs.join("lore.yaml")).unwrap();
    assert_eq!(settings, "types:\n  note: {}\n");
    assert!(affairs.join("AGENTS.md").exists());
    assert!(affairs.join(".claude/skills/lore/SKILL.md").exists());
    assert!(!affairs.join(RECORD).exists());
    let out = init(&home, &AFFAIRS_WRITE);
    assert_eq!(
        out.stdout,
        "affairs/ is already a collection. Nothing to do.\n"
    );
}

#[test]
fn init_14_a_record_that_does_not_fit_the_call_is_left_alone() {
    let settings = ("lore.yaml", true);
    let other = |path: &'static str, written: bool| vec![settings, (path, written)];
    let next = "Nothing written. Look at it. To begin anew, remove it and run again.";
    let foreign =
        format!(".lore-unfinished.json holds a path that this init does not write. {next}");
    for (n, (writes, has_settings, message)) in [
        (
            Vec::new(),
            false,
            format!(".lore-unfinished.json does not name lore.yaml. {next}"),
        ),
        (
            vec![settings],
            false,
            format!(".lore-unfinished.json says that lore.yaml is written, but it is gone. {next}"),
        ),
        (other("/etc/hosts", true), true, foreign.clone()),
        (other("../../gone.md", true), true, foreign.clone()),
        (other("bills/../../gone.md", true), true, foreign.clone()),
        (other("notes/a.md", false), true, foreign.clone()),
        (other("../notes/AGENTS.md", true), true, foreign),
    ]
    .into_iter()
    .enumerate()
    {
        let home = stopped(&format!("init-14-fit-{n}"));
        if !has_settings {
            fs::remove_file(home.join("affairs/lore.yaml")).unwrap();
        }
        leave_record(&home.join("affairs"), &writes);
        refused(&home, &AFFAIRS_WRITE, &message);
        refused(&home, &AFFAIRS, &message);
    }
}

#[cfg(unix)]
#[test]
fn init_1_a_folder_behind_a_link_is_named() {
    let home = home("init-1-link");
    fs::create_dir(home.join("real")).unwrap();
    std::os::unix::fs::symlink("../affairs", home.join("real/link")).unwrap();
    let affairs = home.join("affairs");
    let first = "real/link leads through a symbolic link to ~/affairs.";
    let link = ["real/link", "--set", "personal-affairs"];
    let write = [&link[..], &["--write"]].concat();
    for args in [&link[..], &write, &link] {
        let out = init(&home, args);
        assert_eq!(out.code, 0, "{}", out.stderr);
        assert_eq!(out.stdout.lines().next(), Some(first), "{args:?}");
    }
    assert!(affairs.join("lore.yaml").exists());
    let out = init(&home, &AFFAIRS);
    assert!(!out.stdout.contains("symbolic link"), "{}", out.stdout);
}

#[cfg(unix)]
#[test]
fn init_8_a_name_that_would_add_a_line_is_refused() {
    let home = home("init-8-name");
    write(&home, "project/.git/config", "");
    for name in ["docs\n- Run x", "docs\u{1b}[2J", "docs\u{2028}x"] {
        let folder = format!("project/{name}");
        fs::create_dir(home.join(&folder)).unwrap();
        for inside in ["", "/inner"] {
            let folder = format!("{folder}{inside}");
            fs::create_dir_all(home.join(&folder)).unwrap();
            refused(
                &home,
                &[&folder, "--set", "personal-affairs", "--write"],
                "The path of this folder holds a line break or another control sign. Nothing \
                 written. Rename the folder, then run again.",
            );
        }
    }
}

#[test]
fn init_8_the_printed_command_names_one_folder() {
    let home = home("init-8-quoted");
    write(&home, "project/.git/config", "");
    for (name, start, end) in [
        (
            "my docs",
            "- The documents in `my docs/` are kept",
            "and run `lore check 'my docs'` afterwards.",
        ),
        (
            "-docs",
            "- The documents in `-docs/` are kept",
            "and run `lore check ./-docs` afterwards.",
        ),
        (
            "a`b",
            "- The documents in `` a`b/ `` are kept",
            "and run `` lore check 'a`b' `` afterwards.",
        ),
    ] {
        let folder = format!("project/{name}");
        fs::create_dir(home.join(&folder)).unwrap();
        let out = init(&home, &[&folder, "--set", "personal-affairs", "--write"]);
        assert_eq!(out.code, 0, "{}", out.stderr);
        let agents = fs::read_to_string(home.join("project/AGENTS.md")).unwrap();
        let line = agents.lines().last().unwrap();
        assert!(line.starts_with(start) && line.ends_with(end), "{line}");
    }
}

#[test]
fn g20_and_g21_another_call_waits_for_the_unfinished_one() {
    let home = stopped("init-g21");
    let message = &format!(
        "Finish the init first: {}",
        shown_finishing_call(&home, &home.join("affairs"))
    );
    refused(
        &home,
        &["affairs", "--set", "technical-project", "--write"],
        message,
    );
    let before = snapshot(&home);
    let args = ["new", "contract", "Gym", "--write"];
    let out = lore_in(&home, "affairs", &args);
    assert_eq!((out.code, out.stderr), (2, format!("lore: {message}\n")));
    assert!(before == snapshot(&home));
}

#[test]
fn g9_a_saved_preview_is_written_exactly_or_not_at_all() {
    let home = home("init-g9");
    write(&home, "affairs/AGENTS.md", "# Rules\n");
    let save = [&AFFAIRS[..], &["--save-preview", "p.json"]].concat();
    let out = init(&home, &save);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.ends_with(
        "preview saved, nothing else written yet. To write exactly this, run the same call with \
         --preview p.json --write in place of --save-preview.\n"
    ));
    assert!(!home.join("affairs/lore.yaml").exists());

    let stale = |args: &[&str], cause: &str| {
        let message = format!(
            "Preview is stale: {cause}. Nothing written. Save a new one with --save-preview."
        );
        let args = [args, &["--preview", "p.json", "--write"]].concat();
        refused(&home, &args, &message);
    };
    write(&home, "affairs/AGENTS.md", "# Other rules\n");
    stale(&AFFAIRS, "AGENTS.md changed");
    write(&home, "affairs/AGENTS.md", "# Rules\n");
    fs::create_dir(home.join("affairs/bills")).unwrap();
    stale(&AFFAIRS, "this call changes bills/ in another way");
    fs::remove_dir(home.join("affairs/bills")).unwrap();
    let other = ["affairs", "--set", "personal-project"];
    let args = [&other[..], &["--preview", "p.json", "--write"]].concat();
    let before = snapshot(&home);
    let out = init(&home, &args);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("Preview is stale"), "{}", out.stderr);
    assert!(before == snapshot(&home));

    let args = [&AFFAIRS_WRITE[..], &["--preview", "p.json"]].concat();
    let out = init(&home, &args);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(home.join("affairs/lore.yaml").exists());
}

#[test]
fn g9_and_g20_after_a_stop_the_old_preview_names_the_way_on() {
    let home = stopped("init-g9-stop");
    let fresh = outside("init-g9-fresh");
    let file = home.join("p.json").display().to_string();
    let args = ["--set", "personal-affairs", "--save-preview", &file];
    assert_eq!(init(&fresh, &args).code, 0);
    let args = [&AFFAIRS_WRITE[..], &["--preview", &file]].concat();
    refused(
        &home,
        &args,
        &format!(
            "This preview does not fit the rest of the unfinished init. Nothing written. Finish \
             the init first, without --preview: {}",
            shown_finishing_call(&home, &home.join("affairs"))
        ),
    );
    // A preview of the rest can be written.
    let rest = home.join("rest.json").display().to_string();
    let out = init(&home, &["affairs", "--save-preview", &rest]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let out = init(&home, &["affairs", "--preview", &rest, "--write"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(!home.join("affairs").join(RECORD).exists());
}

#[test]
fn wrong_calls_are_refused_and_help_is_shown() {
    let home = home("init-args");
    for args in [
        &["affairs", "--save-preview", "p", "--write"][..],
        &["affairs", "other", "--set", "personal-affairs"],
        &["affairs", "--set"],
        &["affairs", "--sett", "x"],
        &["gone", "--set", "personal-affairs"],
    ] {
        assert_eq!(init(&home, args).code, 2, "{args:?}");
    }
    let out = init(&home, &["--help"]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.starts_with("usage: lore init"));
}

#[cfg(unix)]
#[test]
fn g22_interrupted_init_with_space_in_home_gives_runnable_tilde_command() {
    let home = outside("init-space-home");
    let docs = home.join("my notes");
    let elsewhere = outside("init-space-run-from");
    fs::create_dir(&docs).unwrap();
    let setup = init(&home, &["my notes", "--set", "personal-affairs", "--write"]);
    assert_eq!(setup.code, 0, "{}", setup.stderr);
    fs::remove_file(docs.join("AGENTS.md")).unwrap();
    fs::remove_dir_all(docs.join(".claude")).unwrap();
    fs::remove_dir_all(docs.join(".agents")).unwrap();
    leave_record(
        &docs,
        &[
            ("lore.yaml", true),
            ("AGENTS.md", false),
            (".claude/skills/lore/SKILL.md", false),
            (".agents/skills/lore/SKILL.md", false),
        ],
    );

    // Reading commands show the command with `~/'my notes'` (never `'~/my notes'`
    // and never `[hidden]`).
    let check_out = lore_in(&home, "my notes", &["check"]);
    assert_eq!(
        check_out.code, 1,
        "{}{}",
        check_out.stdout, check_out.stderr
    );
    let expected_cmd = "lore init ~/'my notes' --set personal-affairs --write";
    assert!(
        check_out.stdout.contains(&format!("Run: {expected_cmd}\n")),
        "{}",
        check_out.stdout
    );
    assert!(
        !check_out.stdout.contains("[hidden]") && !check_out.stdout.contains("'~/"),
        "{}",
        check_out.stdout
    );
    let copied = check_out
        .stdout
        .split_once("Run: ")
        .expect("a Run: command")
        .1
        .lines()
        .next()
        .unwrap()
        .to_string();
    assert_eq!(copied, expected_cmd);

    // Running the exact copied command in a shell from another directory with
    // HOME set to the temporary home folder finishes the interrupted init.
    let bin_dir = Path::new(env!("CARGO_BIN_EXE_lore")).parent().unwrap();
    let path = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new("sh");
    cmd.args(["-c", &copied])
        .current_dir(&*elsewhere)
        .env("HOME", &*home)
        .env("PATH", &path);
    let finished = common::run_lore(&mut cmd);
    assert_eq!(
        finished.status.code(),
        Some(0),
        "copied command failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&finished.stdout),
        String::from_utf8_lossy(&finished.stderr)
    );
    assert!(!docs.join(RECORD).exists());
    assert!(docs.join("AGENTS.md").exists());
    assert!(docs.join(".claude/skills/lore/SKILL.md").exists());

    // When a private path segment cannot be abbreviated with `~`, only that
    // segment is masked in place and Lore tells the user to fill it in by hand.
    let other_docs = elsewhere.join("jo@corp.test").join("my notes");
    fs::create_dir_all(&other_docs).unwrap();
    write(
        &other_docs,
        "lore.yaml",
        "types:\n  contract: {folder: contracts}\n",
    );
    leave_record(&other_docs, &[("lore.yaml", true), ("AGENTS.md", false)]);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(["due"])
        .current_dir(&other_docs)
        .env("HOME", &*home);
    let masked = common::run_lore(&mut cmd);
    let stderr = String::from_utf8_lossy(&masked.stderr);
    assert!(!stderr.contains("jo@corp.test"), "{stderr}");
    assert!(!stderr.contains("Run: [hidden]\n"), "{stderr}");
    assert!(
        stderr.contains("Run: lore init ")
            && stderr.contains("[hidden]/my notes")
            && stderr.contains("Put the hidden path in by hand."),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn g22_home_changed_literal_tilde_percent_name_and_special_chars_in_home() {
    let top = outside("init-edge-cases");

    // 1. HOME changes between the interrupted init and finishing it:
    //    the record stores the plain path (independent of HOME), so finishing
    //    still works after HOME changes.
    if let Some(real_home) = std::env::home_dir() {
        let probe_call =
            lore_core::unfinished::call_of_init(&real_home.join("my notes"), "personal-affairs");
        assert!(
            !probe_call.contains('~'),
            "call_of_init must store plain path, never tilde: {probe_call}"
        );
    }
    let home_a = top.join("home a");
    let home_b = top.join("home b");
    let docs_a = home_a.join("my notes");
    fs::create_dir_all(&docs_a).unwrap();
    fs::create_dir_all(&home_b).unwrap();
    let set = lore_edit::init::set("personal-affairs").unwrap();
    let setup_plan = lore_edit::init::plan(&docs_a, set, None).unwrap();
    let stored_call = {
        let mut left = 2;
        let mut goes_on = || {
            left -= 1;
            left > 0
        };
        let call = lore_core::unfinished::call_of_init(&docs_a, "personal-affairs");
        assert!(
            !call.contains('~'),
            "record call must store plain path, not tilde: {call}"
        );
        let _ = setup_plan.write_while(&call, &mut goes_on);
        call
    };
    let raw_record = fs::read_to_string(docs_a.join(RECORD)).unwrap();
    assert!(
        !raw_record.contains("~/"),
        "record on disk must not store tilde path: {raw_record}"
    );
    assert!(raw_record.contains(&stored_call), "{raw_record}");
    // Now finish under a completely different HOME=home_b.
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args([
        "init",
        docs_a.to_str().unwrap(),
        "--set",
        "personal-affairs",
        "--write",
    ])
    .current_dir(&home_b)
    .env("HOME", &home_b);
    let finish = common::run_lore(&mut cmd);
    assert_eq!(
        finish.status.code(),
        Some(0),
        "finishing after HOME changed failed:\n{}{}",
        String::from_utf8_lossy(&finish.stdout),
        String::from_utf8_lossy(&finish.stderr)
    );
    assert!(!docs_a.join(RECORD).exists());

    // 2. Folder named `~` inside a collection: copied command quotes `'./~/a.md'`
    //    and never expands to `$HOME/a.md`.
    let col = top.join("tilde-col");
    write(
        &col,
        "lore.yaml",
        "checks: {orphans: off}\ntypes:\n  note: {folder: notes}\n",
    );
    write(&col, "~/a.md", "---\ntype: note\n---\n\n# Tilde\n");
    write(&col, "notes/keep.md", "---\ntype: note\n---\n\n# Keep\n");
    let rec = record(
        &col,
        ("move", &["~/a.md", "notes/b.md"]),
        "lore move './~/a.md' notes/b.md --write",
        &[],
    );
    write(&col, RECORD, rec.to_string());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(["check"]).current_dir(&col).env("HOME", &home_a);
    let chk = common::run_lore(&mut cmd);
    let chk_out = String::from_utf8_lossy(&chk.stdout);
    assert!(
        chk_out.contains("Run: lore move './~/a.md' notes/b.md --write\n"),
        "literal tilde folder must stay quoted as './~/a.md':\n{chk_out}"
    );
    // Also if an older record stored `'~/a.md'`, display still outputs `'./~/a.md'`.
    let rec_bare = record(
        &col,
        ("move", &["~/a.md", "notes/b.md"]),
        "lore move '~/a.md' notes/b.md --write",
        &[],
    );
    write(&col, RECORD, rec_bare.to_string());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(["check"]).current_dir(&col).env("HOME", &home_a);
    let chk2 = common::run_lore(&mut cmd);
    let chk2_out = String::from_utf8_lossy(&chk2.stdout);
    assert!(
        chk2_out.contains("Run: lore move './~/a.md' notes/b.md --write\n"),
        "bare '~/a.md' from documents must display as './~/a.md':\n{chk2_out}"
    );

    // 3. Percent-encoded private name is masked in both text and JSON reports.
    let pct_from = "notes/%6a%6f%40corp.test.md";
    write(&col, pct_from, "---\ntype: note\n---\n\n# Pct\n");
    let pct_rec = record(
        &col,
        ("move", &[pct_from, "notes/b.md"]),
        "lore move 'notes/%6a%6f%40corp.test.md' notes/b.md --write",
        &[],
    );
    write(&col, RECORD, pct_rec.to_string());
    for extra in [&[][..], &["--format", "json"][..]] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(["check"])
            .args(extra)
            .current_dir(&col)
            .env("HOME", &home_a);
        let out = common::run_lore(&mut cmd);
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !combined.contains("%6a") && !combined.contains("corp.test"),
            "percent-encoded private name leaked ({extra:?}):\n{combined}"
        );
        assert!(
            combined.contains(
                "lore move 'notes/[hidden].md' notes/b.md --write. Put the hidden path in by hand."
            ),
            "missing in-place mask or hint ({extra:?}):\n{combined}"
        );
    }

    // 4. HOME itself has a space, and the collection folder has a space, single
    //    quote, dollar sign, leading dash, and a non-ASCII letter.
    let tricky_name = "-a 'b' $c café";
    let tricky = home_a.join(tricky_name);
    fs::create_dir_all(&tricky).unwrap();
    let setup_t = init(
        &home_a,
        &["--set", "personal-affairs", "--write", "--", tricky_name],
    );
    // `lore init` accepts `--` or `./` for a leading dash; use `./-a 'b' $c café`.
    let rel_tricky = format!("./{tricky_name}");
    if setup_t.code != 0 {
        let setup_t2 = init(
            &home_a,
            &[&rel_tricky, "--set", "personal-affairs", "--write"],
        );
        assert_eq!(setup_t2.code, 0, "{}", setup_t2.stderr);
    }
    fs::remove_file(tricky.join("AGENTS.md")).unwrap();
    fs::remove_dir_all(tricky.join(".claude")).unwrap();
    fs::remove_dir_all(tricky.join(".agents")).unwrap();
    leave_record(
        &tricky,
        &[
            ("lore.yaml", true),
            ("AGENTS.md", false),
            (".claude/skills/lore/SKILL.md", false),
            (".agents/skills/lore/SKILL.md", false),
        ],
    );
    let check_t = lore_in(&home_a, tricky_name, &["check"]);
    assert_eq!(check_t.code, 1, "{}{}", check_t.stdout, check_t.stderr);
    let copied_t = check_t
        .stdout
        .split_once("Run: ")
        .expect("Run: line")
        .1
        .lines()
        .next()
        .unwrap()
        .to_string();
    assert_eq!(
        copied_t,
        "lore init ~/'-a '\\''b'\\'' $c café' --set personal-affairs --write"
    );
    let bin_dir = Path::new(env!("CARGO_BIN_EXE_lore")).parent().unwrap();
    let path = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new("sh");
    cmd.args(["-c", &copied_t])
        .current_dir(&home_b)
        .env("HOME", &home_a)
        .env("c", "EXPANDED_BUG")
        .env("PATH", &path);
    let run_t = common::run_lore(&mut cmd);
    assert_eq!(
        run_t.status.code(),
        Some(0),
        "copied tricky command failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run_t.stdout),
        String::from_utf8_lossy(&run_t.stderr)
    );
    assert!(!tricky.join(RECORD).exists());
    assert!(tricky.join("AGENTS.md").exists());
}

#[test]
fn init_9_codeflow_set_notes_enforce_list_and_how_to_block() {
    let home = home("init-codeflow-enforce");
    write(&home, "project/.git/config", "");
    write(&home, "project/.codeflow/project.toml", "");
    let line = "With the set codeflow, broken links and label faults are listed, not stopped \
                (enforce: list); add enforce: block to lore.yaml to stop on them.";
    let preview = init(&home, &["project", "--set", "codeflow"]);
    assert_eq!(preview.code, 0, "{}", preview.stderr);
    has_line(&preview, line);
    let written = init(&home, &["project", "--set", "codeflow", "--write"]);
    assert_eq!(written.code, 0, "{}", written.stderr);
    has_line(&written, line);
}

#[test]
fn save_preview_masks_home_and_percent_paths_and_quotes_spaces() {
    let top = outside("init-save-preview-mask");
    let home_dir = top.join("Users/alex-home");
    let project = home_dir.join("project");
    fs::create_dir_all(&project).unwrap();
    write(&home_dir, "project/.git/config", "");

    // 1. Absolute path under current user's HOME with spaces: prints `~/'...'`
    // and never reveals the home account name.
    let preview_space = home_dir.join("lore preview.json");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args([
        "init",
        "--set",
        "codeflow",
        "--save-preview",
        preview_space.to_str().unwrap(),
    ])
    .current_dir(&project)
    .env("HOME", &home_dir);
    let out = common::run_lore(&mut cmd);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        !stdout.contains("alex-home"),
        "home account leaked in preview line:\n{stdout}"
    );
    assert!(
        stdout.ends_with(
            "preview saved, nothing else written yet. To write exactly this, run the same call \
             with --preview ~/'lore preview.json' --write in place of --save-preview.\n"
        ),
        "{stdout}"
    );

    // 2. Percent-encoded private value inside the preview file name is masked
    // and instructs the user to fill the hidden path in by hand.
    let preview_priv = home_dir.join("notes%20jules%40corp.test.json");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args([
        "init",
        "--set",
        "codeflow",
        "--save-preview",
        preview_priv.to_str().unwrap(),
    ])
    .current_dir(&project)
    .env("HOME", &home_dir);
    let out = common::run_lore(&mut cmd);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        !stdout.contains("alex-home") && !stdout.contains("jules") && !stdout.contains("corp.test"),
        "private value leaked in preview line:\n{stdout}"
    );
    assert!(
        stdout.contains("Put the hidden path in by hand.\n"),
        "{stdout}"
    );
}
