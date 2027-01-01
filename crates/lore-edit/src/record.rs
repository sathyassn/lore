//! The record of an unfinished run: what a command meant to write, and which
//! of it is written. It lies beside `lore.yaml` from before the first write
//! until after the last one, so that the same call can finish after a stop. It
//! belongs to the collection in which it began, and counts in no other.

use std::collections::BTreeSet;
use std::path::Path;

use lore_core::folder::{format_limit, MAX_CONTROL_BYTES};
use lore_core::unfinished::{
    call_of_init, mark_of, read_record, Unclear, Unfinished, SCHEMA, UNFINISHED as FILE,
};
use serde_json::{json, Value};

pub use lore_core::unfinished::{Temporary, Write};

use crate::guard::refusal;
use crate::outputs::{file_id, FileId};
use crate::preview::checksum;
use crate::write::{self, Before, Stopped};

/// A run that has begun.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// The command, such as `init`.
    pub command: String,
    /// What the command works on: for `init` the name of the set, for a move
    /// the old and the new name.
    pub names: Vec<String>,
    /// The whole call that finishes the run.
    pub call: String,
    pub writes: Vec<Write>,
    /// The links that the run was allowed to break, each as a checksum. Only a
    /// move has any.
    pub allowed: Vec<String>,
    /// The files that the run has just made for a moment or moved to a hidden
    /// name, each with its identity.
    pub temporary: Vec<Temporary>,
    /// Stands for the collection of the record. Empty until it is written.
    collection: String,
}

impl Record {
    pub fn new(command: &str, names: &[&str], call: String, paths: Vec<String>) -> Record {
        let open = |path| Write {
            path,
            is_written: false,
            checksum: None,
            id: None,
        };
        Record {
            command: command.to_string(),
            names: names.iter().map(|name| name.to_string()).collect(),
            call,
            writes: paths.into_iter().map(open).collect(),
            allowed: Vec::new(),
            temporary: Vec::new(),
            collection: String::new(),
        }
    }

    /// The record in the folder `root`, if a run has left one there. One that
    /// was begun in another folder is refused.
    pub fn read(root: &Path) -> Result<Option<Record>, String> {
        let run = read_run(root).and_then(|run| match run {
            Some(run) => run.belongs_to(root).map(|()| Some(run)),
            None => Ok(None),
        });
        run.map(|run| run.map(Record::from)).map_err(refusal)
    }

    /// [`Record::read`], also if the folder was moved since an init began in
    /// it. Its call is then the one for the new place, and the first
    /// [`Record::mark`] binds the record to it.
    pub fn read_moved(root: &Path) -> Result<Option<Record>, String> {
        let Some(mut run) = read_run(root).map_err(refusal)? else {
            return Ok(None);
        };
        match (&*run.command, &*run.names) {
            ("init", [set]) => run.call = call_of_init(root, set),
            _ => run.belongs_to(root).map_err(refusal)?,
        }
        Ok(Some(Record::from(run)))
    }

    /// Whether the run began in the collection `root`.
    pub fn is_of(&self, root: &Path) -> bool {
        self.collection == mark_of(root)
    }

    /// Binds the record to the collection `root`. No other one takes it then.
    pub(crate) fn bind(&mut self, root: &Path) {
        self.collection = mark_of(root);
    }

    /// The record with this text, if it is a whole one. Whether it belongs to a
    /// collection is not asked here.
    pub(crate) fn from_json(text: &[u8]) -> Option<Record> {
        let text = std::str::from_utf8(text).ok()?;
        Unfinished::parse(text).ok().map(Record::from)
    }

    /// Writes the record before the first write of the run. Fails if another
    /// run has left or made one.
    pub fn begin(&self, root: &Path) -> Result<(), Stopped> {
        self.begin_with(root, &|_, _| Ok(()))
    }

    fn bounded_json(&self, limit: u64) -> Result<String, Stopped> {
        let json = self.to_json();
        if json.len() as u64 > limit {
            return Err(Stopped {
                cause: format!(
                    "{FILE} ({}) is larger than the {} limit.",
                    format_limit(json.len() as u64),
                    format_limit(limit)
                ),
                next: String::new(),
                done: Vec::new(),
                left: Vec::new(),
            });
        }
        Ok(json)
    }

    pub(crate) fn begin_with(&self, root: &Path, before: Before) -> Result<(), Stopped> {
        let mut record = self.clone();
        record.bind(root);
        // Leave half the control-file ceiling as headroom for per-file metadata
        // added during renewals once edits begin.
        let json = record.bounded_json(MAX_CONTROL_BYTES / 2)?;
        write::create_own(root, FILE, json.as_bytes(), before)
    }

    /// Notes that the run has written `path`. Fails, as [`Record::end`] does,
    /// if the record is not the one that this program wrote or read last.
    pub fn mark(&mut self, root: &Path, path: &str) -> Result<(), Stopped> {
        for write in self.writes.iter_mut().filter(|write| write.path == path) {
            write.is_written = true;
        }
        self.renew(root)
    }

    /// Puts this record in the place of the one that this program wrote or
    /// read last.
    pub(crate) fn renew(&mut self, root: &Path) -> Result<(), Stopped> {
        self.bind(root);
        let json = self.bounded_json(MAX_CONTROL_BYTES)?;
        write::renew(root, FILE, json.as_bytes())
    }

    /// Removes the record after the last write.
    pub fn end(root: &Path) -> Result<(), Stopped> {
        write::remove(root, FILE)
    }

    /// Whether `path` was to be written and is not.
    pub fn is_open(&self, path: &str) -> bool {
        self.writes.iter().any(|w| w.path == path && !w.is_written)
    }

    /// The checksum that the run noted for `path`.
    pub fn checksum(&self, path: &str) -> Option<&str> {
        let write = self.writes.iter().find(|write| write.path == path)?;
        write.checksum.as_deref()
    }

    /// The identity of the file that the run wrote at `path`, if noted.
    pub fn id_of(&self, path: &str) -> FileId {
        self.writes.iter().find(|write| write.path == path)?.id
    }

    /// Notes the identity of the file that this run wrote at `path`.
    pub(crate) fn set_id(&mut self, root: &Path, path: &str, id: FileId) -> Result<(), Stopped> {
        for write in self.writes.iter_mut().filter(|write| write.path == path) {
            write.id = id;
        }
        self.temporary.clear();
        self.renew(root)
    }

    /// Removes those of the files `leftovers` that the stopped run `found` has
    /// left, before this record takes its place. A file goes only if that
    /// record names it with its identity, and if it is empty or holds the
    /// beginning or the whole of a text in `known`. Otherwise it could be
    /// anybody's, or somebody has written into it.
    ///
    /// The noted identity is that of a new file in the making, which a stop may
    /// leave half filled, or that of an old file moved to a hidden name with
    /// its size and content checksum. An old file was whole already, so a
    /// beginning of its text is an edit and stays; the whole of it goes only if
    /// its device, inode, size and content still fit and `may_go` says so.
    pub(crate) fn clear(
        &self,
        root: &Path,
        leftovers: &[String],
        found: Option<&Record>,
        known: &[&[u8]],
        may_go: &dyn Fn(&str, &[u8]) -> bool,
    ) {
        let writes = found.iter().flat_map(|record| &record.writes);
        let sums: BTreeSet<&str> = writes.filter_map(|w| w.checksum.as_deref()).collect();
        let noted: Vec<_> = found.iter().flat_map(|r| &r.temporary).collect();
        // Record which primary temporary names (those without `whole`) exist
        // before cleanup begins, so a pre-noted removal name for the same
        // identity is only considered when the first name is already gone.
        let present_primaries: BTreeSet<&str> = noted
            .iter()
            .filter(|file| file.whole.is_none() && root.join(&file.path).symlink_metadata().is_ok())
            .map(|file| file.path.as_str())
            .collect();
        // The record itself, also one of a call from another folder.
        let is_record = |content: &[u8]| {
            Record::from_json(content).is_some_and(|other| {
                other.command == self.command && other.names == self.names && other.is_of(root)
            })
        };
        for name in leftovers {
            let is_ours = |id: FileId, content: &[u8]| {
                let mut ids = noted.iter().filter(|file| file.path == *name);
                if name.contains(".lore-aside") {
                    // A file set aside goes only if a record names it with its
                    // exact name and its identity. A name alone may be the
                    // user's own, such as `a.md.lore-aside-backup`.
                    let is_noted = id.is_some() && ids.any(|file| file.id == id);
                    let found = found.and_then(|found| found.checksum(name));
                    let sum = self.checksum(name).or(found);
                    return is_noted && !content.is_empty() && sum == Some(&*checksum(content));
                }
                let is_whole = || known.contains(&content) || sums.contains(&*checksum(content));
                let fits = |file: &&Temporary| {
                    if id.is_none() || file.id != id {
                        return false;
                    }
                    match &file.whole {
                        None => {
                            let mut texts = known.iter();
                            let is_beginning = texts.any(|text| text.starts_with(content));
                            content.is_empty() || is_beginning || is_whole()
                        }
                        Some((size, sum)) => {
                            let primary_present = noted.iter().any(|other| {
                                other.whole.is_none()
                                    && other.id == file.id
                                    && other.path != file.path
                                    && present_primaries.contains(other.path.as_str())
                            });
                            !primary_present
                                && content.len() as u64 == *size
                                && checksum(content) == *sum
                                && is_whole()
                                && may_go(name, content)
                        }
                    }
                };
                if ids.any(fits) {
                    return true;
                }
                // The record cannot name the file that it is made of.
                is_record(content)
            };
            write::clear(root, Path::new(name), &is_ours);
        }
    }

    pub(crate) fn to_json(&self) -> String {
        let write = |w: &Write| {
            let mut value = json!({"path": w.path, "written": w.is_written});
            if let Some(checksum) = &w.checksum {
                value["sha256"] = json!(checksum);
            }
            if let Some((device, inode)) = w.id {
                value["device"] = json!(device);
                value["file"] = json!(inode);
            }
            value
        };
        let mut value = json!({
            "schema": SCHEMA,
            "collection": self.collection,
            "command": self.command,
            "names": self.names,
            "call": self.call,
            "writes": self.writes.iter().map(write).collect::<Vec<_>>(),
        });
        if !self.allowed.is_empty() {
            value["may_break"] = json!(self.allowed);
        }
        let temporary: Vec<Value> = self
            .temporary
            .iter()
            .filter_map(|file| {
                let (device, inode) = file.id?;
                let mut entry = json!({"path": file.path, "device": device, "file": inode});
                if let Some((size, sum)) = &file.whole {
                    entry["size"] = json!(size);
                    entry["sha256"] = json!(sum);
                }
                Some(entry)
            })
            .collect();
        if !temporary.is_empty() {
            value["temporary"] = json!(temporary);
        }
        format!("{value:#}\n")
    }
}

/// Reads the record in the folder `root`, and remembers it as a file that this
/// program may renew and remove.
fn read_run(root: &Path) -> Result<Option<Unfinished>, Unclear> {
    let id = file_id(&root.join(FILE));
    let Some(text) = read_record(root)? else {
        return Ok(None);
    };
    let run = Unfinished::parse(&text)?;
    write::has_read_own(root, FILE, id, text.as_bytes());
    Ok(Some(run))
}

impl From<Unfinished> for Record {
    fn from(run: Unfinished) -> Record {
        Record {
            command: run.command,
            names: run.names,
            call: run.call,
            writes: run.writes,
            allowed: run.may_break,
            temporary: run.temporary,
            collection: run.collection,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<Record> {
        Record::from_json(text.as_bytes())
    }

    #[test]
    fn a_checksum_stays_and_a_record_without_one_can_be_read() {
        // As `lore init` writes it, which notes no checksums.
        let old = r#"{"schema": "lore-unfinished/v1", "collection": "ef56",
            "command": "init", "names": ["personal-affairs"], "call": "lore init",
            "writes": [{"path": "lore.yaml", "written": true}]}"#;
        let mut record = read(old).unwrap();
        assert_eq!(record.checksum("lore.yaml"), None);
        assert!(!record.to_json().contains("sha256"));
        assert_eq!(read(&record.to_json()).as_ref(), Some(&record));

        record.writes[0].checksum = Some("ab12".to_string());
        record.writes[0].id = Some((7, 42));
        let again = read(&record.to_json()).unwrap();
        assert_eq!(again.checksum("lore.yaml"), Some("ab12"));
        assert_eq!(again.id_of("lore.yaml"), Some((7, 42)));
        assert_eq!(again, record);
        let wrong = record.to_json().replace("\"ab12\"", "12");
        assert_eq!(read(&wrong), None);
        let half_id = record.to_json().replace("\"file\": 42", "\"other\": 42");
        assert_eq!(read(&half_id), None);

        assert!(!record.to_json().contains("may_break"));
        assert!(!record.to_json().contains("temporary"));
        record.allowed = vec!["cd34".to_string()];
        record.temporary = vec![
            Temporary {
                path: ".lore-1-0.tmp".to_string(),
                id: Some((1, u64::MAX)),
                whole: None,
            },
            Temporary {
                path: ".lore-1-1.tmp".to_string(),
                id: Some((1, 2)),
                whole: Some((4, "ef56".to_string())),
            },
        ];
        assert_eq!(read(&record.to_json()), Some(record));
    }
    #[test]
    fn a_file_set_aside_goes_only_with_its_exact_name_and_identity() {
        let time = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("lore-record-{}-{time}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let aside = "a.md.lore-aside".to_string();
        let backup = "a.md.lore-aside-backup".to_string();
        let mut record = Record::new("move", &["a.md", "b.md"], "lore move".into(), Vec::new());
        record.writes.push(Write {
            path: aside.clone(),
            is_written: false,
            checksum: Some(checksum(b"old")),
            id: None,
        });
        for name in [&aside, &backup] {
            std::fs::write(root.join(name), "old").unwrap();
        }
        let leftovers = [aside.clone(), backup.clone()];
        let known: [&[u8]; 1] = [b"old"];
        // Named alone, neither goes: the backup is the user's.
        record.clear(&root, &leftovers, Some(&record.clone()), &known, &|_, _| {
            true
        });
        for name in &leftovers {
            assert!(root.join(name).exists(), "{name}");
        }
        // With its exact name and identity in the record, the file set aside goes.
        let mut found = record.clone();
        found.temporary = vec![
            Temporary {
                path: aside.clone(),
                id: file_id(&root.join(&aside)),
                whole: None,
            },
            Temporary {
                path: backup.clone(),
                id: None,
                whole: None,
            },
        ];
        record.clear(&root, &leftovers, Some(&found), &known, &|_, _| true);
        assert!(!root.join(&aside).exists());
        assert!(root.join(&backup).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_moved_file_goes_only_with_its_identity_size_and_content() {
        let time = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let top = std::env::temp_dir().join(format!("lore-moved-{}-{time}", std::process::id()));
        let root = top.join("affairs");
        let outside = top.join("Downloads");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let root = root.canonicalize().unwrap();
        let outside = outside.canonicalize().unwrap();
        let record = Record::new("put", &["scan.pdf"], "lore put".into(), Vec::new());
        let known: [&[u8]; 1] = [b"scan"];
        let hidden = outside.join(".lore-1-0.tmp");
        let hidden_name = hidden.to_string_lossy().into_owned();
        std::fs::write(&hidden, "scan").unwrap();
        let mut found = record.clone();
        found.temporary = vec![Temporary {
            path: hidden_name.clone(),
            id: file_id(&hidden),
            whole: Some((4, checksum(b"scan"))),
        }];
        let leftovers = [hidden_name.clone()];
        // Kept if `may_go` refuses.
        record.clear(&root, &leftovers, Some(&found), &known, &|_, _| false);
        assert!(hidden.exists());
        // Shortened in place (same inode, prefix of known text): kept.
        std::fs::write(&hidden, "sc").unwrap();
        record.clear(&root, &leftovers, Some(&found), &known, &|_, _| true);
        assert!(hidden.exists());
        // Replaced with a different file holding the same bytes: kept.
        let other = outside.join("other");
        std::fs::write(&other, "scan").unwrap();
        std::fs::rename(&other, &hidden).unwrap();
        record.clear(&root, &leftovers, Some(&found), &known, &|_, _| true);
        assert!(hidden.exists());
        // Matching device, inode, size and content outside `root`: removed.
        found.temporary[0].id = file_id(&hidden);
        record.clear(&root, &leftovers, Some(&found), &known, &|_, _| true);
        assert!(!hidden.exists());
        std::fs::remove_dir_all(&top).unwrap();
    }
}
