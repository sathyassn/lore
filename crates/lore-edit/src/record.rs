//! The record of an unfinished run: what a command meant to write, and which
//! of it is written. It lies beside `lore.yaml` from before the first write
//! until after the last one, so that the same call can finish after a stop. It
//! belongs to the collection in which it began, and counts in no other.

use std::collections::BTreeSet;
use std::path::Path;

use lore_core::folder::MAX_CONTROL_BYTES;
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
    /// The staging partner used to renew this record via atomic exchange when
    /// unnamed temporary files are unavailable.
    pub(crate) staging: Option<Temporary>,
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
            staging: None,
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
        let mut record = self.clone();
        record.bind(root);
        let _ = write::create_own_journal(
            root,
            FILE,
            MAX_CONTROL_BYTES / 2,
            false,
            &|_, _| Ok(()),
            &|staging| {
                let mut copy = record.clone();
                copy.staging = staging;
                copy.to_json()
            },
        )?;
        Ok(())
    }

    pub(crate) fn begin_with(&mut self, root: &Path, before: Before) -> Result<(), Stopped> {
        self.bind(root);
        // Leave half the control-file ceiling as headroom for per-file metadata
        // added during renewals once edits begin.
        let staging = write::create_own_journal(
            root,
            FILE,
            MAX_CONTROL_BYTES / 2,
            true,
            before,
            &|staging| {
                let mut record = self.clone();
                record.staging = staging;
                record.to_json()
            },
        )?;
        self.staging = staging;
        Ok(())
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
        let staging = write::renew_journal(root, FILE, MAX_CONTROL_BYTES, &|staging| {
            let mut record = self.clone();
            record.staging = staging;
            record.to_json()
        })?;
        self.staging = staging;
        Ok(())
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
        let staging = found.and_then(|r| r.staging.as_ref());
        let self_json = self.to_json();
        let found_json = found.map(Record::to_json);
        // The record itself, also one of a call from another folder.
        let is_record = |content: &[u8]| {
            Record::from_json(content).is_some_and(|other| {
                other.command == self.command && other.names == self.names && other.is_of(root)
            })
        };
        for name in leftovers {
            let is_ours = |id: FileId, content: &[u8]| {
                if let Some(staged) = staging.filter(|s| s.path == *name) {
                    if id.is_some() && staged.id == id {
                        if write::is_active_staging(root, FILE, name, id) {
                            return false;
                        }
                        if is_staging_content(
                            content,
                            &self_json,
                            found_json.as_deref(),
                            &is_record,
                        ) {
                            return true;
                        }
                    }
                }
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
                            content.len() as u64 == *size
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
        if let Some(staging) = &self.staging {
            if let Some((device, inode)) = staging.id {
                value["staging"] = json!({"path": staging.path, "device": device, "file": inode});
            }
        }
        format!("{value:#}\n")
    }
}

/// The fixed leading lines of a serialized record (`call`, `collection`, and
/// `command`), which are immutable across renewals of the same run.
fn record_header(json: &str) -> Option<&str> {
    let at = json.find("\n  \"command\": ")?;
    let end = json[at + 1..].find('\n')?;
    Some(&json[..at + 1 + end + 1])
}

/// Whether `content` in a file whose exact `(device, inode)` matches a
/// recorded journal staging partner is safe to treat as Lore's own journal
/// bytes (empty, a complete record of this run, or a partial write of one).
fn is_staging_content(
    content: &[u8],
    self_json: &str,
    found_json: Option<&str>,
    is_record: &dyn Fn(&[u8]) -> bool,
) -> bool {
    if content.is_empty() || is_record(content) {
        return true;
    }
    if content.len() as u64 > MAX_CONTROL_BYTES {
        return false;
    }
    for reference in std::iter::once(self_json).chain(found_json) {
        if reference.as_bytes().starts_with(content) {
            return true;
        }
        if let Some(header) = record_header(reference) {
            if content.starts_with(header.as_bytes()) {
                return true;
            }
        }
    }
    false
}

/// Reads the record in the folder `root`, and remembers it as a file that this
/// program may renew and remove.
fn read_run(root: &Path) -> Result<Option<Unfinished>, Unclear> {
    let id = file_id(&root.join(FILE));
    let Some(text) = read_record(root)? else {
        return Ok(None);
    };
    let run = Unfinished::parse(&text)?;
    let active_staging = run.staging.as_ref().and_then(|staged| {
        if staged.path.contains('/') || !write::is_temporary(&staged.path) {
            return None;
        }
        let is_same_run = |bytes: &[u8]| {
            Record::from_json(bytes).is_some_and(|other| {
                other.command == run.command
                    && other.names == run.names
                    && other.collection == run.collection
            })
        };
        let bytes = write::read_reusable_staging(root, &staged.path, staged.id, &|bytes| {
            is_staging_content(bytes, &text, None, &is_same_run)
        })?;
        Some((std::ffi::OsString::from(&staged.path), staged.id, bytes))
    });
    write::has_read_own_with_staging(root, FILE, id, text.as_bytes(), active_staging);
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
            staging: run.staging,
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

    #[test]
    fn staging_file_goes_only_with_matching_identity_and_journal_bytes() {
        let time = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("lore-staging-{}-{time}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut record = Record::new(
            "move",
            &["a.md", "b.md"],
            "lore move a.md b.md --write".into(),
            Vec::new(),
        );
        record.bind(&root);
        let name = ".lore-77-0.tmp".to_string();
        let path = root.join(&name);
        let leftovers = [name.clone()];
        let full_json = record.to_json();
        let header = record_header(&full_json).unwrap();

        // Unrecorded empty file with a Lore-like name stays.
        std::fs::write(&path, "").unwrap();
        record.clear(&root, &leftovers, Some(&record.clone()), &[], &|_, _| true);
        assert!(path.exists());

        // Recorded staging file with user text stays even when identity matches.
        std::fs::write(&path, "user text").unwrap();
        let mut found = record.clone();
        found.staging = Some(Temporary {
            path: name.clone(),
            id: file_id(&path),
            whole: None,
        });
        assert_eq!(
            Record::from_json(found.to_json().as_bytes()),
            Some(found.clone())
        );
        record.clear(&root, &leftovers, Some(&found), &[], &|_, _| true);
        assert!(path.exists());

        // Recorded staging file replaced by another inode stays even when empty.
        let other = root.join("other");
        std::fs::write(&other, "").unwrap();
        std::fs::rename(&other, &path).unwrap();
        record.clear(&root, &leftovers, Some(&found), &[], &|_, _| true);
        assert!(path.exists());

        // Recorded staging file with matching identity goes when empty, short
        // prefix, partial write past header, or full record JSON.
        let partial_after_header = format!("{header}  \"names\": [\"a.md");
        for bytes in [
            b"".as_slice(),
            &full_json.as_bytes()[..12],
            partial_after_header.as_bytes(),
            full_json.as_bytes(),
        ] {
            std::fs::write(&path, bytes).unwrap();
            found.staging.as_mut().unwrap().id = file_id(&path);
            record.clear(&root, &leftovers, Some(&found), &[], &|_, _| true);
            assert!(
                !path.exists(),
                "should remove {:?}",
                String::from_utf8_lossy(bytes)
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
