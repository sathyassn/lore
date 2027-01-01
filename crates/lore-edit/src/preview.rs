//! A preview that is saved and given back, so that exactly the reviewed change
//! is written. It holds names and checksums, and no text of a document.
//!
//! A command notes what it reads and what it would write, in both calls. The
//! first call saves its notes. The second one works its change out anew and
//! compares: any difference stops it before the first write.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use lore_core::folder::{format_limit, read_path_bounded, ReadBounded, MAX_CONTROL_BYTES};
use lore_core::privacy::private_kind;
use lore_core::report::redact;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::write::{self, Stopped};

pub(crate) const SCHEMA: &str = "lore-preview/v1";

/// What one call read and would write. All names count from the folder of the
/// collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// The command, such as `set`.
    command: String,
    /// The checksum of where the collection lies, so that no path is stored.
    collection: String,
    /// The checksum of each file that the change was worked out from.
    read: BTreeMap<String, String>,
    /// The checksum of each new content, or `REMOVED`.
    written: BTreeMap<String, String>,
}

/// Stands in place of a checksum for a file that goes.
const REMOVED: &str = "removed";

impl Preview {
    /// Begins the notes of `command` in the collection `root`.
    pub fn new(command: &str, root: &Path) -> Preview {
        let place = root.canonicalize().unwrap_or(root.to_path_buf());
        Preview {
            command: command.to_string(),
            collection: checksum(place.as_os_str().as_encoded_bytes()),
            read: BTreeMap::new(),
            written: BTreeMap::new(),
        }
    }

    /// Notes a file that the change depends on, also one that stays as it is.
    pub fn reads(&mut self, name: &str, content: &[u8]) {
        self.read.insert(saved_name(name), checksum(content));
    }

    /// Notes a file that is written, or removed if it has no new content.
    pub fn writes(&mut self, name: &str, content: Option<&[u8]>) {
        let sum = content.map_or(REMOVED.to_string(), checksum);
        self.written.insert(saved_name(name), sum);
    }

    /// Saves the preview as the new file `file`.
    pub fn save(&self, file: &Path) -> Result<(), Stopped> {
        let folder = file.parent().filter(|f| !f.as_os_str().is_empty());
        let name = file.file_name().unwrap_or_default();
        let value = json!({
            "schema": SCHEMA,
            "command": self.command,
            "collection": self.collection,
            "read": self.read,
            "written": self.written,
        });
        let text = format!("{value:#}\n");
        if text.len() as u64 > MAX_CONTROL_BYTES {
            return Err(Stopped {
                cause: format!(
                    "{} ({}) is larger than the {} limit.",
                    lore_core::privacy::show_native_path(lore_core::Paths::Revealed, file),
                    format_limit(text.len() as u64),
                    format_limit(MAX_CONTROL_BYTES)
                ),
                next: String::new(),
                done: Vec::new(),
                left: Vec::new(),
                kept_aside: false,
            });
        }
        let folder = folder.unwrap_or(Path::new("."));
        write::create(folder, Path::new(name), text.as_bytes())
    }

    /// Reads the preview that an earlier call has saved.
    pub fn open(file: &Path) -> Result<Preview, String> {
        let shown = lore_core::privacy::show_native_path(lore_core::Paths::Revealed, file);
        let unread = |e: io::Error| {
            format!(
                "{shown} cannot be read: {}. Nothing written.",
                lore_core::folder::cause(e.kind())
            )
        };
        let bytes = read_path_bounded(file, MAX_CONTROL_BYTES).map_err(|e| match e {
            ReadBounded::NotRegular => {
                format!("{shown} is not a regular file. Nothing written.")
            }
            ReadBounded::TooLarge { size, limit } => format!(
                "{shown} ({}) is larger than the {} limit. Nothing written.",
                format_limit(size),
                format_limit(limit)
            ),
            ReadBounded::Io(e) => unread(e),
        })?;
        let text = String::from_utf8(bytes)
            .map_err(|_| unread(io::Error::new(io::ErrorKind::InvalidData, "not UTF-8")))?;
        let value: Option<Value> = serde_json::from_str(&text).ok();
        value.as_ref().and_then(parsed).ok_or_else(|| {
            format!("{shown} is not a preview that this version of Lore can read. Nothing written.")
        })
    }

    /// Compares what was read then with what `now` has read. A command calls
    /// this before it speaks of faults in what it read.
    pub fn check_read(&self, now: &Preview) -> Result<(), String> {
        if self.command != now.command {
            return Err(stale(&format!("it was saved by lore {}", self.command)));
        }
        if self.collection != now.collection {
            return Err(stale("it was saved for another collection"));
        }
        let differs = |name: &&String| self.read.get(*name) != now.read.get(*name);
        let Some(name) = self.read.keys().chain(now.read.keys()).find(differs) else {
            return Ok(());
        };
        Err(stale(&match (self.read.get(name), now.read.get(name)) {
            (Some(_), Some(_)) => format!("{name} changed"),
            (Some(_), None) => format!("{name} is in the preview and not in this call"),
            _ => format!("{name} is in this call and not in the preview"),
        }))
    }

    /// [`Preview::check_read`] for a call that has not read everything yet: what
    /// it has read must be the same.
    pub fn check_read_so_far(&self, now: &Preview) -> Result<(), String> {
        let mut then = self.clone();
        then.read.retain(|name, _| now.read.contains_key(name));
        then.check_read(now)
    }

    /// Compares all that this preview holds with `now`, before the first
    /// write.
    pub fn check(&self, now: &Preview) -> Result<(), String> {
        self.check_read(now)?;
        let differs = |name: &&String| self.written.get(*name) != now.written.get(*name);
        let mut names = self.written.keys().chain(now.written.keys());
        match names.find(differs) {
            Some(name) => Err(stale(&format!("this call changes {name} in another way"))),
            None => Ok(()),
        }
    }
}

fn stale(cause: &str) -> String {
    format!("Preview is stale: {cause}. Nothing written. Save a new one with --save-preview.")
}

/// The name as the preview holds it. One with a private value is not written
/// into another file: it stands there as `path#` and a checksum.
fn saved_name(name: &str) -> String {
    match private_kind(name) {
        Some(_) => redact(name),
        None => name.to_string(),
    }
}

pub(crate) fn checksum(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parsed(value: &Value) -> Option<Preview> {
    let sums = |value: &Value| -> Option<BTreeMap<String, String>> {
        let entries = value.as_object()?.iter();
        entries
            .map(|(name, sum)| Some((name.clone(), sum.as_str()?.to_string())))
            .collect()
    };
    if value["schema"] != SCHEMA {
        return None;
    }
    Some(Preview {
        command: value["command"].as_str()?.to_string(),
        collection: value["collection"].as_str()?.to_string(),
        read: sums(&value["read"])?,
        written: sums(&value["written"])?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(command: &str, read: &[(&str, &str)], written: &[(&str, Option<&str>)]) -> Preview {
        let mut preview = Preview::new(command, Path::new("affairs"));
        for (name, text) in read {
            preview.reads(name, text.as_bytes());
        }
        for (name, text) in written {
            preview.writes(name, text.map(str::as_bytes));
        }
        preview
    }

    #[test]
    fn any_difference_makes_a_preview_stale() {
        let read = [("a.md", "1"), ("lore.yaml", "x")];
        let written = [("a.md", None), ("b.md", Some("1"))];
        let saved = preview("move", &read, &written);
        assert_eq!(saved.check(&saved.clone()), Ok(()));
        let another = "this call changes b.md in another way";
        for (now, cause) in [
            (preview("set", &read, &written), "it was saved by lore move"),
            (
                preview("move", &[("a.md", "2"), read[1]], &written),
                "a.md changed",
            ),
            (
                preview("move", &read[..1], &written),
                "lore.yaml is in the preview and not in this call",
            ),
            (
                preview("move", &[read[0], read[1], ("c.md", "")], &written),
                "c.md is in this call and not in the preview",
            ),
            (preview("move", &read, &written[..1]), another),
            (
                preview("move", &read, &[written[0], ("b.md", Some("2"))]),
                another,
            ),
            (
                preview("move", &read, &[written[0], ("b.md", None)]),
                another,
            ),
        ] {
            let message = saved.check(&now).unwrap_err();
            let expected = format!("Preview is stale: {cause}. Nothing written.");
            assert!(message.starts_with(&expected), "{message}");
        }
    }

    #[test]
    fn g35_a_private_name_is_not_saved_and_still_compared() {
        let name = "notes/192.168.0.1.md";
        let saved = preview("adopt", &[(name, "1")], &[(name, Some("2"))]);
        let names = || saved.read.keys().chain(saved.written.keys());
        assert!(names().all(|name| name.starts_with("path#")), "{saved:?}");
        assert_eq!(saved.check(&saved.clone()), Ok(()));
        let now = preview("adopt", &[(name, "x")], &[(name, Some("2"))]);
        let message = saved.check(&now).unwrap_err();
        assert!(!message.contains("192.168"), "{message}");
        let other = "notes/192.168.0.2.md";
        let now = preview("adopt", &[(other, "1")], &[(other, Some("2"))]);
        assert!(saved.check(&now).is_err());
    }

    #[test]
    fn a_preview_holds_checksums_and_no_text() {
        let preview = preview("set", &[("a.md", "abc")], &[]);
        assert_eq!(
            preview.read["a.md"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn open_masks_home_path() {
        let err = Preview::open(Path::new("/Users/loretestuser/missing-preview.json")).unwrap_err();
        assert!(
            !err.contains("loretestuser"),
            "Preview::open leaked home user: {err}"
        );
        assert!(
            err.contains("/Users/[hidden]/missing-preview.json"),
            "expected masked home path: {err}"
        );
    }
}
