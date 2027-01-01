//! Helpers shared by the integration tests. Every tree a test builds lives
//! under Cargo's per-target scratch folder, never in the source tree.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// Default time limit for a `lore` invocation in integration tests.
pub const LORE_TIMEOUT: Duration = Duration::from_secs(30);

/// Kills the entire process group of `pid` on Unix (when spawned with
/// [`spawn_lore`]), so both the direct child and any processes it started end.
#[cfg(unix)]
pub fn kill_process_group(pid: u32) {
    if let Ok(raw) = i32::try_from(pid) {
        if raw > 1 {
            if let Some(pgid) = rustix::process::Pid::from_raw(raw) {
                let _ = rustix::process::kill_process_group(pgid, rustix::process::Signal::KILL);
            }
        }
    }
}

#[cfg(not(unix))]
pub fn kill_process_group(_pid: u32) {}

/// Spawns `cmd` in its own process group on Unix so [`kill_process_group`]
/// terminates both the child and anything it starts.
pub fn spawn_lore(cmd: &mut Command) -> Child {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().expect("lore runs")
}

/// Kills and reaps a spawned child (and its process group on Unix) by its
/// stored handle/PID if dropped before it exits, so a test never leaves a
/// detached `lore` running.
struct ChildGuard {
    child: Child,
    pid: u32,
    exited: bool,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !self.exited {
            kill_process_group(self.pid);
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn drain_pipe(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    rx
}

fn drain_after_kill(rx: Option<mpsc::Receiver<Vec<u8>>>) -> Vec<u8> {
    rx.and_then(|rx| rx.recv_timeout(Duration::from_secs(1)).ok())
        .unwrap_or_default()
}

/// Waits up to `timeout` for `child` and its piped stdout/stderr to finish.
///
/// Piped streams are waited to EOF BEFORE calling `try_wait()` to reap the
/// leader: while the leader is unreaped its PID/PGID cannot be reused by the
/// OS, so signaling the process group on timeout (whether caused by the leader
/// or a descendant holding a pipe open) can never hit an unrelated process.
/// Once the leader is reaped, no process-group signal is sent.
fn wait_inner(mut child: Child, timeout: Duration) -> Result<std::process::Output, (u32, Vec<u8>)> {
    let pid = child.id();
    let mut out_rx = child.stdout.take().map(drain_pipe);
    let mut err_rx = child.stderr.take().map(drain_pipe);
    let mut out_buf = if out_rx.is_none() {
        Some(Vec::new())
    } else {
        None
    };
    let mut err_buf = if err_rx.is_none() {
        Some(Vec::new())
    } else {
        None
    };
    let mut guard = ChildGuard {
        child,
        pid,
        exited: false,
    };
    let deadline = Instant::now() + timeout;

    // 1. Wait for piped stdout/stderr EOF while the leader is still unreaped.
    while out_buf.is_none() || err_buf.is_none() {
        if out_buf.is_none() {
            if let Some(rx) = out_rx.as_ref() {
                match rx.try_recv() {
                    Ok(buf) => {
                        out_buf = Some(buf);
                        out_rx = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        out_buf = Some(Vec::new());
                        out_rx = None;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        }
        if err_buf.is_none() {
            if let Some(rx) = err_rx.as_ref() {
                match rx.try_recv() {
                    Ok(buf) => {
                        err_buf = Some(buf);
                        err_rx = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        err_buf = Some(Vec::new());
                        err_rx = None;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        }
        if out_buf.is_some() && err_buf.is_some() {
            break;
        }
        if Instant::now() >= deadline {
            kill_process_group(guard.pid);
            let _ = guard.child.kill();
            let _ = guard.child.wait();
            guard.exited = true;
            let stderr = err_buf.unwrap_or_else(|| drain_after_kill(err_rx));
            let _ = out_buf.unwrap_or_else(|| drain_after_kill(out_rx));
            return Err((guard.pid, stderr));
        }
        thread::sleep(Duration::from_millis(10));
    }

    // 2. Pipes are closed; wait for the leader to exit and reap it.
    let status = loop {
        match guard.child.try_wait().expect("poll lore child") {
            Some(status) => {
                guard.exited = true;
                break status;
            }
            None if Instant::now() >= deadline => {
                kill_process_group(guard.pid);
                let _ = guard.child.kill();
                let _ = guard.child.wait();
                guard.exited = true;
                let stderr = err_buf.unwrap_or_default();
                return Err((guard.pid, stderr));
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    };

    Ok(std::process::Output {
        status,
        stdout: out_buf.unwrap_or_default(),
        stderr: err_buf.unwrap_or_default(),
    })
}

/// Waits up to `timeout` for `child`, draining any piped stdout/stderr on
/// separate threads within the same deadline. Returns `None` after killing the
/// child's process group (before reaping) if the child or its pipes exceed
/// `timeout`.
pub fn try_wait_output(child: Child, timeout: Duration) -> Option<std::process::Output> {
    wait_inner(child, timeout).ok()
}

/// Waits up to `timeout` for `child`, draining any piped stdout/stderr on
/// separate threads within the same deadline. If the child or its pipes exceed
/// `timeout`, ends its process group (before reaping) and child handle by
/// stored PID, reaps it, and panics.
pub fn wait_output(child: Child, timeout: Duration) -> std::process::Output {
    match wait_inner(child, timeout) {
        Ok(output) => output,
        Err((pid, stderr)) => panic!(
            "lore process pid={pid} exceeded {}s time limit and was killed; stderr: {}",
            timeout.as_secs(),
            String::from_utf8_lossy(&stderr)
        ),
    }
}

/// Runs `cmd` with null stdin, piped stdout/stderr, and [`LORE_TIMEOUT`].
pub fn run_lore(cmd: &mut Command) -> std::process::Output {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    wait_output(spawn_lore(cmd), LORE_TIMEOUT)
}

/// Runs `cmd` with null stdin, null stdout, piped stderr, and `timeout`,
/// returning `None` if it exceeds `timeout`.
pub fn run_in_time(cmd: &mut Command, timeout: Duration) -> Option<std::process::Output> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    try_wait_output(spawn_lore(cmd), timeout)
}

/// The fixed date every fixture is checked against.
pub const AS_OF: &str = "2026-06-30";

/// The standard settings for generated trees. No page is left alone, so that
/// a `README.md` counts like every other document.
pub const CONFIG: &str = "\
without_labels: []
checks: {orphans: stop, unlabelled: stop}
labels:
  owner: {form: text}
  status: {form: word}
  source: {form: text}
  last_reviewed: {form: date}
types:
  note:
    required: [owner, status, source, last_reviewed]
    max_age_days: 30
  doc:
    required: [owner, status, source, last_reviewed]
    max_age_days: 365
";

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
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(args);
    let out = run_lore(&mut cmd);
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

/// How Lore shows a native path in stdout and stderr messages under the
/// current `HOME` (`~` prefix when inside `HOME`).
pub fn shown_path(path: &Path) -> String {
    lore_core::privacy::show_native_path(lore_core::Paths::Revealed, path)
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

/// An empty folder outside the source tree, removed at the end of its test.
pub struct Outside(PathBuf);

impl std::ops::Deref for Outside {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Outside {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// [`scratch`] for a test that must not see the Git repository and the
/// CodeFlow project of the source tree in the folders above.
pub fn outside(name: &str) -> Outside {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("lore-{name}-{}-{n}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    fs::create_dir(&dir).expect("create scratch");
    Outside(dir.canonicalize().expect("scratch"))
}

/// Writes `content` to `root/rel`, creating folders.
pub fn write(root: &Path, rel: &str, content: impl AsRef<[u8]>) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, content).expect("write file");
}

/// The record of an unfinished run, as Lore leaves it in the collection `root`.
pub fn record(
    root: &Path,
    (command, names): (&str, &[&str]),
    call: &str,
    writes: &[(&str, bool)],
) -> serde_json::Value {
    let write = |(path, written): &(&str, bool)| {
        serde_json::json!({
            "path": path,
            "written": written,
        })
    };
    serde_json::json!({
        "schema": "lore-unfinished/v1",
        "collection": lore_core::unfinished::mark_of(root),
        "command": command,
        "names": names,
        "call": call,
        "writes": writes.iter().map(write).collect::<Vec<_>>(),
    })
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

/// A document of the type `doc` with complete, fresh labels in eight lines and
/// an empty line below them, so that `body` begins on line 11. Its title is
/// the first line of `body` if that is a heading.
pub fn doc(body: &str) -> String {
    typed("doc", "2026-06-01", body)
}

/// Like [`doc`], of the type `note` and last reviewed on the given day.
pub fn note_reviewed(last_reviewed: &str, body: &str) -> String {
    typed("note", last_reviewed, body)
}

fn typed(doc_type: &str, last_reviewed: &str, body: &str) -> String {
    let heading = body.lines().next().and_then(|line| line.strip_prefix("# "));
    let title = heading.map_or("Untitled", str::trim);
    format!(
        "---\ntype: {doc_type}\ntitle: {title}\ndate: 2026-06-01\nowner: docs-team\n\
         status: active\nsource: synthetic\nlast_reviewed: {last_reviewed}\n---\n\n{body}"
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

/// The same without the times and sizes of the folders. A command that tries a
/// folder out makes a file there for a moment, and changes them with that.
pub fn without_folder_times(mut snapshot: Snapshot) -> Snapshot {
    for (kind, size, time, _) in snapshot.values_mut() {
        if kind == "dir" {
            (*size, *time) = (0, None);
        }
    }
    snapshot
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
        } else if meta.is_file() {
            "file".to_string()
        } else {
            "other".to_string()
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

/// `(path, "check/code")` pairs from a JSON report of `lore check` that shows
/// the paths: first the faults and hints, then as `input` what was not read.
pub fn codes(json: &str) -> Vec<(String, String)> {
    let report: serde_json::Value = serde_json::from_str(json).expect("valid JSON report");
    let not_read = report["not_read"].as_array().expect("not_read array");
    let not_read = not_read.iter().map(|f| {
        (
            f["path"].as_str().expect("path").to_string(),
            format!("input/{}", f["code"].as_str().expect("code")),
        )
    });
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
        .chain(not_read)
        .collect()
}
