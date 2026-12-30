//! What stops a command that writes before it looks at its work: a record of
//! CodeFlow, and a run that is not finished.

use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

use lore_core::config::record_type;
use lore_core::unfinished::{show_call, unfinished, Unclear};

pub use lore_core::unfinished::UNFINISHED;

/// The folders of CodeFlow in a project, each with the type of its records.
const RECORDS: [(&str, &str); 4] = [
    ("project-management/tasks", "task"),
    ("project-management/specs", "spec"),
    ("project-management/epics", "epic"),
    ("project-management/feedback", "feedback"),
];

/// The way to change a record of CodeFlow that lies at `inside` in the folder of
/// the type `holder`. A decision is not refused: CodeFlow has no command to
/// change it.
fn way_of_record(holder: &str, inside: &Path) -> Option<&'static str> {
    let parts: Option<Vec<&str>> = inside.iter().map(OsStr::to_str).collect();
    match record_type(holder, &parts?.join("/"))? {
        "task" => Some("Use codeflow task status."),
        "spec" => Some("Use codeflow spec status."),
        "epic" => Some("Use codeflow epic status."),
        "feedback" => Some("Use codeflow feedback status."),
        _ => None,
    }
}

/// The way to change a file if it is a record of CodeFlow, in a project that
/// CodeFlow is set up for. The file has the absolute path `given`, which may
/// go through links, and `real` without them.
pub(crate) fn way_of_codeflow(given: &Path, real: &Path) -> Option<&'static str> {
    let mut paths = link_by_link(given);
    paths.push(real.to_path_buf());
    paths.iter().find_map(|path| {
        path.ancestors().skip(1).find_map(|project| {
            if !project.join(".codeflow/project.toml").is_file() {
                return None;
            }
            RECORDS.iter().find_map(|(name, holder)| {
                let folder = project.join(name);
                let way = |path: &Path, folder: &Path| {
                    let inside = path.strip_prefix(folder).ok()?;
                    way_of_record(holder, inside)
                };
                // The folder itself may be a link to where the records lie.
                way(path, &folder).or_else(|| way(real, &folder.canonicalize().ok()?))
            })
        })
    })
}

/// `path`, and what it becomes each time that its first link is followed.
fn link_by_link(path: &Path) -> Vec<PathBuf> {
    let mut paths = vec![path.to_path_buf()];
    // Links that lead in a circle end here.
    while paths.len() < 40 {
        let Some(next) = paths.last().and_then(|path| without_first_link(path)) else {
            break;
        };
        paths.push(next);
    }
    paths
}

fn without_first_link(path: &Path) -> Option<PathBuf> {
    let mut front = PathBuf::new();
    let mut parts = path.components();
    while let Some(part) = parts.next() {
        if part == Component::ParentDir {
            front.pop();
            continue;
        }
        front.push(part);
        if let Ok(target) = fs::read_link(&front) {
            front.pop();
            front.push(target);
            front.extend(parts);
            return Some(front);
        }
    }
    None
}

/// Refuses to begin while the run of another command in the collection `root`
/// is unfinished.
pub fn refuse_unfinished(root: &Path) -> Result<(), String> {
    match unfinished(root).map_err(refusal)? {
        Some(run) => Err(format!(
            "Finish the {} first: {}",
            run.command,
            show_call(&run.call)
        )),
        None => Ok(()),
    }
}

/// Why a command that writes does not begin beside such a record.
pub(crate) fn refusal(unclear: Unclear) -> String {
    let (cause, next) = unclear.sentences();
    format!("{UNFINISHED} {cause} Nothing written. {next}")
}
