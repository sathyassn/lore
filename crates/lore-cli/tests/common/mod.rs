//! Helpers shared by the integration tests. Every tree a test builds lives
//! under Cargo's per-target scratch folder, never in the source tree.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

/// The fixed date every fixture is checked against.
pub const AS_OF: &str = "2026-06-30";

/// The standard config for generated trees.
pub const CONFIG: &str = r#"{
  "types": [
    {"name": "note", "include": ["notes/**/*.md"], "max_age_days": 30},
    {"name": "doc", "include": ["**/*.md"], "max_age_days": 365}
  ]
}
"#;

pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stdout_bytes: Vec<u8>,
    pub stderr: String,
}

/// Runs the built `lore` binary.
pub fn lore<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let out = Command::new(env!("CARGO_BIN_EXE_lore"))
        .args(args)
        .output()
        .expect("lore runs");
    Output {
        code: out.status.code().expect("lore exits with a code"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stdout_bytes: out.stdout,
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// Runs `lore check <root> --as-of AS_OF` with extra arguments.
pub fn check(root: &Path, extra: &[&str]) -> Output {
    let mut args: Vec<std::ffi::OsString> =
        vec!["check".into(), root.into(), "--as-of".into(), AS_OF.into()];
    args.extend(extra.iter().map(Into::into));
    lore(args)
}

/// The repository's `fixtures/` folder.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// A fresh, empty scratch folder for one test.
pub fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("lore-tests")
        .join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("clear scratch");
    }
    fs::create_dir_all(&dir).expect("create scratch");
    dir
}

/// Writes `content` to `root/rel`, creating folders.
pub fn write(root: &Path, rel: &str, content: impl AsRef<[u8]>) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, content).expect("write file");
}

/// Copies a folder tree (regular files only).
pub fn copy_tree(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).expect("read fixture dir") {
        let entry = entry.expect("dir entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            fs::create_dir_all(&target).expect("create dir");
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

/// A document with complete, fresh frontmatter.
pub fn doc(body: &str) -> String {
    doc_reviewed("2026-06-01", body)
}

pub fn doc_reviewed(last_reviewed: &str, body: &str) -> String {
    format!(
        "---\nowner: docs-team\nstatus: active\nsource: synthetic\nlast_reviewed: {last_reviewed}\n---\n\n{body}"
    )
}

/// Kind, size, modification time and content of every entry.
pub type Snapshot = BTreeMap<PathBuf, (String, u64, Option<SystemTime>, Vec<u8>)>;

/// Every entry under `root` with its kind, size, modification time and
/// content, so a test can prove a run changed nothing.
pub fn snapshot(root: &Path) -> Snapshot {
    let mut out = BTreeMap::new();
    collect(root, &mut out);
    out
}

fn collect(dir: &Path, out: &mut Snapshot) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .expect("read dir")
        .map(|e| e.expect("entry"))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).expect("metadata");
        let kind = if meta.file_type().is_symlink() {
            format!(
                "link->{}",
                fs::read_link(&path).expect("read link").display()
            )
        } else if meta.is_dir() {
            "dir".to_string()
        } else {
            "file".to_string()
        };
        let content = if meta.is_file() {
            fs::read(&path).expect("read")
        } else {
            Vec::new()
        };
        out.insert(
            path.clone(),
            (kind, meta.len(), meta.modified().ok(), content),
        );
        if meta.is_dir() {
            collect(&path, out);
        }
    }
}

/// `(path, "check/code")` pairs from a revealed JSON report.
pub fn codes(json: &str) -> Vec<(String, String)> {
    let report: serde_json::Value = serde_json::from_str(json).expect("valid JSON report");
    report["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .map(|f| {
            (
                f["path"].as_str().expect("path").to_string(),
                format!(
                    "{}/{}",
                    f["check"].as_str().expect("check"),
                    f["code"].as_str().expect("code")
                ),
            )
        })
        .collect()
}
