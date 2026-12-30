//! What a run of `lore init` leaves behind if it stops, and how the next one
//! finishes it. The numbers in the names are those of the list of cases.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use common::{outside, write, Outside};
use lore_core::unfinished::{call_of_init, mark_of};
use lore_edit::guard::UNFINISHED as FILE;
use lore_edit::init::{hook, hook_line, plan, set, Hook, Setup, DIFFERS};
use lore_edit::record::Record;

/// A repository with an `AGENTS.md`, and the collection `docs` with one paper.
struct Project(Outside);

impl Project {
    fn new(name: &str) -> Project {
        let top = outside(name);
        write(&top, ".git/config", "[core]\n");
        write(&top, "AGENTS.md", "# Rules\r\n\r\nBe kind.");
        write(&top, "docs/bills/a.md", "mine");
        Project(top)
    }

    fn root(&self) -> PathBuf {
        self.0.join("docs")
    }

    fn put(&self, name: &str, text: &str) {
        write(&self.0, name, text);
    }

    /// A hook that Git runs: it may be executed.
    fn put_hook(&self, name: &str, text: &str) {
        self.put(name, text);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let runs = fs::Permissions::from_mode(0o755);
            fs::set_permissions(self.0.join(name), runs).unwrap();
        }
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn has_record(&self) -> bool {
        self.root().join(FILE).exists()
    }

    /// Everything there is, with the text of each file.
    fn all(&self) -> BTreeMap<String, String> {
        fn collect(top: &Path, folder: &Path, found: &mut BTreeMap<String, String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(top).unwrap().display().to_string();
                if path.is_dir() {
                    found.insert(format!("{name}/"), String::new());
                    collect(top, &path, found);
                } else {
                    found.insert(name, fs::read_to_string(&path).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        collect(&self.0, &self.0, &mut found);
        if let Some(record) = found.get_mut(&format!("docs/{FILE}")) {
            *record = self.without_place(record);
        }
        found
    }

    fn plan(&self) -> Setup {
        let stopped = Record::read(&self.root()).unwrap();
        plan(&self.root(), set("personal-affairs").unwrap(), stopped).unwrap()
    }

    /// Runs and stops after `n` single writes. Says whether it came to its end.
    fn run_and_stop_after(&self, n: usize) -> bool {
        let mut left = n;
        let mut goes_on = || {
            left -= 1;
            left > 0
        };
        let setup = self.plan();
        setup.write_while(&self.call(), &mut goes_on).is_ok()
    }

    /// The call that finishes the run.
    fn call(&self) -> String {
        call_of_init(&self.root(), "personal-affairs")
    }

    /// The record names its collection. For a comparison with another project
    /// the two places where it does stand open.
    fn without_place(&self, record: &str) -> String {
        let record = record.replace(&mark_of(&self.root()), "MARK");
        record.replace(&self.call(), "CALL")
    }

    fn with_place(&self, record: &str) -> String {
        let record = record.replace("MARK", &mark_of(&self.root()));
        record.replace("CALL", &self.call())
    }
}

type Tree = BTreeMap<String, String>;

/// The project after each single write of one run, so what a stop there leaves
/// behind. One run for all of them, because every write waits for the disk.
fn after_each_write() -> &'static [Tree] {
    static TREES: OnceLock<Vec<Tree>> = OnceLock::new();
    TREES.get_or_init(|| {
        let project = Project::new("init-whole");
        let mut trees = Vec::new();
        let mut keeps = || {
            trees.push(project.all());
            true
        };
        project
            .plan()
            .write_while(&project.call(), &mut keeps)
            .unwrap();
        trees
    })
}

/// The project after a run without a stop, and the number of its writes.
fn whole() -> (&'static Tree, usize) {
    let trees = after_each_write();
    (trees.last().unwrap(), trees.len())
}

/// The project as a stop after `n` single writes leaves it.
fn stopped_after(n: usize, name: &str) -> Project {
    let project = Project(outside(&format!("{name}-{n}")));
    let tree = &after_each_write()[n - 1];
    for path in tree.keys().filter(|path| path.ends_with('/')) {
        fs::create_dir_all(project.0.join(path)).unwrap();
    }
    for (path, text) in tree.iter().filter(|(path, _)| !path.ends_with('/')) {
        if path.ends_with(FILE) {
            project.put(path, &project.with_place(text));
        } else {
            project.put(path, text);
        }
    }
    project
}

/// Runs `test` for a stop after each single write, all at the same time.
fn for_each_stop(count: usize, test: impl Fn(usize) + Sync) {
    std::thread::scope(|scope| {
        for n in 1..=count {
            let test = &test;
            scope.spawn(move || test(n));
        }
    });
}

#[test]
fn a_stop_leaves_what_stood_there_after_the_last_write() {
    let trees = after_each_write();
    for n in [1, 2, 9, trees.len() - 1] {
        let project = Project::new(&format!("init-real-{n}"));
        assert!(!project.run_and_stop_after(n), "{n}");
        assert_eq!(project.all(), trees[n - 1], "{n}");
    }
}

#[test]
fn a_run_without_a_stop_writes_every_part_and_no_more() {
    let (all, count) = whole();
    // The record at first and at last, and each part with its mark: lore.yaml,
    // six folders beside bills/, two lines and two skill files.
    assert_eq!(count, 2 + 2 * (1 + 6 + 2 + 2));
    let line = "- The documents in `docs/` are kept with Lore. Read \
                `docs/.agents/skills/lore/SKILL.md` before you write or change one, and run \
                `lore check docs` afterwards.";
    // The ends of the lines stay as they are.
    assert_eq!(
        all["AGENTS.md"],
        format!("# Rules\r\n\r\nBe kind.\r\n{line}\r\n")
    );
    assert_eq!(all["docs/.gitignore"], "/index.md\n");
    assert_eq!(all["docs/bills/a.md"], "mine");
    let settings = set("personal-affairs").unwrap().settings;
    assert_eq!(all["docs/lore.yaml"], settings);
    assert!(all.contains_key("docs/insurance/"));
    let skill = &all["docs/.agents/skills/lore/SKILL.md"];
    assert!(skill.starts_with("---\nname: lore\n"));
    assert_eq!(&all["docs/.claude/skills/lore/SKILL.md"], skill);
    let left = |name: &&String| name.contains(".tmp") || name.contains(FILE);
    assert_eq!(all.keys().find(left), None);
}

#[test]
fn init_14_and_g25_a_stop_after_any_single_write_is_finished() {
    let (all, count) = whole();
    for_each_stop(count, |n| {
        let project = stopped_after(n, "init-stop");
        // Only behind the last write is there nothing left to finish.
        assert_eq!(project.has_record(), n < count, "{n}");
        if n < count {
            project.plan().write(&project.call()).unwrap();
        }
        assert_eq!(&project.all(), all, "stopped after {n}");
    });
}

#[test]
fn init_14_a_run_that_stops_again_and_again_comes_to_its_end() {
    let (all, count) = whole();
    let project = Project::new("init-again");
    project.run_and_stop_after(1);
    let mut runs = 1;
    while project.has_record() {
        project.run_and_stop_after(1);
        runs += 1;
        assert!(runs <= count, "no end");
    }
    assert_eq!(&project.all(), all);
}

/// Some programs begin a file with a byte order mark. It is no part of the
/// first line.
#[test]
fn init_14_a_line_behind_a_byte_order_mark_is_written_once() {
    // Before the line, between the line and its mark, and after that.
    let was_between = AtomicBool::new(false);
    for_each_stop(3, |n| {
        let project = Project::new(&format!("init-mark-{n}"));
        project.put("AGENTS.md", "\u{feff}");
        project.put("docs/.gitignore", "\u{feff}/index.md\n");
        project.run_and_stop_after(14 + n);
        let stopped = Record::read(&project.root()).unwrap().expect("a record");
        let has_line = project.text("AGENTS.md").contains("- The documents");
        if has_line && stopped.is_open("../AGENTS.md") {
            was_between.store(true, Ordering::Relaxed);
        }
        project.plan().write(&project.call()).unwrap();
        let agents = project.text("AGENTS.md");
        assert_eq!(agents.matches("- The documents").count(), 1, "{n}");
        assert_eq!(agents.lines().count(), 1, "stopped after {n}: {agents}");
        assert_eq!(project.text("docs/.gitignore"), "\u{feff}/index.md\n");
    });
    assert!(was_between.into_inner());
}

#[test]
fn init_14_what_a_person_did_since_the_stop_is_kept() {
    let (all, count) = whole();
    let line = all["AGENTS.md"].lines().last().unwrap();
    for_each_stop(count - 1, |n| {
        let project = stopped_after(n, "init-person");
        // Edits what is written, and brings files of their own where nothing
        // is written yet.
        project.put("docs/lore.yaml", "mine");
        let agents = project.text("AGENTS.md");
        project.put("AGENTS.md", &format!("{agents}\nMine.\n"));
        project.put("docs/.claude/skills/lore/SKILL.md", "mine");
        project.put("docs/insurance/car.md", "mine");
        project.plan().write(&project.call()).unwrap();
        for name in [
            "docs/lore.yaml",
            "docs/insurance/car.md",
            "docs/.claude/skills/lore/SKILL.md",
        ] {
            assert_eq!(project.text(name), "mine", "{name} after {n}");
        }
        let agents = project.text("AGENTS.md");
        assert!(agents.contains("Be kind.") && agents.contains("\nMine.\n"));
        assert_eq!(agents.matches(line).count(), 1, "{n}: {agents}");
        assert!(!project.has_record(), "{n}");
    });
}

#[test]
fn init_14_what_a_person_removed_since_the_stop_stays_away() {
    let (_, count) = whole();
    // Before the record goes: all is written and marked.
    let project = stopped_after(count - 1, "init-removed");
    project.put("AGENTS.md", "# Rules\n");
    fs::remove_file(project.root().join(".gitignore")).unwrap();
    let setup = project.plan();
    assert_eq!(setup.missing().count(), 0);
    assert_eq!(
        setup.notes,
        [".gitignore was removed since the stop. It is not written again."]
    );
    setup.write(&project.call()).unwrap();
    assert_eq!(project.text("AGENTS.md"), "# Rules\n");
    assert!(!project.root().join(".gitignore").exists());
    assert!(!project.has_record());
}

#[test]
fn g6_a_run_that_meets_a_file_of_somebody_else_stops_and_can_finish() {
    let project = Project::new("init-meets");
    let setup = project.plan();
    // It appears after the plan.
    project.put("docs/.agents/skills/lore/SKILL.md", "mine");
    let message = setup.write(&project.call()).unwrap_err().message();
    assert!(
        message.contains(".agents/skills/lore/SKILL.md exists")
            && message.contains("Done: 10 of 11")
            && message.ends_with("Run the same command again to finish."),
        "{message}"
    );
    project.plan().write(&project.call()).unwrap();
    assert_eq!(project.text("docs/.agents/skills/lore/SKILL.md"), "mine");
    assert!(!project.has_record());
    // One that is edited after the plan is not written over.
    let project = Project::new("init-meets-edit");
    let setup = project.plan();
    project.put("AGENTS.md", "mine");
    let message = setup.write(&project.call()).unwrap_err().message();
    assert!(message.contains("AGENTS.md changed"), "{message}");
    assert_eq!(project.text("AGENTS.md"), "mine");
    project.plan().write(&project.call()).unwrap();
    assert!(project.text("AGENTS.md").starts_with("mine\n- The"));
    // Nothing was written yet: no record stays.
    let project = Project::new("init-meets-first");
    let setup = project.plan();
    project.put("docs/lore.yaml", "mine");
    let message = setup.write(&project.call()).unwrap_err().message();
    assert!(message.contains("Nothing written."), "{message}");
    assert!(!project.has_record());
}

#[test]
fn a_record_that_cannot_be_read_is_refused() {
    let project = Project::new("init-record");
    for text in ["", "{}", "{\"schema\": \"lore-unfinished/v9\"}"] {
        project.put(&format!("docs/{FILE}"), text);
        assert!(Record::read(&project.root()).is_err(), "{text}");
    }
}

/// The first write in a moved folder binds the record to it, so that the call
/// in it is good after another stop.
#[test]
fn init_14_a_stop_in_a_moved_folder_is_finished_as_any_other() {
    let project = stopped_after(4, "init-moved");
    let old = mark_of(&project.root());
    fs::rename(project.root(), project.0.join("papers")).unwrap();
    let root = project.0.join("papers");
    assert!(Record::read(&root).is_err());
    let moved = Record::read_moved(&root).unwrap().expect("a record");
    let call = call_of_init(&root, "personal-affairs");
    assert_eq!(moved.call, call);
    let set = set("personal-affairs").unwrap();
    let setup = plan(&root, set, Some(moved)).unwrap();
    let mut left = 2;
    let mut goes_on = || {
        left -= 1;
        left > 0
    };
    setup.write_while(&call, &mut goes_on).unwrap_err();
    let text = fs::read_to_string(root.join(FILE)).unwrap();
    assert!(!text.contains(&old) && text.contains(&call), "{text}");
    let stopped = Record::read(&root).unwrap();
    plan(&root, set, stopped).unwrap().write(&call).unwrap();
    assert!(!root.join(FILE).exists());
    let agents = project.text("AGENTS.md");
    assert!(agents.contains("The documents in `papers/`"), "{agents}");
}

#[test]
fn a_record_that_somebody_replaces_during_a_run_is_kept() {
    let (_, count) = whole();
    // Before a mark, before the last mark, and before the record goes.
    for n in [2, count - 2, count - 1] {
        for is_same_text in [false, true] {
            let project = Project::new(&format!("init-replaced-{n}-{is_same_text}"));
            let record = project.root().join(FILE);
            let mut left = n;
            let mut theirs = String::new();
            let mut replace = || {
                left = left.wrapping_sub(1);
                if left == 0 {
                    theirs = if is_same_text {
                        fs::read_to_string(&record).unwrap()
                    } else {
                        "mine".to_string()
                    };
                    project.put("docs/new", &theirs);
                    fs::rename(project.root().join("new"), &record).unwrap();
                }
                true
            };
            let stopped = project.plan().write_while(&project.call(), &mut replace);
            let stopped = stopped.expect_err("the run went on");
            assert_eq!(project.text(&format!("docs/{FILE}")), theirs, "{n}");
            let message = stopped.message();
            assert!(
                message.starts_with(&format!("{FILE} changed while Lore was writing. Done: ")),
                "{message}"
            );
            assert_eq!(stopped.done.len(), n / 2, "{n}");
        }
    }
    // A run that finishes an earlier one looks at the same.
    let project = stopped_after(4, "init-replaced-later");
    let setup = project.plan();
    project.put(&format!("docs/{FILE}"), "mine");
    assert!(setup.write(&project.call()).is_err());
    assert_eq!(project.text(&format!("docs/{FILE}")), "mine");
}

#[test]
fn init_10_a_line_that_is_switched_off_calls_nothing() {
    let project = Project::new("init-hook-off");
    let own = "#!/bin/sh\n  # lore check --changed a.md\nother # lore check\n";
    project.put(".git/hooks/pre-commit", "#!/bin/sh\n  # lore check a.md\n");
    assert_eq!(hook(&project.root()), Hook::Other);
    project.put_hook(".git/hooks/pre-commit", &format!("{own}lore check a.md\n"));
    assert_eq!(hook(&project.root()), Hook::CallsLore);
}

/// Git runs no hook that may not be executed, so it is not called active.
#[cfg(unix)]
#[test]
fn init_10_a_hook_that_may_not_run_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new("init-hook-not-runnable");
    project.put_hook(
        ".git/hooks/pre-commit",
        "#!/bin/sh\nlore check --changed a.md\n",
    );
    assert_eq!(hook(&project.root()), Hook::CallsLore);
    let file = project.0.join(".git/hooks/pre-commit");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    let shown = ".git/hooks/pre-commit".to_string();
    assert_eq!(hook(&project.root()), Hook::NotRunnable(shown));
}

/// Git commits what is staged, and Lore reads the folder. The line refuses a
/// staged file that is not as it lies in the folder, before Lore is called.
#[cfg(unix)]
#[test]
fn init_10_the_line_refuses_a_staged_file_that_differs_from_the_folder() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    let top = outside("init-hook-staged");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&*top)
            .env("HOME", &*top)
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    // A stand-in for Lore that says which files it was given.
    write(&top, "bin/lore", "#!/bin/sh\necho \"called $*\"\n");
    let runs = fs::Permissions::from_mode(0o755);
    fs::set_permissions(top.join("bin/lore"), runs).unwrap();
    let path = format!(
        "{}:{}",
        top.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    for root in [top.join("docs"), top.to_path_buf()] {
        let line = hook_line(&root);
        let run = || {
            let out = Command::new("sh")
                .args(["-c", &line])
                .current_dir(&*top)
                .env("PATH", &path)
                .env("HOME", &*top)
                .env_remove("GIT_DIR")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_WORK_TREE")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            (out.status.code(), stdout, stderr)
        };
        write(&top, "docs/a.md", "with a secret\n");
        git(&["add", "docs/a.md"]);
        write(&top, "docs/a.md", "repaired\n");
        let (code, stdout, stderr) = run();
        assert_eq!(code, Some(1), "{line}\n{stdout}{stderr}");
        assert_eq!(stderr, format!("{DIFFERS}\n"), "{line}");
        assert!(stdout.is_empty(), "{stdout}");
        // Staged again, the file is checked.
        git(&["add", "docs/a.md"]);
        let (code, stdout, stderr) = run();
        assert_eq!(code, Some(0), "{line}\n{stdout}{stderr}");
        assert!(stdout.starts_with("called check --changed -- "), "{stdout}");
        assert!(stdout.contains("a.md"), "{stdout}");
    }
}

/// The hook goes into the collection, whatever its name and wherever the
/// variable `CDPATH` leads.
#[cfg(unix)]
#[test]
fn init_10_the_line_goes_into_no_other_folder() {
    let project = Project::new("init-hook-cd");
    for name in ["docs", "-docs", "my o'docs"] {
        project.put(&format!("{name}/a.md"), "mine");
        project.put(&format!("other/{name}/a.md"), "other");
        let line = hook_line(&project.0.join(name));
        let from = line.find("| (").unwrap() + 3;
        let to = line.find(" && xargs").unwrap();
        let out = std::process::Command::new("sh")
            .args(["-c", &format!("{} && pwd -P", &line[from..to])])
            .current_dir(&*project.0)
            .env("CDPATH", project.0.join("other"))
            .output()
            .unwrap();
        let shown = String::from_utf8(out.stdout).unwrap();
        let real = format!("{}\n", project.0.join(name).display());
        assert_eq!(shown, real, "{line}");
    }
}

#[test]
fn the_hook_is_found_where_git_looks_for_it() {
    let project = Project::new("init-hook");
    let root = project.root();
    assert_eq!(hook(&root), Hook::Missing(".git/hooks/pre-commit".into()));
    project.put(".git/hooks/pre-commit", "#!/bin/sh\nother\n");
    assert_eq!(hook(&root), Hook::Other);
    let config = "[user]\nhooksPath = no\n[core]\n\thooksPath = own\n";
    project.put(".git/config", config);
    assert_eq!(hook(&root), Hook::Missing("own/pre-commit".into()));
    project.put_hook("own/pre-commit", "lore check --changed a.md\n");
    assert_eq!(hook(&root), Hook::CallsLore);
    // A further working folder shares the hooks of the first.
    project.put("more/.git", "gitdir: ../.git/worktrees/more\n");
    project.put(".git/worktrees/more/commondir", "../..\n");
    project.put(".git/config", "[core]\n");
    assert_eq!(hook(&project.0.join("more")), Hook::Other);
}

#[test]
fn init_10_the_line_goes_into_the_collection_and_needs_a_change() {
    let project = Project::new("init-hook-line");
    assert_eq!(
        hook_line(&project.root()),
        format!(
            "git diff --cached --quiet --relative=docs/ || {{ git diff --cached --name-only \
             --no-renames -z --relative=docs/ | (CDPATH= cd -- ./docs && xargs -0 git diff \
             --quiet --) || {{ echo '{DIFFERS}' >&2; exit 1; }}; git diff --cached --name-only \
             --no-renames -z --relative=docs/ | (CDPATH= cd -- ./docs && xargs -0 lore check \
             --changed --) || exit 1; }}"
        )
    );
    assert_eq!(
        hook_line(&project.0),
        format!(
            "git diff --cached --quiet || {{ git diff --cached --name-only --no-renames -z | \
             xargs -0 git diff --quiet -- || {{ echo '{DIFFERS}' >&2; exit 1; }}; git diff \
             --cached --name-only --no-renames -z | xargs -0 lore check --changed -- || exit 1; }}"
        )
    );
    let line = hook_line(&project.0.join("my o'docs"));
    let cd = r"(CDPATH= cd -- './my o'\''docs' && ";
    assert!(line.contains(cd), "{line}");
}

#[test]
fn init_result_length_boundaries_for_gitignore_agents_config_and_control() {
    use lore_core::folder::{read_path_bounded, ReadBounded, MAX_CONFIG_BYTES, MAX_CONTROL_BYTES};
    use lore_core::{load_config, CONFIG_FILE};
    use lore_edit::init::Content;

    let base = common::scratch("init-limits");
    let chosen = set("personal-affairs").unwrap();

    // Determine exact appended line lengths for `.gitignore` and `AGENTS.md`.
    let probe = base.join("probe");
    fs::create_dir_all(probe.join(".git")).unwrap();
    let probe_setup = plan(&probe, chosen, None).unwrap();
    let line_for = |file: &str| -> String {
        match &probe_setup
            .parts
            .iter()
            .find(|p| p.path == file)
            .unwrap()
            .content
        {
            Content::Line(line) => format!("{line}\n"),
            other => panic!("expected Content::Line for {file}, got {other:?}"),
        }
    };

    for file in [".gitignore", "AGENTS.md"] {
        let appended = line_for(file);
        let prefix_len = MAX_CONTROL_BYTES as usize - appended.len();

        let exact_dir = base.join(format!("exact-{}", file.trim_start_matches('.')));
        fs::create_dir_all(exact_dir.join(".git")).unwrap();
        let mut content = vec![b'x'; prefix_len];
        content[prefix_len - 1] = b'\n';
        fs::write(exact_dir.join(file), &content).unwrap();
        let setup = plan(&exact_dir, chosen, None).unwrap();
        #[cfg(unix)]
        {
            setup
                .write("lore init . --set personal-affairs --write")
                .unwrap();
            assert_eq!(
                fs::metadata(exact_dir.join(file)).unwrap().len(),
                MAX_CONTROL_BYTES
            );
            // Lore still reads the file back cleanly at exact MAX_CONTROL_BYTES.
            let reread = plan(&exact_dir, chosen, None).unwrap();
            assert!(reread
                .parts
                .iter()
                .find(|p| p.path == file)
                .unwrap()
                .kept
                .is_some());
        }
        #[cfg(not(unix))]
        let _ = setup;

        let over_dir = base.join(format!("over-{}", file.trim_start_matches('.')));
        fs::create_dir_all(over_dir.join(".git")).unwrap();
        let mut over_content = vec![b'x'; prefix_len + 1];
        over_content[prefix_len] = b'\n';
        fs::write(over_dir.join(file), &over_content).unwrap();
        let err = plan(&over_dir, chosen, None).unwrap_err();
        assert!(
            err.contains("would be larger than 16 MiB") && err.contains("Nothing written."),
            "{file}: {err}"
        );
        assert_eq!(
            fs::metadata(over_dir.join(file)).unwrap().len(),
            (prefix_len + 1) as u64
        );
        assert!(!over_dir.join(CONFIG_FILE).exists());
    }

    // `lore.yaml` (`MAX_CONFIG_BYTES`) exact vs +1 boundary.
    let cfg_exact = base.join("cfg-exact");
    fs::create_dir_all(&cfg_exact).unwrap();
    let header = b"types: {note: {}}\n# ";
    let mut exact_yaml = Vec::with_capacity(MAX_CONFIG_BYTES as usize);
    exact_yaml.extend_from_slice(header);
    exact_yaml.resize(MAX_CONFIG_BYTES as usize - 1, b'a');
    exact_yaml.push(b'\n');
    fs::write(cfg_exact.join(CONFIG_FILE), &exact_yaml).unwrap();
    assert!(load_config(&cfg_exact.join(CONFIG_FILE)).is_ok());
    exact_yaml.push(b'b');
    let cfg_over = base.join("cfg-over");
    fs::create_dir_all(&cfg_over).unwrap();
    fs::write(cfg_over.join(CONFIG_FILE), &exact_yaml).unwrap();
    let cfg_err = load_config(&cfg_over.join(CONFIG_FILE))
        .unwrap_err()
        .to_string();
    assert!(cfg_err.contains("4 MiB"), "{cfg_err}");

    // Control file (`MAX_CONTROL_BYTES`) exact vs +1 boundary.
    let ctrl_exact = base.join("ctrl-exact.txt");
    let ctrl_over = base.join("ctrl-over.txt");
    fs::write(&ctrl_exact, vec![b'z'; MAX_CONTROL_BYTES as usize]).unwrap();
    fs::write(&ctrl_over, vec![b'z'; MAX_CONTROL_BYTES as usize + 1]).unwrap();
    assert_eq!(
        read_path_bounded(&ctrl_exact, MAX_CONTROL_BYTES)
            .unwrap()
            .len() as u64,
        MAX_CONTROL_BYTES
    );
    assert!(matches!(
        read_path_bounded(&ctrl_over, MAX_CONTROL_BYTES),
        Err(ReadBounded::TooLarge {
            limit: MAX_CONTROL_BYTES,
            ..
        })
    ));
}

#[test]
fn hook_masks_other_home_and_hides_percent_encoded_collection_folder() {
    use lore_core::privacy::show_native_path;
    use lore_core::Paths;
    use lore_edit::init::{folder_has_hidden, hook_line_shown};

    let base = common::scratch("init-hook-mask");
    let repo = base.join("repo");
    let col = repo.join("alice%40corp.test").join("docs");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(&col).unwrap();
    // Keep hooksPath inside the temporary folder so nothing outside scratch is touched.
    fs::write(
        repo.join(".git/config"),
        "[core]\n\thooksPath = home/otherperson99/hooks\n",
    )
    .unwrap();

    match hook(&col) {
        Hook::Missing(shown) => {
            assert!(!shown.contains("otherperson99"), "{shown}");
            assert!(
                shown.contains("home/[hidden]/hooks") && shown.contains("pre-commit"),
                "{shown}"
            );
        }
        other => panic!("expected Hook::Missing, got {other:?}"),
    }
    assert!(folder_has_hidden(&col));
    assert_eq!(hook_line_shown(&col), None);

    // Masking an absolute `/home/...` path is tested purely in memory without touching disk.
    let abs_masked = show_native_path(
        Paths::Revealed,
        Path::new("/home/otherperson99/hooks/pre-commit"),
    );
    assert_eq!(abs_masked, "/home/[hidden]/hooks/pre-commit");
}
