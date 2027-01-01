//! `lore move`: one test for each case in `docs/cases/move.md`, and the rules
//! for every command that it has to keep. A stop at every single step is tested
//! in `lore-edit`; here the program is killed.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{outside, record, snapshot, write, Outside};
use lore_core::unfinished::call_of_init;

const SETTINGS: &str = "\
checks: {orphans: off}
without_labels: [\"**/README.md\"]
exclude: [\"drafts/**\"]
inbox: inbox
matters: [buying-a-flat]
labels:
  type: {form: word}
  title: {form: text}
  date: {form: date}
  resource: {form: path}
  about: {form: path}
  replaced_by: {form: path}
always_optional: [resource, about, replaced_by]
types:
  insurance: {folder: insurance, required: [type, title, date]}
  bill: {folder: bills, required: [type, title, date]}
  guide: {folder: guides, also_in: [runbooks], required: [type, title, date]}
  note: {folder: notes, required: [type, title, date]}
";

/// A document with one more line in its labels and this text from line 8 on.
fn page(doc_type: &str, label: &str, body: &str) -> String {
    format!("---\ntype: {doc_type}\ntitle: A\ndate: 2026-03-01\n{label}\n---\n\n{body}\n")
}

/// The collection `docs` in a repository.
struct Project(Outside);

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Project {
    fn new(name: &str, files: &[(&str, String)]) -> Project {
        let project = Project(outside(&format!("move-{name}")));
        write(&project.0, ".git/config", "[core]\n");
        project.put("lore.yaml", SETTINGS);
        for (file, text) in files {
            project.put(file, text);
        }
        project
    }

    fn root(&self) -> PathBuf {
        self.0.join("docs")
    }

    fn put(&self, name: &str, text: impl AsRef<[u8]>) {
        write(&self.root(), name, text);
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.root().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn has(&self, name: &str) -> bool {
        self.root().join(name).exists()
    }

    fn lore(&self, args: &[&str]) -> Run {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(args).current_dir(self.root());
        let out = common::run_lore(&mut cmd);
        Run {
            code: out.status.code().expect("an exit code"),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    /// Runs the call without `--write`, which must not change a byte, and then
    /// with it. Afterwards `lore check` finds no fault, and no file of Lore's
    /// own is left. Returns what the preview showed.
    fn moves(&self, args: &[&str]) -> String {
        let shown = self.moves_with(args, 0);
        let check = self.lore(&["check"]);
        assert_eq!(check.code, 0, "{}{}", check.stdout, check.stderr);
        shown
    }

    fn moves_with(&self, args: &[&str], code: i32) -> String {
        let before = snapshot(&self.0);
        let preview = self.lore(&[&["move"], args].concat());
        assert_eq!((preview.code, &*preview.stderr), (code, ""));
        assert!(snapshot(&self.0) == before, "the preview changed something");
        let last = "preview, nothing written yet. Run again with --write.\n";
        assert!(preview.stdout.ends_with(last), "{}", preview.stdout);

        let written = self.lore(&[&["move", "--write"], args].concat());
        assert_eq!((written.code, &*written.stderr), (code, ""));
        for path in snapshot(&self.0).keys() {
            let name = path.display().to_string();
            assert!(!name.contains(".lore-"), "{name} is left");
        }
        preview.stdout
    }

    /// The call is refused with this text and changes nothing.
    fn refuses(&self, args: &[&str], message: &str) {
        let before = snapshot(&self.0);
        for write in [&[][..], &["--write"]] {
            let out = self.lore(&[&["move"], args, write].concat());
            assert_eq!((out.code, &*out.stdout), (2, ""), "{}", out.stderr);
            assert_eq!(out.stderr, format!("lore: {message}\n"));
            assert!(snapshot(&self.0) == before, "a refused call wrote");
        }
    }
}

const OLD: &str = "insurance/car.md";
const NEW: &str = "insurance/car-2026.md";

fn car() -> (&'static str, String) {
    (OLD, page("insurance", "resource: car.pdf", "# Car"))
}

fn paper() -> (&'static str, String) {
    ("insurance/car.pdf", "%PDF".to_string())
}

/// A page of the type `guide` with this text in line 8.
fn guide(name: &'static str, body: &str) -> (&'static str, String) {
    (name, page("guide", "# none", body))
}

#[test]
fn move_1_a_document_with_its_files_and_every_label() {
    let own = page("insurance", "resource: car.pdf", "[me](car.md#a)\n\n# A");
    let about = page(
        "note",
        "about: /insurance/car.md",
        "[pdf](/insurance/car.pdf)",
    );
    let closed = page("insurance", "replaced_by: car.md # new", "# Old");
    let project = Project::new(
        "1",
        &[
            (OLD, own),
            paper(),
            ("notes/a.md", about),
            ("insurance/old.md", closed),
        ],
    );
    let shown = project.moves(&[OLD, NEW]);
    let expected = "\
move insurance/car.md, car.pdf -> insurance/car-2026.md, car-2026.pdf; \
5 links in 3 documents change
insurance/car.md:5: resource: car.pdf -> resource: car-2026.pdf
insurance/car.md:8: car.md#a -> car-2026.md#a
insurance/old.md:5: replaced_by: car.md -> replaced_by: car-2026.md
notes/a.md:5: about: /insurance/car.md -> about: /insurance/car-2026.md
notes/a.md:8: /insurance/car.pdf -> /insurance/car-2026.pdf
";
    assert!(shown.starts_with(expected), "{shown}");
    let own = page(
        "insurance",
        "resource: car-2026.pdf",
        "[me](car-2026.md#a)\n\n# A",
    );
    assert_eq!(project.text(NEW), own);
    assert_eq!(project.text("insurance/car-2026.pdf"), "%PDF");
    assert!(!project.has(OLD) && !project.has("insurance/car.pdf"));
    let closed = page("insurance", "replaced_by: car-2026.md # new", "# Old");
    assert_eq!(project.text("insurance/old.md"), closed);
}

#[test]
fn move_2_every_kind_of_link_to_the_document_and_out_of_it() {
    // Each line once with links to the old place and once to the new one.
    let to = |name: &str| {
        format!(
            "[a](../insurance/{name}#part) [b]({name}x) [[{stem}|the car]]\n\
             ![![x](../insurance/x.png)](../insurance/{name}) [c][c]\n\
             [over\ntwo lines [x]](../insurance/{name}) <a href=\"../insurance/{name}\">d</a>\n\n\
             [c]: ../insurance/{name}\n[{name}x]: x",
            stem = name.trim_end_matches(".md"),
        )
        .replace(&format!("[b]({name}x) "), "")
        .replace(&format!("\n[{name}x]: x"), "")
    };
    let out = |up: &str| {
        format!(
            "[![x]({up}guides/x.png)]({up}guides/x.pdf) [r][r] <img src=\"{up}guides/x.png\">\n\
             ## part\n\n[r]: {up}guides/index.md"
        )
    };
    let project = Project::new(
        "2",
        &[
            (OLD, page("insurance", "# none", &out("../"))),
            guide("guides/index.md", &to("car.md")),
            ("guides/x.png", "x".into()),
            ("guides/x.pdf", "x".into()),
            ("insurance/x.png", "x".into()),
        ],
    );
    let shown = project.moves(&[OLD, "insurance/2026/car-b.md"]);
    let body = to("car.md")
        .replace("insurance/car.md", "insurance/2026/car-b.md")
        .replace("[[car|", "[[car-b|");
    assert_eq!(project.text("guides/index.md"), guide("", &body).1);
    assert_eq!(
        project.text("insurance/2026/car-b.md"),
        page("insurance", "# none", &out("../../"))
    );
    let line = "guides/index.md:13: ../insurance/car.md -> ../insurance/2026/car-b.md\n";
    assert!(shown.contains(line), "{shown}");
}

#[test]
fn move_3_pages_without_labels_and_hidden_folders() {
    let project = Project::new(
        "3",
        &[
            car(),
            paper(),
            ("README.md", "# Home\n\n[a](insurance/car.md)\n".into()),
            guide(".notes/a.md", "[a](../insurance/car.md)"),
            ("notes/bare.md", "[a](/insurance/car.md)\n".into()),
        ],
    );
    project.moves(&[OLD, NEW]);
    assert_eq!(
        project.text("README.md"),
        "# Home\n\n[a](insurance/car-2026.md)\n"
    );
    assert!(project
        .text(".notes/a.md")
        .contains("](../insurance/car-2026.md)"));
    assert_eq!(
        project.text("notes/bare.md"),
        "[a](/insurance/car-2026.md)\n"
    );
}

#[test]
fn move_4_code_and_other_files_are_listed_and_stay() {
    let code = "```\nopen insurance/car.md\n```\n\nSee `../insurance/car.md`.";
    let project = Project::new(
        "4",
        &[
            car(),
            paper(),
            guide("guides/a.md", code),
            (
                "tools/save.sh",
                "#!/bin/sh\ncp insurance/car.pdf /x\n".into(),
            ),
        ],
    );
    let shown = project.moves(&[OLD, NEW]);
    let listed = "Not changed: 3 places that are no link (guides/a.md:9, guides/a.md:12, \
                  tools/save.sh:2).\n";
    assert!(shown.contains(listed), "{shown}");
    assert_eq!(project.text("guides/a.md"), guide("", code).1);
}

#[test]
fn move_5_the_target_exists() {
    let other = page("insurance", "# none", "# Other");
    let project = Project::new("5", &[car(), paper(), (NEW, other)]);
    let next = "Nothing written. Give another name.";
    project.refuses(
        &[OLD, NEW],
        &format!("insurance/car-2026.md exists. {next}"),
    );
    project.put("insurance/bus.pdf", "x");
    let message = format!("insurance/bus.pdf exists. {next}");
    project.refuses(&[OLD, "insurance/bus.md"], &message);
    // G15 and G34: names that many disks take for one.
    project.put("insurance/B\u{fc}s.md", "x\n");
    let message = format!("insurance/b\u{fc}s.md: B\u{fc}s.md exists (capitals differ). {next}");
    project.refuses(&[OLD, "insurance/b\u{fc}s.md"], &message);
    let message = format!(
        "insurance/Bu\u{308}s.md: B\u{fc}s.md exists in another spelling of the same letters. \
         {next}"
    );
    project.refuses(&[OLD, "insurance/Bu\u{308}s.md"], &message);
    let message = format!("{OLD} has this name already. Nothing written.");
    project.refuses(&[OLD, "insurance/../insurance/car.md"], &message);
}

#[test]
fn move_6_only_the_capitals_change() {
    let own = page("note", "resource: Plan.pdf", "[me](Plan.md)");
    let project = Project::new(
        "6",
        &[
            ("notes/Plan.md", own),
            ("notes/Plan.pdf", "x".into()),
            guide("guides/a.md", "[a](../notes/Plan.md) [[Plan]]"),
        ],
    );
    let shown = project.moves(&["notes/Plan.md", "notes/plan.md"]);
    // Which way it is depends on the disk.
    let is_one_step = project.has("notes/PLAN.md");
    let how = if is_one_step { " (one rename)" } else { "" };
    let head = format!(
        "move notes/Plan.md, Plan.pdf -> notes/plan.md, plan.pdf{how}; 3 links in 2 documents \
         change\n"
    );
    assert!(shown.starts_with(&head), "{shown}");
    let names = fs::read_dir(project.root().join("notes")).unwrap();
    let mut names: Vec<_> = names.map(|name| name.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names, ["plan.md", "plan.pdf"]);
    let own = page("note", "resource: plan.pdf", "[me](plan.md)");
    assert_eq!(project.text("notes/plan.md"), own);
    // Capitals do not count in such a name, so it still leads there.
    let body = "[a](../notes/plan.md) [[Plan]]";
    assert_eq!(project.text("guides/a.md"), guide("", body).1);
}

#[cfg(unix)]
#[test]
fn move_7_and_g27_a_file_or_folder_without_the_right_to_write() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new(
        "7",
        &[
            car(),
            paper(),
            guide("guides/a.md", "[a](/insurance/car.md)"),
        ],
    );
    for (path, may, may_not, message) in [
        (
            "guides/a.md",
            0o644,
            0o444,
            "guides/a.md is read-only. Nothing written. Make it writable or leave it out.",
        ),
        (
            "guides",
            0o755,
            0o555,
            "guides/ cannot be written. Nothing written.",
        ),
    ] {
        let place = project.root().join(path);
        let set = |mode| fs::set_permissions(&place, fs::Permissions::from_mode(mode)).unwrap();
        set(may_not);
        // Only a file that goes again at once shows whether a folder can be
        // written, so the time of the folder changes and nothing else.
        let files = || {
            let all = snapshot(&project.0).into_iter();
            let no_time = all.map(|(path, (kind, _, _, content))| (path, kind, content));
            no_time.collect::<Vec<_>>()
        };
        let before = files();
        let out = project.lore(&["move", OLD, NEW, "--write"]);
        assert!(files() == before, "{path}");
        set(may);
        assert_eq!((out.code, out.stderr), (2, format!("lore: {message}\n")));
    }
    project.moves(&[OLD, NEW]);
}

#[derive(Debug, PartialEq, Eq)]
struct AllowedLeftover {
    pattern: String,
    size: usize,
    kind: &'static str,
}

/// Checks a post-recovery snapshot from a killed `lore move` run.
///
/// Every expected user entry must be present with exact kind and bytes. At most
/// one extra entry is permitted, and only if it is a regular file named
/// `.lore-<killed_pid>-<number>.tmp` inside a folder the move works in, holding
/// either zero bytes or the exact planned new bytes of one moved/rewritten file.
fn check_killed_run_snapshot(
    actual: &[(PathBuf, String, Vec<u8>)],
    expected: &[(PathBuf, String, Vec<u8>)],
    killed_pid: u32,
    allowed_folders: &[&Path],
    planned_contents: &[&[u8]],
    project_root: Option<&Path>,
) -> Result<Option<AllowedLeftover>, String> {
    let expected_map: std::collections::BTreeMap<&Path, (&str, &[u8])> = expected
        .iter()
        .map(|(p, k, c)| (p.as_path(), (k.as_str(), c.as_slice())))
        .collect();
    let actual_map: std::collections::BTreeMap<&Path, (&str, &[u8])> = actual
        .iter()
        .map(|(p, k, c)| (p.as_path(), (k.as_str(), c.as_slice())))
        .collect();

    for (path, (exp_kind, exp_bytes)) in &expected_map {
        match actual_map.get(path) {
            None => return Err(format!("missing expected entry: {}", path.display())),
            Some((act_kind, act_bytes)) if act_kind != exp_kind || act_bytes != exp_bytes => {
                return Err(format!(
                    "entry differs at {}: expected ({exp_kind}, {} bytes), got ({act_kind}, {} bytes)",
                    path.display(),
                    exp_bytes.len(),
                    act_bytes.len()
                ));
            }
            Some(_) => {}
        }
    }

    let extras: Vec<(&Path, &str, &[u8])> = actual_map
        .iter()
        .filter(|(path, _)| !expected_map.contains_key(*path))
        .map(|(path, (kind, bytes))| (*path, *kind, *bytes))
        .collect();

    if extras.is_empty() {
        return Ok(None);
    }
    if extras.len() > 1 {
        let names: Vec<String> = extras
            .iter()
            .map(|(p, _, _)| p.display().to_string())
            .collect();
        return Err(format!(
            "more than one leftover entry ({}): {}",
            extras.len(),
            names.join(", ")
        ));
    }

    let (path, kind, bytes) = extras[0];
    if kind != "file" {
        return Err(format!(
            "leftover {} is not a regular file (kind={kind})",
            path.display()
        ));
    }
    if let Some(root) = project_root {
        let meta = fs::symlink_metadata(root.join(path)).map_err(|e| {
            format!(
                "could not read metadata of leftover {}: {e}",
                path.display()
            )
        })?;
        if !meta.is_file() {
            return Err(format!(
                "leftover {} is not a regular file according to symlink_metadata",
                path.display()
            ));
        }
    }
    let parent = path.parent().unwrap_or(Path::new(""));
    if !allowed_folders.contains(&parent) {
        return Err(format!(
            "leftover {} is outside move folders",
            path.display()
        ));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("leftover {} has non-UTF-8 name", path.display()))?;
    let prefix = format!(".lore-{killed_pid}-");
    let seq = name
        .strip_prefix(&prefix)
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| {
            format!(
                "leftover {} does not match .lore-{killed_pid}-<number>.tmp",
                path.display()
            )
        })?;
    let content_kind = if bytes.is_empty() {
        "empty"
    } else if planned_contents.contains(&bytes) {
        "planned content"
    } else {
        return Err(format!(
            "leftover {} has unexpected content ({} bytes)",
            path.display(),
            bytes.len()
        ));
    };
    let pattern = if parent.as_os_str().is_empty() {
        format!(".lore-<pid>-{seq}.tmp")
    } else {
        format!(
            "{}/.lore-<pid>-{seq}.tmp",
            parent.to_string_lossy().replace('\\', "/")
        )
    };
    Ok(Some(AllowedLeftover {
        pattern,
        size: bytes.len(),
        kind: content_kind,
    }))
}

#[test]
fn move_8_killed_run_check_rejects_disallowed_leftovers() {
    let planned_doc = b"---\ntype: insurance\ntitle: A\n---\n\n# Car\n".to_vec();
    let planned_guide = b"[a](/insurance/car-2026.md)\n".to_vec();
    let expected = vec![
        (PathBuf::from("docs"), "dir".to_string(), Vec::new()),
        (
            PathBuf::from("docs/insurance"),
            "dir".to_string(),
            Vec::new(),
        ),
        (
            PathBuf::from("docs/insurance/car-2026.md"),
            "file".to_string(),
            planned_doc.clone(),
        ),
        (PathBuf::from("docs/guides"), "dir".to_string(), Vec::new()),
        (
            PathBuf::from("docs/guides/10.md"),
            "file".to_string(),
            planned_guide.clone(),
        ),
    ];
    let allowed_folders = [
        Path::new("docs"),
        Path::new("docs/insurance"),
        Path::new("docs/guides"),
    ];
    let planned_contents: [&[u8]; 2] = [&planned_doc, &planned_guide];
    let pid = 42424;

    // Exact match passes with no leftover.
    assert_eq!(
        check_killed_run_snapshot(
            &expected,
            &expected,
            pid,
            &allowed_folders,
            &planned_contents,
            None,
        ),
        Ok(None)
    );

    // One allowed empty journal temp file passes.
    let mut with_empty = expected.clone();
    with_empty.push((
        PathBuf::from(format!("docs/.lore-{pid}-0.tmp")),
        "file".to_string(),
        Vec::new(),
    ));
    assert_eq!(
        check_killed_run_snapshot(
            &with_empty,
            &expected,
            pid,
            &allowed_folders,
            &planned_contents,
            None,
        ),
        Ok(Some(AllowedLeftover {
            pattern: "docs/.lore-<pid>-0.tmp".to_string(),
            size: 0,
            kind: "empty",
        }))
    );

    // One allowed planned-content removal temp file passes.
    let mut with_planned = expected.clone();
    with_planned.push((
        PathBuf::from(format!("docs/insurance/.lore-{pid}-1.tmp")),
        "file".to_string(),
        planned_doc.clone(),
    ));
    assert_eq!(
        check_killed_run_snapshot(
            &with_planned,
            &expected,
            pid,
            &allowed_folders,
            &planned_contents,
            None,
        ),
        Ok(Some(AllowedLeftover {
            pattern: "docs/insurance/.lore-<pid>-1.tmp".to_string(),
            size: planned_doc.len(),
            kind: "planned content",
        }))
    );

    // Stray file with another name fails.
    let mut wrong_name = expected.clone();
    wrong_name.push((
        PathBuf::from("docs/insurance/stray.tmp"),
        "file".to_string(),
        Vec::new(),
    ));
    assert!(check_killed_run_snapshot(
        &wrong_name,
        &expected,
        pid,
        &allowed_folders,
        &planned_contents,
        None,
    )
    .is_err());

    // Stray file with half of a planned content fails.
    let mut half_content = expected.clone();
    half_content.push((
        PathBuf::from(format!("docs/insurance/.lore-{pid}-1.tmp")),
        "file".to_string(),
        planned_doc[..planned_doc.len() / 2].to_vec(),
    ));
    assert!(check_killed_run_snapshot(
        &half_content,
        &expected,
        pid,
        &allowed_folders,
        &planned_contents,
        None,
    )
    .is_err());

    // Stray file with the pid of another run fails.
    let mut wrong_pid = expected.clone();
    wrong_pid.push((
        PathBuf::from(format!("docs/insurance/.lore-{}-1.tmp", pid + 1)),
        "file".to_string(),
        planned_doc.clone(),
    ));
    assert!(check_killed_run_snapshot(
        &wrong_pid,
        &expected,
        pid,
        &allowed_folders,
        &planned_contents,
        None,
    )
    .is_err());

    // Two otherwise-valid files at once fail.
    let mut two_files = with_empty.clone();
    two_files.push((
        PathBuf::from(format!("docs/insurance/.lore-{pid}-1.tmp")),
        "file".to_string(),
        planned_doc.clone(),
    ));
    assert!(check_killed_run_snapshot(
        &two_files,
        &expected,
        pid,
        &allowed_folders,
        &planned_contents,
        None,
    )
    .is_err());

    // File in a folder outside the move fails.
    let mut wrong_folder = expected.clone();
    wrong_folder.push((
        PathBuf::from(format!("docs/other/.lore-{pid}-0.tmp")),
        "file".to_string(),
        Vec::new(),
    ));
    assert!(check_killed_run_snapshot(
        &wrong_folder,
        &expected,
        pid,
        &allowed_folders,
        &planned_contents,
        None,
    )
    .is_err());

    // Non-regular entry (symlink) with an allowed name fails.
    let mut symlink_entry = expected.clone();
    symlink_entry.push((
        PathBuf::from(format!("docs/.lore-{pid}-0.tmp")),
        "link->car-2026.md".to_string(),
        Vec::new(),
    ));
    assert!(check_killed_run_snapshot(
        &symlink_entry,
        &expected,
        pid,
        &allowed_folders,
        &planned_contents,
        None,
    )
    .is_err());

    // Real non-regular entry on disk (Unix domain socket) with an allowed name
    // must be classified as non-regular by `snapshot` and rejected by
    // `check_killed_run_snapshot` via both snapshot kind and live
    // `symlink_metadata`.
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!(
            "ls-{}-{:x}",
            std::process::id(),
            std::time::UNIX_EPOCH.elapsed().unwrap().subsec_nanos() & 0xffff
        ));
        fs::create_dir_all(dir.join("docs/insurance")).unwrap();
        fs::create_dir_all(dir.join("docs/guides")).unwrap();
        fs::write(dir.join("docs/insurance/car-2026.md"), &planned_doc).unwrap();
        fs::write(dir.join("docs/guides/10.md"), &planned_guide).unwrap();
        let sock_rel = PathBuf::from(format!("docs/.lore-{pid}-0.tmp"));
        let _listener = UnixListener::bind(dir.join(&sock_rel)).unwrap();
        let snap: Vec<(PathBuf, String, Vec<u8>)> = snapshot(&dir)
            .into_iter()
            .map(|(path, (kind, _, _, text))| {
                (path.strip_prefix(&dir).unwrap().to_path_buf(), kind, text)
            })
            .collect();
        let sock_kind = snap
            .iter()
            .find(|(p, _, _)| p == &sock_rel)
            .map(|(_, k, _)| k.as_str());
        assert_eq!(sock_kind, Some("other"));
        assert!(check_killed_run_snapshot(
            &snap,
            &expected,
            pid,
            &allowed_folders,
            &planned_contents,
            Some(&dir),
        )
        .is_err());
        // Even if a synthetic snapshot labeled the socket as "file", the live
        // `symlink_metadata` check rejects it.
        assert!(check_killed_run_snapshot(
            &with_empty,
            &expected,
            pid,
            &allowed_folders,
            &planned_contents,
            Some(&dir),
        )
        .is_err());
        drop(_listener);
        let _ = fs::remove_dir_all(&dir);
    }

    // Missing user file fails even when no leftover is present.
    let missing_user = expected[..expected.len() - 1].to_vec();
    assert!(check_killed_run_snapshot(
        &missing_user,
        &expected,
        pid,
        &allowed_folders,
        &planned_contents,
        None,
    )
    .is_err());
}

#[test]
fn move_8_a_killed_run_is_finished_by_the_same_call() {
    let names: Vec<String> = (10..40).map(|n| format!("guides/{n}.md")).collect();
    let project = |name: &str| {
        let project = Project::new(name, &[car(), paper()]);
        for name in &names {
            project.put(name, guide("", "[a](/insurance/car.md)").1);
        }
        project
    };
    let texts = |project: &Project| -> Vec<_> {
        let all = snapshot(&project.0).into_iter();
        let inside = |path: PathBuf| path.strip_prefix(&*project.0).unwrap().to_path_buf();
        all.map(|(path, (kind, _, _, text))| (inside(path), kind, text))
            .collect()
    };
    let whole = project("8-whole");
    whole.moves(&[OLD, NEW]);
    let whole_texts = texts(&whole);
    let allowed_folders = [
        Path::new("docs"),
        Path::new("docs/insurance"),
        Path::new("docs/guides"),
    ];
    let planned_contents: Vec<&[u8]> = whole_texts
        .iter()
        .filter(|(path, kind, _)| {
            kind == "file"
                && (path.starts_with("docs/insurance/") || path.starts_with("docs/guides/"))
        })
        .map(|(_, _, bytes)| bytes.as_slice())
        .collect();
    // The run is killed as soon as this file holds the new name.
    for (n, seen) in [".lore-unfinished.json", NEW, "guides/12.md", "guides/25.md"]
        .iter()
        .enumerate()
    {
        let project = project(&format!("8-{n}"));
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(["move", OLD, NEW, "--write"])
            .current_dir(project.root())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        let mut child = common::spawn_lore(&mut cmd);
        let pid = child.id();
        let place = project.root().join(seen);
        let is_seen = || fs::read_to_string(&place).is_ok_and(|text| text.contains("car-2026"));
        let begun = std::time::Instant::now();
        let mut exited = false;
        while !is_seen() {
            if child.try_wait().unwrap().is_some() {
                exited = true;
                break;
            }
            if begun.elapsed() > common::LORE_TIMEOUT {
                common::kill_process_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                panic!("lore move pid={pid} exceeded timeout waiting for {seen}");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Only signal the process group if the leader has not already been reaped.
        if !exited {
            common::kill_process_group(pid);
            let _ = child.kill();
        }
        // `Child::wait` returns the cached status if `try_wait` already reaped it.
        child.wait().unwrap();
        if project.has(".lore-unfinished.json") {
            // Shown only by a run with --nocapture.
            println!("killed in the middle, at {seen}");
            let check = project.lore(&["check"]);
            assert_eq!(check.code, 1, "{}", check.stdout);
            let out = project.lore(&["move", OLD, NEW, "--write"]);
            assert_eq!((out.code, &*out.stderr), (0, ""), "{seen}");
        }
        match check_killed_run_snapshot(
            &texts(&project),
            &whole_texts,
            pid,
            &allowed_folders,
            &planned_contents,
            Some(&project.0),
        ) {
            Ok(None) => {}
            Ok(Some(left)) => {
                println!(
                    "ALLOWED_LEFTOVER killed_at={seen} pattern={} size={} kind={}",
                    left.pattern, left.size, left.kind
                );
            }
            Err(err) => panic!("killed at {seen}: {err}"),
        }
    }
}

#[test]
fn move_8_killed_at_fixed_stop_leaves_nothing_behind() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::sync::mpsc;
    let names: Vec<String> = (10..40).map(|n| format!("guides/{n}.md")).collect();
    let make_project = |name: &str| {
        let project = Project::new(name, &[car(), paper()]);
        for name in &names {
            project.put(name, guide("", "[a](/insurance/car.md)").1);
        }
        project
    };
    let texts = |project: &Project| -> Vec<_> {
        let all = snapshot(&project.0).into_iter();
        let inside = |path: PathBuf| path.strip_prefix(&*project.0).unwrap().to_path_buf();
        all.map(|(path, (kind, _, _, text))| (inside(path), kind, text))
            .collect()
    };
    let whole = make_project("8-stop-whole");
    whole.moves(&[OLD, NEW]);

    let stop = "same-before-link";
    let project = make_project(&format!("8-stop-{stop}"));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(["move", OLD, NEW, "--write"])
        .current_dir(project.root())
        .env("LORE_TEST_STOP", stop)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = common::spawn_lore(&mut cmd);
    let pid = child.id();
    let stderr = child.stderr.take().expect("piped stderr");
    let marker = format!("LORE_TEST_STOP:{stop}");
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut buf = BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match buf.read_line(&mut line) {
                Ok(0) => {
                    let _ = tx.send(false);
                    break;
                }
                Ok(_) if line.trim_end() == marker => {
                    let _ = tx.send(true);
                    break;
                }
                Ok(_) => {}
                Err(_) => {
                    let _ = tx.send(false);
                    break;
                }
            }
        }
    });
    let reached = match rx.recv_timeout(common::LORE_TIMEOUT) {
        Ok(seen) => seen,
        Err(_) => {
            common::kill_process_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            panic!("lore move pid={pid} exceeded timeout waiting for LORE_TEST_STOP:{stop}");
        }
    };
    common::kill_process_group(pid);
    let _ = child.kill();
    let _ = child.wait();
    let _ = reader.join();
    assert!(
        reached,
        "child exited before reaching LORE_TEST_STOP:{stop}"
    );

    assert!(project.has(".lore-unfinished.json"), "{stop}");
    let check = project.lore(&["check"]);
    assert_eq!(check.code, 1, "{stop}: {}", check.stdout);
    let out = project.lore(&["move", OLD, NEW, "--write"]);
    assert_eq!(
        (out.code, &*out.stderr),
        (0, ""),
        "{stop}: stdout={}",
        out.stdout
    );
    assert_eq!(texts(&project), texts(&whole), "killed at {stop}");
    assert!(
        !out.stdout.contains("Not removed:"),
        "{stop}: unexpected leftover notice:\n{}",
        out.stdout
    );
    let check = project.lore(&["check"]);
    assert_eq!(check.code, 0, "{stop}: {}{}", check.stdout, check.stderr);
}

#[test]
fn move_9_the_folder_must_stand_in_the_settings() {
    let project = Project::new("9", &[car(), paper()]);
    let name = "matters in lore.yaml, or move the document to insurance/";
    project.refuses(
        &[OLD, "old/car.md"],
        &format!("old/ is not in lore.yaml. Nothing written. Name it under {name}."),
    );
    project.refuses(
        &[OLD, "bills/car.md"],
        &format!(
            "bills/ is not a folder for the type insurance. Nothing written. Name it under \
             {name}."
        ),
    );
    project.refuses(
        &[OLD, "drafts/car.md"],
        "drafts/car.md is excluded in lore.yaml. Nothing written. Give another name.",
    );
    project.moves(&[OLD, "buying-a-flat/car.md"]);
    project.moves(&["buying-a-flat/car.md", "inbox/car.md"]);
    project.moves(&["inbox/car.md", OLD]);
    assert_eq!(project.text(OLD), car().1);
}

#[test]
fn move_9_older_folders_and_documents_without_a_type() {
    let project = Project::new(
        "9-more",
        &[guide("guides/a.md", "# A"), ("notes/b.md", "# B\n".into())],
    );
    project.moves(&["guides/a.md", "runbooks/a.md"]);
    project.moves(&["notes/b.md", "bills/b.md"]);
    let message = "old/ is not in lore.yaml. Nothing written. Name it under matters in \
                   lore.yaml.";
    project.refuses(&["bills/b.md", "old/b.md"], message);
}

#[cfg(unix)]
#[test]
fn move_10_a_symbolic_link_or_a_place_outside() {
    use std::os::unix::fs::symlink;
    let project = Project::new("10", &[car(), paper()]);
    write(&project.0, "other/a.md", "# A\n");
    fs::create_dir(project.root().join("guides")).unwrap();
    symlink("../../other/a.md", project.root().join("guides/shared.md")).unwrap();
    symlink("../insurance/car.md", project.root().join("guides/car.md")).unwrap();
    project.refuses(
        &["guides/shared.md", "guides/b.md"],
        "guides/shared.md is a link that leaves the collection. Nothing written.",
    );
    project.refuses(
        &["guides/car.md", "guides/b.md"],
        "guides/car.md is a link to insurance/car.md. Nothing written. Move that file.",
    );
    project.refuses(
        &["../other/a.md", "guides/b.md"],
        "../other/a.md lies outside docs/. Nothing written.",
    );
    project.refuses(
        &[OLD, "../other/car.md"],
        "../other/car.md lies outside docs/. Nothing written.",
    );
    // The link would lead nowhere, and Lore does not change it.
    project.refuses(
        &[OLD, NEW],
        "1 link would break and Lore may not change it: guides/car.md (a symbolic link). \
         Nothing moved. To move all the same, add --leave-broken.",
    );
}

#[test]
fn move_11_a_whole_folder() {
    let project = Project::new("11", &[car(), paper()]);
    project.refuses(
        &["insurance", "bills"],
        "move takes one document. For a folder, call it for each document. Nothing written.",
    );
    project.refuses(
        &["insurance/gone.md", NEW],
        "insurance/gone.md: no such file or folder. Nothing written.",
    );
    fs::create_dir(project.root().join("inbox")).unwrap();
    project.refuses(
        &[OLD, "inbox/"],
        "inbox/ is a folder. Nothing written. Give the whole new name, such as inbox/car.md.",
    );
    project.refuses(
        &[OLD, "insurance/car-2026"],
        "insurance/car-2026 is no name for a document. Nothing written. Let it end in .md.",
    );
}

#[test]
fn move_13_a_record_of_codeflow() {
    let task = "project-management/tasks/TSK-012.md";
    let project = Project::new(
        "13",
        &[car(), paper(), (task, "[a](/insurance/car.md)\n".into())],
    );
    project.put(".codeflow/project.toml", "");
    let message = "project-management/tasks/TSK-012.md belongs to CodeFlow. Nothing written. Use \
                   codeflow task status.";
    project.refuses(&[task, "notes/a.md"], message);
    project.refuses(&[OLD, task], message);
    // G19: a link in it breaks, because no command writes it.
    let message = "1 link would break and Lore may not change it: \
                   project-management/tasks/TSK-012.md:1. Nothing moved. To move all the same, \
                   add --leave-broken.";
    project.refuses(&[OLD, NEW], message);
}

#[test]
fn move_14_unused_definitions_blanks_titles_and_angle_brackets() {
    let body = |name: &str, blank: &str| {
        format!(
            "[a]( {name} \"The car\" ) [b](<../insurance/{blank}>) [d]({name}#a 'x')\n\n\
             [c]: {name} \"The car\""
        )
    };
    let project = Project::new(
        "14",
        &[
            ("insurance/my car.md", page("insurance", "# none", "# a")),
            guide(
                "guides/a.md",
                &body("../insurance/my%20car.md", "my car.md"),
            ),
        ],
    );
    project.moves(&["insurance/my car.md", "insurance/our car.md"]);
    let new = body("../insurance/our%20car.md", "our car.md");
    assert_eq!(project.text("guides/a.md"), guide("", &new).1);
}

#[test]
fn move_15_other_endings_of_markdown() {
    let link = "[a](../insurance/car.md)";
    let project = Project::new(
        "15",
        &[
            car(),
            paper(),
            ("notes/OLD.MD", page("note", "# none", link)),
            ("notes/b.markdown", page("note", "# none", link)),
        ],
    );
    project.moves(&[OLD, NEW]);
    let new = page("note", "# none", "[a](../insurance/car-2026.md)");
    assert_eq!(project.text("notes/OLD.MD"), new);
    assert_eq!(project.text("notes/b.markdown"), new);
}

#[test]
fn move_16_links_in_files_that_lore_may_not_write() {
    let about = page("note", "about: ../insurance/car.md", "# A");
    let project = Project::new(
        "16",
        &[
            car(),
            paper(),
            ("drafts/x.md", "\n\n[a](../insurance/car.md)\n".into()),
            ("notes/a.md", about),
        ],
    );
    let readme = "# Top\n\n[a](docs/insurance/car.md) [b](docs/notes/a.md)\n";
    write(&project.0, "README.md", readme);
    write(&project.0, "docs-old/a.md", "[a](/docs/insurance/car.md)\n");
    let places = "drafts/x.md:3, ../README.md:3, ../docs-old/a.md:1";
    project.refuses(
        &[OLD, NEW],
        &format!(
            "3 links would break and Lore may not change them: {places}. Nothing moved. To move \
             all the same, add --leave-broken."
        ),
    );
    let shown = project.moves_with(&[OLD, NEW, "--leave-broken"], 1);
    let line = format!("3 links would be broken now: {places}.\n");
    assert!(shown.contains(&line), "{shown}");
    assert_eq!(
        fs::read_to_string(project.0.join("README.md")).unwrap(),
        readme
    );
    let about = page("note", "about: ../insurance/car-2026.md", "# A");
    assert_eq!(project.text("notes/a.md"), about);
}

#[test]
fn move_17_files_that_cannot_be_read_as_they_should() {
    let project = Project::new("17", &[car(), paper()]);
    let broken =
        |label: &str| format!("---\ntype: guide\n{label}\n---\n\n[a](/insurance/car.md)\n");
    for label in [
        "about: [../insurance/car.md",
        "about: [../insurance/c%61r.md",
        "about: [\"../insurance/\\x63ar.md\"",
    ] {
        project.put(".notes/a.md", broken(label));
        project.refuses(
            &[OLD, NEW],
            "Cannot verify links in .notes/a.md:3: its labels cannot be read and may name \
             insurance/car.md. Nothing moved. Repair the labels, then run again.",
        );
    }
    let next = "Nothing moved. Save it as UTF-8, then run again.";
    project.put(".notes/a.md", b"\xff[a](/insurance/car.md)\n");
    let message = format!("Cannot verify links in .notes/a.md: not UTF-8. {next}");
    project.refuses(&[OLD, NEW], &message);
    // A file with broken or duplicate labels is left alone and named (G10),
    // even when its body links to the moved document and its frontmatter does
    // not mention the old path.
    for broken_text in [
        broken("about: [../insurance/bus.md"),
        "---\ntype: guide\ntype: guide\n---\n\n[a](/insurance/car.md)\n".to_string(),
    ] {
        let project = Project::new("17-broken-body", &[car(), paper()]);
        project.put(".notes/a.md", &broken_text);
        project.refuses(
            &[OLD, NEW],
            "1 link would break and Lore may not change it: .notes/a.md:6 (labels that cannot be \
             read). Nothing moved. To move all the same, add --leave-broken.",
        );
        assert_eq!(project.text(".notes/a.md"), broken_text);
        let shown = project.moves_with(&[OLD, NEW, "--leave-broken"], 1);
        assert!(
            shown.contains(
                "1 link would be broken now: .notes/a.md:6 (labels that cannot be read)."
            ),
            "{shown}"
        );
        assert_eq!(project.text(".notes/a.md"), broken_text);
    }
}

#[test]
fn move_17_and_g10_the_document_itself_has_broken_labels() {
    let project = Project::new("17-own", &[(OLD, "---\ntype: a: b\n---\n".into())]);
    let out = project.lore(&["move", OLD, NEW, "--write"]);
    assert_eq!(out.code, 2);
    let start = "lore: insurance/car.md:2: the frontmatter cannot be read";
    assert!(out.stderr.starts_with(start), "{}", out.stderr);
    assert!(out.stderr.ends_with("Nothing written.\n") && project.has(OLD));
}

#[test]
fn move_18_a_name_that_fitted_two_files_stays() {
    let project = Project::new(
        "18",
        &[
            ("notes/a.md", page("note", "# none", "# A")),
            guide("guides/a.md", "# A"),
            ("notes/x.md", page("note", "# none", "[[a]]")),
        ],
    );
    let shown = project.moves_with(&["notes/a.md", "notes/b.md"], 0);
    let line = "listed  notes/x.md:8: [[a]] fits two files, not changed\n";
    assert!(shown.contains(line), "{shown}");
    assert_eq!(project.text("notes/x.md"), page("note", "# none", "[[a]]"));
}

#[test]
fn move_19_a_name_would_lead_to_another_document() {
    let note = |body: &str| page("note", "# none", body);
    let project = Project::new(
        "19",
        &[
            ("notes/idea.md", note("# Idea")),
            guide("guides/plan.md", "# Plan"),
            ("notes/x.md", note("[[idea]] [[plan]]")),
        ],
    );
    let files = "guides/plan.md and notes/plan.md";
    let message =
        format!("notes/x.md:8: [[plan]] would fit {files}. Nothing written. Give another name.");
    project.refuses(&["notes/idea.md", "notes/plan.md"], &message);
    project.moves(&["notes/idea.md", "notes/thought.md"]);
    assert_eq!(project.text("notes/x.md"), note("[[thought]] [[plan]]"));
}

#[test]
fn move_20_signs_in_the_new_name_and_two_forms_of_a_letter() {
    let project = Project::new(
        "20",
        &[
            ("insurance/B\u{fc}s.md", page("insurance", "# none", "# A")),
            guide(
                "guides/a.md",
                "[a](../insurance/B%C3%BCs.md) [b](/insurance/Bu\u{308}s.md)",
            ),
        ],
    );
    let new = "insurance/b [1] #50%.md";
    project.moves(&["insurance/B\u{fc}s.md", new]);
    let body =
        "[a](../insurance/b%20%5B1%5D%20%2350%25.md) [b](/insurance/b%20%5B1%5D%20%2350%25.md)";
    assert_eq!(project.text("guides/a.md"), guide("", body).1);
    let shown = project.moves(&[new, "insurance/car (2026).md"]);
    assert!(
        shown.contains("-> ../insurance/car%20(2026).md\n"),
        "{shown}"
    );
}

#[test]
fn move_21_a_file_that_is_no_document() {
    let picture = guide("guides/a.md", "![x](x.png)");
    let project = Project::new(
        "21",
        &[car(), paper(), picture, ("guides/x.png", "x".into())],
    );
    project.refuses(
        &["insurance/car.pdf", "insurance/b.pdf"],
        "insurance/car.pdf belongs to a note. Nothing moved. Move the note insurance/car.md.",
    );
    project.refuses(
        &["guides/x.png", "guides/y.png"],
        "guides/x.png is no Markdown file. Nothing moved. Move it by hand; lore check then names \
         the links to correct.",
    );
}

#[test]
fn move_22_files_with_other_names_go_along() {
    let label = "resource: [car.pdf, back.jpg, ../notes/far.pdf]";
    let own = page("insurance", label, "# Car");
    let project = Project::new(
        "22",
        &[
            (OLD, own),
            paper(),
            ("insurance/back.jpg", "\u{0}jpg".into()),
            ("notes/far.pdf", "x".into()),
        ],
    );
    let shown = project.moves(&[OLD, "insurance/2026/bus.md"]);
    let head = "move insurance/car.md, car.pdf, back.jpg -> insurance/2026/bus.md, bus.pdf, \
                back.jpg; 2 links in 1 document change\n";
    assert!(shown.starts_with(head), "{shown}");
    let label = "resource: [bus.pdf, back.jpg, ../../notes/far.pdf]";
    let own = page("insurance", label, "# Car");
    assert_eq!(project.text("insurance/2026/bus.md"), own);
    assert!(project.has("insurance/2026/back.jpg") && project.has("notes/far.pdf"));
    project.put("insurance/back.jpg", "another");
    project.refuses(
        &["insurance/2026/bus.md", OLD],
        "insurance/back.jpg exists. Nothing written. Give another name.",
    );
}

#[test]
fn move_23_an_address_of_the_website() {
    let project = Project::new(
        "23",
        &[
            guide("guides/colour.md", "# Colour"),
            guide("guides/css.md", "[a](/docs/css/colour)"),
        ],
    );
    let settings = format!("addresses: [{{begins: /docs/css, folder: guides}}]\n{SETTINGS}");
    project.put("lore.yaml", settings);
    let args = ["guides/colour.md", "guides/color.md"];
    project.refuses(
        &args,
        "1 link would break and Lore may not change it: guides/css.md:8 (/docs/css/colour). \
         Nothing moved. To move all the same, add --leave-broken.",
    );
    let shown = project.moves_with(&[args[0], args[1], "--leave-broken"], 1);
    assert!(
        shown.contains("1 link would be broken now: guides/css.md:8"),
        "{shown}"
    );
}

#[test]
fn move_24_the_index_is_made_anew() {
    let project = Project::new("24", &[car(), paper()]);
    let index = ["index", "--output", "index.md", "--manifest", "index.json"];
    assert_eq!(project.lore(&index).code, 0);
    let before = project.text("index.md");
    let shown = project.moves(&[OLD, NEW]);
    assert!(
        shown.contains("\nindex.md is out of date. Run lore index.\n"),
        "{shown}"
    );
    assert!(
        shown.contains("\nindex.json is out of date. Run lore index.\n"),
        "{shown}"
    );
    assert_eq!(project.text("index.md"), before);
    project.refuses(
        &["index.md", "notes/index.md"],
        "index.md is written by lore index. Nothing written.",
    );
}

#[test]
fn move_25_one_folder_below_is_allowed_and_no_second_one() {
    let bill = page("bill", "# none", "# A");
    let project = Project::new("25", &[("bills/a.md", bill)]);
    project.refuses(
        &["bills/a.md", "bills/2026/12/a.md"],
        "bills/2026/12/ is two levels below bills/. Nothing written. One level is allowed.",
    );
    project.moves(&["bills/a.md", "bills/2026/a.md"]);
    assert!(project.has("bills/2026/a.md"));
}

#[test]
fn move_27_two_notes_share_one_file() {
    let other = page("bill", "resource: ../insurance/car.pdf", "# Tax");
    let project = Project::new("27", &[car(), paper(), ("bills/car.md", other)]);
    project.refuses(
        &[OLD, NEW],
        "insurance/car.pdf is shared by insurance/car.md and bills/car.md. Nothing written. \
         Resolve that before moving it.",
    );
}

/// A file that a note needs stays, also if Lore may not write that note. Its
/// name is not said if the settings exclude it.
#[test]
fn move_27_an_excluded_note_shares_the_file() {
    let project = Project::new("27-excluded", &[car(), paper()]);
    let note = "drafts/tax.md";
    let label = page("bill", "resource: ../insurance/car.pdf", "# Tax");
    let two_titles = label.replace("title: A", "title: A\ntitle: B");
    let not_utf8 = [label.as_bytes(), b"\xff\n"].concat();
    let shares = "insurance/car.pdf is shared by insurance/car.md and an excluded note. Nothing \
                  written. Resolve that before moving it.";
    let may_share = "insurance/car.pdf may be shared by insurance/car.md and an excluded note, \
                     whose labels cannot be read. Nothing written. Resolve that before moving it.";
    for (text, message) in [
        (label.clone().into_bytes(), shares),
        (not_utf8, shares),
        (two_titles.into_bytes(), may_share),
    ] {
        project.put(note, text);
        project.refuses(&[OLD, NEW], message);
        project.refuses(&[OLD, NEW, "--leave-broken"], message);
    }
    // One around the collection is no secret of the settings.
    fs::remove_file(project.root().join(note)).unwrap();
    let around = "---\nresource: docs/insurance/car.pdf\n---\n";
    write(&project.0, "tax.md", around);
    project.refuses(
        &[OLD, NEW, "--leave-broken"],
        "insurance/car.pdf is shared by insurance/car.md and ../tax.md. Nothing written. Resolve \
         that before moving it.",
    );
    // A link in the text needs no note.
    write(&project.0, "tax.md", "[a](docs/insurance/car.pdf)\n");
    project.moves_with(&[OLD, NEW, "--leave-broken"], 1);
}

#[test]
fn a_document_goes_into_no_folder_that_lore_does_not_read() {
    let free = page("free", "# none", "# A");
    let project = Project::new("unread", &[("a.md", free)]);
    let types = "types:\n  free: {required: [type, title, date]}\n";
    project.put("lore.yaml", SETTINGS.replace("types:\n", types));
    for new in [
        ".git/a.md",
        ".GIT/a.md",
        "notes/.git/a.md",
        "notes/.Git/b/a.md",
    ] {
        let message = format!(
            "{new} would lie in a folder .git, which Lore never reads. Nothing written. Give \
             another name."
        );
        project.refuses(&["a.md", new], &message);
    }
    let excluded = "drafts/a.md is excluded in lore.yaml. Nothing written. Give another name.";
    project.refuses(&["a.md", "drafts/a.md"], excluded);
    // On many disks this is the same folder.
    project.put("drafts/x.md", "x\n");
    let capitals = "Drafts/a.md: drafts exists (capitals differ). Nothing written. Give another \
                    name.";
    let real = if project.has("DRAFTS") {
        excluded
    } else {
        capitals
    };
    project.refuses(&["a.md", "Drafts/a.md"], real);
    project.moves(&["a.md", "notes/.github/a.md"]);
}

#[test]
fn a_file_does_not_go_along_to_an_excluded_place() {
    let project = Project::new("excluded-new", &[car(), paper()]);
    let exclude = "exclude: [\"insurance/old/*.pdf\", ";
    project.put("lore.yaml", SETTINGS.replace("exclude: [", exclude));
    project.refuses(
        &[OLD, "insurance/old/car.md"],
        "insurance/old/car.pdf is excluded in lore.yaml. Nothing written. Give another name.",
    );
}

#[test]
fn a_link_out_of_the_collection_that_leads_nowhere_stays_and_is_named() {
    let body = "[a](../../gone.pdf) [b](../../here.pdf) [c](../../HERE.pdf)";
    let bill = page("bill", "about: ../../gone.md", body);
    let project = Project::new("outside-gone", &[("bills/a.md", bill)]);
    write(&project.0, "here.pdf", "x");
    let new = "bills/2026/a.md";
    let shown = project.moves_with(&["bills/a.md", new], 0);
    for (line, link) in [
        (5, "about: ../../gone.md"),
        (8, "../../gone.pdf"),
        (8, "../../HERE.pdf"),
    ] {
        let line = format!(
            "listed  bills/a.md:{line}: {link} led to no file before the move, not changed\n"
        );
        assert!(shown.contains(&line), "{line}{shown}");
    }
    let body = body.replace("../../here", "../../../here");
    let now = page("bill", "about: ../../gone.md", &body);
    assert_eq!(project.text(new), now);
    // In the same folder such a link means what it meant.
    let shown = project.moves_with(&[new, "bills/2026/b.md"], 0);
    assert!(!shown.contains("listed"), "{shown}");
}

/// The umlaut is stored in the other form afterwards. A link in the old form
/// may work on this disk and not on the next one.
#[test]
fn a_letter_that_is_stored_anew_is_so_in_the_links_too() {
    let (old, new) = ("notes/Bu\u{308}s.md", "notes/B\u{fc}s.md");
    let body = |name: &str| format!("[a](/{name}#a) [b](/notes/B%C3%BCs.md)\n\n# A");
    let about = |name: &str| format!("about: /{name}");
    let project = Project::new(
        "stored",
        &[
            (old, page("note", "# none", &body(old))),
            ("guides/a.md", page("guide", &about(old), &body(old))),
        ],
    );
    project.moves(&[old, new]);
    let expected = page("guide", &about(new), &body(new));
    assert_eq!(project.text("guides/a.md"), expected);
    let names = fs::read_dir(project.root().join("notes")).unwrap();
    let names: Vec<_> = names.map(|name| name.unwrap().file_name()).collect();
    assert_eq!(names, ["B\u{fc}s.md"]);
    assert_eq!(project.text(new), page("note", "# none", &body(new)));
}

#[test]
fn g25_an_empty_file_with_a_name_of_lore_stays_and_is_named() {
    let project = Project::new("g25", &[car(), paper()]);
    project.put(".lore-123-0.tmp", "");
    let out = project.lore(&["move", OLD, NEW, "--write"]);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let line = "Not removed: .lore-123-0.tmp. It has the name of a file that Lore makes for a \
                moment, but nothing shows that Lore made it. Look at it.\n";
    assert!(out.stdout.contains(line), "{}", out.stdout);
    assert_eq!(project.text(".lore-123-0.tmp"), "");
}

#[cfg(unix)]
#[test]
fn g14_settings_behind_a_link_out_are_refused() {
    let project = Project::new("g14", &[car(), paper()]);
    // Its text would be a fault in the settings. No message may show it.
    write(&project.0, "other/lore.yaml", "foreign_key: 1\n");
    let settings = project.root().join("lore.yaml");
    fs::remove_file(&settings).unwrap();
    std::os::unix::fs::symlink("../other/lore.yaml", settings).unwrap();
    project.refuses(
        &[OLD, NEW],
        "lore.yaml is a link that leads out of the collection. Put the file itself there.",
    );
}

#[test]
fn g9_a_saved_preview_holds_for_the_same_files_only() {
    let project = Project::new(
        "g9",
        &[
            car(),
            paper(),
            guide("guides/a.md", "[a](/insurance/car.md)"),
        ],
    );
    let save = |file: &str| project.lore(&["move", OLD, NEW, "--save-preview", file]);
    let write = |file: &str| project.lore(&["move", OLD, NEW, "--preview", file, "--write"]);
    let saved = save("../p.json");
    assert_eq!((saved.code, &*saved.stderr), (0, ""));
    let stale = "Nothing written. Save a new one with --save-preview.\n";
    // Any page counts, for it might have got a link.
    project.put("notes/new.md", "# New\n");
    let before = snapshot(&project.0);
    let out = write("../p.json");
    let message = format!(
        "lore: Preview is stale: notes/new.md is in this call and not in the preview. {stale}"
    );
    assert_eq!((out.code, out.stderr), (2, message));
    // Also if the changed file would stop the move by itself.
    project.put("notes/new.md", b"\xff");
    assert!(write("../p.json")
        .stderr
        .contains("Preview is stale: notes/new.md"));
    fs::remove_file(project.root().join("notes/new.md")).unwrap();
    project.put("insurance/car.pdf", "%PDF 2");
    let out = write("../p.json");
    assert!(out.stderr.contains("Preview is stale: "), "{}", out.stderr);
    assert_eq!(snapshot(&project.0).len(), before.len() - 1);
    // A preview inside the collection is no text that names the document.
    let saved = save("p2.json");
    assert!(!saved.stdout.contains("Not changed"), "{}", saved.stdout);
    let out = write("p2.json");
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(
        out.stdout.ends_with("; 2 links in 2 documents changed\n"),
        "{}",
        out.stdout
    );
}

#[test]
fn g12_a_byte_order_mark_and_windows_line_ends_stay() {
    let text = |name: &str| {
        let text = page("guide", &format!("about: ../insurance/{name}"), "[[X]]");
        let text = text.replace("[[X]]", &format!("a\n[a](../insurance/{name})  \nend"));
        format!("\u{feff}{}", text.replace('\n', "\r\n").trim_end())
    };
    let project = Project::new("g12", &[car(), paper(), ("guides/a.md", text("car.md"))]);
    project.moves(&[OLD, NEW]);
    assert_eq!(project.text("guides/a.md"), text("car-2026.md"));
}

#[test]
fn g21_the_record_of_another_run_stops_the_move() {
    let project = Project::new("g21", &[car(), paper()]);
    let root = project.root();
    let init = call_of_init(&root, "personal-affairs");
    let other = "lore move notes/a.md notes/b.md --write";
    let leave = |command: &str, names: &[&str], call: &str| {
        let text = record(&root, (command, names), call, &[]).to_string();
        project.put(".lore-unfinished.json", text);
    };
    for (command, names, call) in [
        ("init", &["personal-affairs"][..], &*init),
        ("move", &["notes/a.md", "notes/b.md"], other),
    ] {
        leave(command, names, call);
        let message = format!(
            "Finish the {command} first: {}",
            lore_core::unfinished::show_call(call)
        );
        project.refuses(&[OLD, NEW], &message);
    }
    // A call that Lore itself does not write.
    leave("put", &[OLD, NEW], "lore put x");
    project.refuses(
        &[OLD, NEW],
        ".lore-unfinished.json is there, but this version of Lore cannot read it. Nothing \
         written. Finish the earlier run with the version that began it.",
    );
}

#[test]
fn g13_no_document_grows_past_what_lore_reads() {
    let body = format!("[a](/insurance/car.md) {}", "x".repeat(200));
    let (name, text) = guide("guides/a.md", &body);
    let project = Project::new("g13", &[car(), paper(), (name, text.clone())]);
    let limit = |bytes: usize| {
        let settings = format!("max_file_bytes: {bytes}\n{SETTINGS}");
        project.put("lore.yaml", settings);
    };
    limit(text.len() - 1);
    let message = format!(
        "Cannot verify links in guides/a.md: larger than {} bytes. Nothing moved. Raise \
         max_file_bytes in lore.yaml, then run again.",
        text.len() - 1
    );
    project.refuses(&[OLD, NEW], &message);
    // The new link is longer by the year.
    limit(text.len());
    let message = format!(
        "guides/a.md would be larger than {} bytes. Nothing written. Raise max_file_bytes in \
         lore.yaml.",
        text.len()
    );
    project.refuses(&[OLD, NEW], &message);
    limit(text.len() + "-2026".len());
    project.moves(&[OLD, NEW]);
}

/// The record belongs to another program by the settings alone, and a type that
/// comes from the folder stays with it.
#[test]
fn g19_the_set_codeflow_guards_its_records_and_folders() {
    let task = "project-management/tasks/TSK-012.md";
    let decision = "docs/decisions/ADR-0001-a.md";
    let project = Project::new(
        "g19",
        &[
            (task, "# A\n".into()),
            (decision, "---\nid: ADR-0001\n---\n\n# A\n".into()),
        ],
    );
    project.put("lore.yaml", "extends: codeflow\n");
    let message = format!("{task} belongs to CodeFlow. Nothing written. Change it there.");
    project.refuses(&[task, "docs/guides/a.md"], &message);
    let out = project.lore(&["move", decision, "docs/guides/a.md"]);
    let cause = "docs/guides/ is not a folder for the type decision.";
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert!(out.stderr.contains(cause), "{}", out.stderr);
}

#[test]
fn g35_a_private_text_in_a_link_is_hidden() {
    // Put together here, so that no file of this repository holds a key.
    let key = ["ghp_", &"a1B2".repeat(9)].concat();
    let project = Project::new(
        "g35",
        &[
            car(),
            paper(),
            guide("guides/a.md", &format!("[a](/insurance/car.md#{key})")),
        ],
    );
    let shown = project.moves_with(&[OLD, NEW], 0);
    assert!(!shown.contains(&key), "{shown}");
    assert!(shown.contains("guides/a.md:8: [hidden: "), "{shown}");
    assert!(project
        .text("guides/a.md")
        .contains(&format!("car-2026.md#{key}")));
}

#[test]
fn g18_a_name_that_begins_with_a_dash_and_a_wrong_call() {
    let project = Project::new("g18", &[("notes/a.md", page("note", "# none", "# A"))]);
    project.put("-b.md", page("note", "# none", "# B"));
    project.moves(&["--", "-b.md", "-c.md"]);
    for (args, message) in [
        (
            &["notes/a.md"][..],
            "name the document and its new name, as OLD NEW",
        ),
        (
            &["a", "b", "c"],
            "move takes one document and its new name.",
        ),
        (&["-c.md", "b.md"], "unknown option -c.md"),
        (&["a", "b", "--write=yes"], "unknown option --write"),
    ] {
        let out = project.lore(&[&["move"], args].concat());
        assert_eq!(out.code, 2);
        assert!(out.stderr.contains(message), "{}", out.stderr);
    }
}

#[cfg(unix)]
#[test]
fn move_second_try_keeps_0444_and_verifies_copy_on_unreadable_source() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |m| fs::Permissions::from_mode(m);
    let stopped_move = |tag: &str| {
        let doc = page("insurance", "# none", "# Car");
        let project = Project::new(tag, &[(OLD, doc.clone()), (NEW, doc.clone())]);
        let root = project.root();
        let sum = {
            let mut preview = lore_edit::preview::Preview::new("move", std::path::Path::new("."));
            preview.reads("doc", doc.as_bytes());
            let file = project.0.join("sum.json");
            preview.save(&file).unwrap();
            let saved: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            fs::remove_file(file).unwrap();
            saved["read"]["doc"].as_str().unwrap().to_string()
        };
        let call = format!("lore move {OLD} {NEW} --write");
        let mut rec = record(
            &root,
            ("move", &[OLD, NEW]),
            &call,
            &[(NEW, false), (OLD, false)],
        );
        for w in rec["writes"].as_array_mut().unwrap() {
            w["sha256"] = serde_json::json!(sum);
        }
        if let Some((dev, ino)) = lore_edit::outputs::file_id(&root.join(NEW)) {
            rec["writes"][0]["device"] = serde_json::json!(dev);
            rec["writes"][0]["file"] = serde_json::json!(ino);
        }
        project.put(".lore-unfinished.json", rec.to_string());
        (project, doc)
    };

    // An existing 0444 destination stays 0444 on retry even when the source is 0600.
    let (project, _) = stopped_move("retry-0444");
    let old = project.root().join(OLD);
    let new = project.root().join(NEW);
    fs::set_permissions(&old, mode(0o600)).unwrap();
    fs::set_permissions(&new, mode(0o444)).unwrap();
    let out = project.lore(&["move", OLD, NEW, "--write"]);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(!old.exists());
    assert_eq!(
        fs::metadata(&new).unwrap().permissions().mode() & 0o777,
        0o444
    );
    fs::set_permissions(&new, mode(0o644)).unwrap();

    // When the source cannot be read on a second try, Lore restricts its own
    // copy and leaves an editor-exchanged copy alone.
    let (project, doc) = stopped_move("retry-unreadable");
    let old = project.root().join(OLD);
    let new = project.root().join(NEW);
    fs::set_permissions(&old, mode(0o000)).unwrap();
    if fs::File::open(&old).is_ok() {
        fs::set_permissions(&old, mode(0o644)).unwrap();
        eprintln!("skipped: this user may read mode 000 files");
        return;
    }
    fs::set_permissions(&new, mode(0o644)).unwrap();
    let out = project.lore(&["move", OLD, NEW, "--write"]);
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stderr
            .contains(&format!("{NEW} was made readable for its owner only.")),
        "{}",
        out.stderr
    );
    assert_eq!(
        fs::metadata(&new).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let editor = project.root().join("insurance/editor.md");
    fs::write(&editor, &doc).unwrap();
    fs::set_permissions(&editor, mode(0o644)).unwrap();
    fs::rename(&editor, &new).unwrap();
    let out = project.lore(&["move", OLD, NEW, "--write"]);
    fs::set_permissions(&old, mode(0o644)).unwrap();
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stderr.contains(&format!(
            "{NEW} was left alone because it is not the file Lore wrote."
        )) && !out.stderr.contains("was made readable"),
        "{}",
        out.stderr
    );
    assert_eq!(
        fs::metadata(&new).unwrap().permissions().mode() & 0o777,
        0o644
    );
}
