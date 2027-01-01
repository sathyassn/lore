//! The record that a writing command leaves beside `lore.yaml` if it stops
//! before its end. Until that run is finished, a document may lie there twice.
//!
//! Anybody can write such a file, and Lore repeats the call in it as the way to
//! go on. So a record counts only if it says what Lore itself would write in
//! this place, down to the call. Of any other nothing is repeated.

use std::io::ErrorKind;
use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::folder::{read_bounded, FileId, Folder, NotOpened, MAX_CONTROL_BYTES};
use crate::layers::set;
use crate::privacy::{conceal, mask_path_with_percent, strip_own_home, target_is_private, HIDDEN};
use crate::report::{Check, Finding};

/// The record of an unfinished run, beside `lore.yaml`.
pub const UNFINISHED: &str = ".lore-unfinished.json";

pub const SCHEMA: &str = "lore-unfinished/v1";

/// The code of the fault that such a record is.
pub(crate) const UNFINISHED_RUN: &str = "unfinished-run";

/// The run that a record tells of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    /// The command, such as `move`.
    pub command: String,
    /// What it works on: for a move the old and the new name, for a put and a
    /// replace the arguments that [`call_of_filing`] takes.
    pub names: Vec<String>,
    /// The whole call that finishes the run.
    pub call: String,
    pub writes: Vec<Write>,
    /// What [`mark_of`] gives for the collection in which it began.
    pub collection: String,
    /// The links that a move was allowed to break, each as a checksum.
    pub may_break: Vec<String>,
    /// The files that the run has just made for a moment or moved to a hidden
    /// name, each with its identity.
    pub temporary: Vec<Temporary>,
    /// The pre-recorded staging file used to renew the record in place via
    /// atomic exchange on disks without unnamed temporary files.
    pub staging: Option<Temporary>,
}

/// A file that a run has made for a moment or moved to a hidden name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Temporary {
    /// The path from the folder of the record, or the whole path outside it.
    pub path: String,
    pub id: FileId,
    /// The size and checksum of a whole file moved to this name. `None` for a
    /// new file in the making, which a stop may leave empty or half filled.
    pub whole: Option<(u64, String)>,
}

/// One place that a run writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    /// The path from the folder of the record, with `/`.
    pub path: String,
    pub is_written: bool,
    /// The checksum of what the run writes there, or of what it removes. A run
    /// that finds it on the disk knows without `is_written` how far it came.
    pub checksum: Option<String>,
    /// The device and file number of the file that this run made there, if it
    /// has made one.
    pub id: FileId,
}

/// Why nobody can say what a record holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unclear {
    /// A folder, a named pipe or a link has its name.
    NoFile,
    /// It has no form that this version knows, or cannot be read.
    NotUnderstood,
    /// An init with a ready set that this version does not have.
    UnknownSet,
    /// An init that began in another folder.
    InitElsewhere,
    /// The run of another command that began in another folder.
    Elsewhere,
}

impl Unclear {
    /// What is wrong, and what to do next.
    pub fn sentences(self) -> (&'static str, &'static str) {
        match self {
            Unclear::NoFile => ("is not a regular file.", "Look at it and remove it."),
            Unclear::NotUnderstood => (
                "is there, but this version of Lore cannot read it.",
                "Finish the earlier run with the version that began it.",
            ),
            Unclear::UnknownSet => (
                "names a set that this version of Lore does not have.",
                "If another version began the run, finish it with that one. If not, remove this \
                 file and begin anew. This command shows the sets: lore init --help",
            ),
            Unclear::InitElsewhere => (
                "was begun in another folder.",
                "If it was copied here, remove it. If this folder was moved as a whole, run in it: \
                 lore init --moved --write",
            ),
            Unclear::Elsewhere => (
                "was begun in another folder.",
                "If it was copied here, remove it. If this folder was moved as a whole, move it \
                 back, finish the run there, and then move it again.",
            ),
        }
    }
}

/// Stands for the place of the collection `root` in a record. It is a checksum,
/// so that no path is stored.
pub fn mark_of(root: &Path) -> String {
    let place = root.canonicalize().unwrap_or(root.to_path_buf());
    let digest = Sha256::digest(place.as_os_str().as_encoded_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The text of the record in the folder `root`, if there is one.
pub fn read_record(root: &Path) -> Result<Option<String>, Unclear> {
    let root = root.canonicalize().map_err(|_| Unclear::NotUnderstood)?;
    let record = Folder::open(&root).and_then(|root| root.file(Path::new(UNFINISHED)));
    let record = match record {
        Ok(record) => record,
        Err(NotOpened::NoFile | NotOpened::Exchanged) => return Err(Unclear::NoFile),
        Err(NotOpened::Unreadable(e)) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(NotOpened::Unreadable(_)) => return Err(Unclear::NotUnderstood),
    };
    let bytes = read_bounded(&record, MAX_CONTROL_BYTES).map_err(|_| Unclear::NotUnderstood)?;
    let text = String::from_utf8(bytes).map_err(|_| Unclear::NotUnderstood)?;
    Ok(Some(text))
}

/// The run that stopped in the collection `root`, if one did.
pub fn unfinished(root: &Path) -> Result<Option<Unfinished>, Unclear> {
    let Some(text) = read_record(root)? else {
        return Ok(None);
    };
    let run = Unfinished::parse(&text)?;
    run.belongs_to(root)?;
    Ok(Some(run))
}

impl Unfinished {
    /// Reads the text of a record. Its call may be shown only after
    /// [`Unfinished::belongs_to`].
    pub fn parse(text: &str) -> Result<Unfinished, Unclear> {
        let run = Unfinished::in_form(text).ok_or(Unclear::NotUnderstood)?;
        match (&*run.command, &*run.names) {
            ("init", [name]) if set(name).is_none() => Err(Unclear::UnknownSet),
            _ => Ok(run),
        }
    }

    /// The run in the text of a record, if it has the form of one.
    fn in_form(text: &str) -> Option<Unfinished> {
        let record: Value = serde_json::from_str(text).ok()?;
        let text = |value: &Value| {
            let text = value.as_str().filter(|text| !text.contains(breaks_a_line));
            text.map(str::to_string)
        };
        let write = |write: &Value| {
            let id = match (write.get("device"), write.get("file")) {
                (None, None) => None,
                (Some(device), Some(file)) => Some((device.as_u64()?, file.as_u64()?)),
                _ => return None,
            };
            Some(Write {
                path: text(&write["path"])?,
                is_written: write["written"].as_bool()?,
                checksum: match write.get("sha256") {
                    None => None,
                    Some(checksum) => Some(text(checksum)?),
                },
                id,
            })
        };
        let file = |file: &Value| {
            let id = (file["device"].as_u64()?, file["file"].as_u64()?);
            let whole = match (file.get("size"), file.get("sha256")) {
                (None, None) => None,
                (Some(size), Some(sum)) => Some((size.as_u64()?, text(sum)?)),
                _ => return None,
            };
            Some(Temporary {
                path: text(&file["path"])?,
                id: Some(id),
                whole,
            })
        };
        let names = record["names"].as_array()?.iter().map(text);
        let writes = record["writes"].as_array()?.iter().map(write);
        // Only a move has these two, and only if there is something to note.
        let may_break = match record.get("may_break") {
            None => Vec::new(),
            Some(links) => links.as_array()?.iter().map(text).collect::<Option<_>>()?,
        };
        let temporary = match record.get("temporary") {
            None => Vec::new(),
            Some(files) => files.as_array()?.iter().map(file).collect::<Option<_>>()?,
        };
        let staging = match record.get("staging") {
            None => None,
            Some(entry) => {
                let staged = file(entry)?;
                if staged.whole.is_some()
                    || staged.path.is_empty()
                    || staged.path.contains('/')
                    || matches!(&*staged.path, "." | "..")
                {
                    return None;
                }
                Some(staged)
            }
        };
        let run = Unfinished {
            command: text(&record["command"])?,
            names: names.collect::<Option<_>>()?,
            call: text(&record["call"])?,
            writes: writes.collect::<Option<_>>()?,
            collection: text(&record["collection"])?,
            may_break,
            temporary,
            staging,
        };
        let is_known = match (&*run.command, &*run.names) {
            ("init", [set]) => is_word(set),
            ("move", [old, new]) => is_inside(old) && is_inside(new),
            ("put" | "replace", names) => {
                let files = files_of(names);
                !files.is_empty() && files.iter().all(|file| is_file(file))
            }
            _ => false,
        };
        (record["schema"] == SCHEMA && is_known).then_some(run)
    }

    /// Whether this run began in the collection `root`, and its call is the
    /// one that such a run leaves there.
    pub fn belongs_to(&self, root: &Path) -> Result<(), Unclear> {
        if self.collection != mark_of(root) {
            return Err(match &*self.command {
                "init" => Unclear::InitElsewhere,
                _ => Unclear::Elsewhere,
            });
        }
        let is_own = match (&*self.command, &*self.names) {
            ("init", [set]) => self.call == call_of_init(root, set),
            ("move", [old, new]) => is_call_of_move(&self.call, root, old, new),
            (command @ ("put" | "replace"), names) => {
                let calls = [None, Some(root)].map(|from| call_of_filing(command, names, from));
                calls.contains(&self.call)
            }
            _ => false,
        };
        is_own.then_some(()).ok_or(Unclear::NotUnderstood)
    }
}

/// Whether a sign ends a line or steers a terminal.
pub fn breaks_a_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Whether `text` can be the name of a ready set.
fn is_word(text: &str) -> bool {
    let is_sign = |c: char| c.is_ascii_alphanumeric() || c == '-';
    !text.is_empty() && !text.starts_with('-') && text.chars().all(is_sign)
}

/// Whether `path` is the path of a file in the collection, with `/`.
fn is_inside(path: &str) -> bool {
    path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// The call that finishes an init with the ready set `set` in the folder
/// `root`. Always stores the plain path (independent of `HOME`); `~` is made
/// only when a message displays the command via [`show_call`].
pub fn call_of_init(root: &Path, set: &str) -> String {
    let root = root.canonicalize().unwrap_or(root.to_path_buf());
    let folder = in_quotes(&root.to_string_lossy());
    format!("lore init {folder} --set {set} --write")
}

/// Whether `call` finishes a move of `old` to `new`. Each name counts from the
/// collection `root`, or stands there with its whole path.
fn is_call_of_move(call: &str, root: &Path, old: &str, new: &str) -> bool {
    let root = root.canonicalize().unwrap_or(root.to_path_buf());
    let ways = |name: &str| {
        let whole = root.join(name).to_string_lossy().into_owned();
        [name.to_string(), format!("./{name}"), whole].map(|name| in_quotes(&name))
    };
    let news = ways(new);
    ways(old).iter().any(|old| {
        news.iter().any(|new| {
            let call_with = |leave: &str| format!("lore move {old} {new}{leave} --write");
            call == call_with("") || call == call_with(" --leave-broken")
        })
    })
}

/// The files among the arguments of a put or a replace: those before the first
/// option.
pub fn files_of(names: &[String]) -> &[String] {
    let end = names.iter().position(|name| name.starts_with("--"));
    &names[..end.unwrap_or(names.len())]
}

/// Whether `path` can name a file in a call of a put or a replace: by its path
/// in the collection, or, if it lies elsewhere, by its whole path.
fn is_file(path: &str) -> bool {
    let whole = path.strip_prefix('/');
    is_inside(whole.unwrap_or(path.strip_prefix("./").unwrap_or(path)))
}

/// The call that finishes a put or a replace. `names` are its arguments: the
/// files, then the options, each with its value behind it, then the labels. A
/// file of the collection has its path from there (with `./` before a leading
/// `~` so a shell never treats it as `HOME`). For a call that is made
/// elsewhere, `folder` is the collection, and every file gets its whole path.
pub fn call_of_filing(command: &str, names: &[String], folder: Option<&Path>) -> String {
    let folder = folder.map(|folder| folder.canonicalize().unwrap_or(folder.to_path_buf()));
    let files = files_of(names);
    let mut call = format!("lore {command}");
    for file in files {
        let formatted = match &folder {
            Some(root) => {
                let file = root.join(file.strip_prefix("./").unwrap_or(file));
                in_quotes(&file.to_string_lossy())
            }
            None if file.starts_with('~') => in_quotes(&format!("./{file}")),
            None => in_quotes(file),
        };
        call += &format!(" {formatted}");
    }
    let mut is_value = false;
    for name in &names[files.len()..] {
        let is_option = !is_value && matches!(&**name, "--type" | "--name");
        call += &match is_option {
            true => format!(" {name}"),
            false => format!(" {}", in_quotes(name)),
        };
        is_value = is_option;
    }
    if let Some(root) = &folder {
        call += &format!(" --folder {}", in_quotes(&root.to_string_lossy()));
    }
    call + " --write"
}

/// A name as a shell reads it.
pub fn in_quotes(name: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    if !name.is_empty() && name.chars().all(is_plain) && !name.starts_with('-') {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', r"'\''"))
    }
}

/// Masks any raw or percent-encoded private values (and home user names) in
/// one value, regardless of whether it stands in a path, name, or label slot.
fn mask_value(value: &str) -> (String, bool) {
    let (mut masked, mut hidden) = mask_path_with_percent(value);
    let concealed = conceal(&masked, &[]);
    if concealed != masked {
        hidden = true;
        masked = concealed;
    }
    if target_is_private(&masked, &[]) {
        hidden = true;
        masked = HIDDEN.to_string();
    }
    (masked, hidden)
}

/// Masks one command argument using [`mask_value`]. For non-path `key=value`
/// labels whose key holds no path separator, masks key and value separately
/// before a whole-token check so `key=...` stays legible while nothing leaks.
fn mask_argument(value: &str, in_path_pos: bool) -> (String, bool) {
    if !in_path_pos {
        if let Some((key, val)) = value.split_once('=') {
            if !key.contains(['/', '\\']) {
                let (mk, hk) = mask_value(key);
                let (mv, hv) = mask_value(val);
                let mut joined = format!("{mk}={mv}");
                let mut hidden = hk || hv;
                let concealed = conceal(&joined, &[]);
                if concealed != joined {
                    hidden = true;
                    joined = concealed;
                }
                if target_is_private(&joined, &[]) {
                    hidden = true;
                    joined = HIDDEN.to_string();
                }
                return (joined, hidden);
            }
        }
    }
    mask_value(value)
}

/// Formats a native path for display in a copied shell command:
/// - if `path` lies at or below the current user's `HOME`, writes `~` or
///   `~/<quoted rest>` so the shell expands `~` (`~/'my notes'`, never
///   `'~/my notes'`);
/// - otherwise masks any private or percent-encoded segments and writes a
///   path that literally starts with `~` as `'./~...'` in single quotes so
///   only Lore's own `~` expands.
///
/// Returns `(formatted_token, had_hidden)`.
fn format_shell_path(path: &Path) -> (String, bool) {
    if let Some(rest) = strip_own_home(path) {
        if rest.as_os_str().is_empty() {
            return ("~".to_string(), false);
        }
        let rest_str = rest.to_string_lossy();
        let (masked, hidden) = mask_value(&rest_str);
        return (format!("~/{}", in_quotes(&masked)), hidden);
    }
    let raw = path.to_string_lossy();
    let (masked, hidden) = mask_value(&raw);
    let quoted = if masked.starts_with('~') {
        in_quotes(&format!("./{masked}"))
    } else {
        in_quotes(&masked)
    };
    (quoted, hidden)
}

/// Formats a native path for a copied shell command, returning `(token, hidden)`.
pub fn show_shell_path(path: &Path) -> (String, bool) {
    format_shell_path(path)
}

/// Formats a native path for a copied shell command (single display helper).
pub fn shell_native_path(path: &Path) -> String {
    format_shell_path(path).0
}

/// Marks which tokens in a parsed Lore command occupy path-argument positions,
/// using each command's argument grammar rather than token shape.
fn path_positions(words: &[(&str, String)]) -> Vec<bool> {
    let mut is_path = vec![false; words.len()];
    if words.len() < 2 || words[0].1 != "lore" {
        return is_path;
    }
    match words[1].1.as_str() {
        "init" => {
            // `lore init <folder> --set <set> --write`
            let mut i = 2;
            while i < words.len() {
                let raw = words[i].0;
                if raw == "--set" {
                    i += 2;
                    continue;
                }
                if raw.starts_with("--") {
                    i += 1;
                    continue;
                }
                is_path[i] = true;
                i += 1;
            }
        }
        "move" => {
            // `lore move <old> <new> [--leave-broken] --write`
            for (i, (raw, _)) in words.iter().enumerate().skip(2) {
                if !raw.starts_with("--") {
                    is_path[i] = true;
                }
            }
        }
        "put" | "replace" => {
            // `lore put|replace <file>... [--type <t>] [--name <n>] [<k=v>...] [--folder <root>] --write`
            let mut seen_option = false;
            let mut i = 2;
            while i < words.len() {
                let raw = words[i].0;
                if raw == "--folder" {
                    seen_option = true;
                    if i + 1 < words.len() {
                        is_path[i + 1] = true;
                    }
                    i += 2;
                    continue;
                }
                if matches!(raw, "--type" | "--name") {
                    seen_option = true;
                    i += 2;
                    continue;
                }
                if raw.starts_with("--") {
                    seen_option = true;
                    i += 1;
                    continue;
                }
                if !seen_option {
                    is_path[i] = true;
                }
                i += 1;
            }
        }
        _ => {}
    }
    is_path
}

/// Formats a stored shell command for display in a message:
/// - every argument (path, name, or label) goes through the same masking with
///   percent decoding;
/// - only path-position arguments apply own-home `~` expansion (`~/'my notes'`)
///   and literal-leading-`~` quoting (`'./~...'`), leaving non-path values such
///   as `--name '~draft'` untouched;
/// - when any private value is masked in place, appends a sentence telling the
///   user to put the hidden path in by hand.
pub fn show_call(call: &str) -> String {
    let words = split_shell_words(call);
    let is_path = path_positions(&words);
    let mut out = Vec::with_capacity(words.len());
    let mut has_hidden = false;
    for ((raw, value), in_path_pos) in words.into_iter().zip(is_path) {
        if in_path_pos && strip_own_home(Path::new(&value)).is_some() {
            let (formatted, hidden) = format_shell_path(Path::new(&value));
            has_hidden |= hidden;
            out.push(formatted);
            continue;
        }
        let (masked, hidden) = mask_argument(&value, in_path_pos);
        has_hidden |= hidden;
        if in_path_pos && masked.starts_with('~') {
            out.push(in_quotes(&format!("./{masked}")));
        } else if hidden {
            out.push(in_quotes(&masked));
        } else {
            out.push(raw.to_string());
        }
    }
    let joined = out.join(" ");
    if has_hidden {
        format!("{joined}. Put the hidden path in by hand.")
    } else {
        joined
    }
}

/// Splits a shell command line written by Lore into `(raw_token, unquoted)`
/// pairs. Handles single quotes (`'...'` and `'\''`) and mixed unquoted/quoted
/// parts such as `~/'my notes'`.
fn split_shell_words(call: &str) -> Vec<(&str, String)> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut word_start: Option<usize> = None;
    let mut in_single = false;
    let mut chars = call.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        if in_single {
            if c == '\'' {
                in_single = false;
            } else {
                current.push(c);
            }
            continue;
        }
        match c {
            '\'' => {
                word_start.get_or_insert(idx);
                in_single = true;
            }
            '\\' => {
                word_start.get_or_insert(idx);
                if let Some((_, next)) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_ascii_whitespace() => {
                if let Some(start) = word_start.take() {
                    words.push((&call[start..idx], std::mem::take(&mut current)));
                }
            }
            _ => {
                word_start.get_or_insert(idx);
                current.push(c);
            }
        }
    }
    if let Some(start) = word_start {
        words.push((&call[start..], current));
    }
    words
}

/// The fault that an unfinished run is, with the call that ends it.
pub fn finding(root: &Path) -> Option<Finding> {
    let fault = Finding::new(Check::Files, UNFINISHED_RUN, UNFINISHED);
    let run = match unfinished(root) {
        Ok(run) => run?,
        Err(unclear) => {
            let (cause, next) = unclear.sentences();
            return Some(fault.say(format!("{UNFINISHED} {cause} {next}")));
        }
    };
    let fault = fault.say(format!("unfinished {}", run.command));
    let fault = match (&*run.command, run.names.as_slice()) {
        ("move", [old, new]) => fault.say(" from ").say_path(old).say(" to ").say_path(new),
        ("put" | "replace", names) => fault.say(" of ").say_path(files_of(names).join(", ")),
        _ => fault,
    };
    // The call names files: redacted under `--hide-paths`, shown with `~` for
    // one's own home or masked in place otherwise.
    Some(fault.say(". Run: ").say_call(run.call))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g22_a_record_of_a_put_counts_only_with_its_own_call() {
        let root = std::env::temp_dir();
        let run = |names: &[&str], call: &dyn Fn(&[String]) -> String| {
            let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
            let record = serde_json::json!({
                "schema": SCHEMA, "collection": mark_of(&root), "command": "put",
                "names": names, "call": call(&names), "writes": [],
            });
            let run = Unfinished::parse(&record.to_string())?;
            run.belongs_to(&root)
        };
        let own = |names: &[String]| call_of_filing("put", names, None);
        let whole = |names: &[String]| call_of_filing("put", names, Some(&root));
        let names = [
            "inbox/a b.pdf",
            "/x/b.pdf",
            "--type",
            "bill",
            "--name",
            "--x",
            "title=A; b",
        ];
        assert_eq!(run(&names, &own), Ok(()));
        assert_eq!(run(&names, &whole), Ok(()));
        let names = names.map(str::to_string);
        assert_eq!(
            own(&names),
            "lore put 'inbox/a b.pdf' /x/b.pdf --type bill --name '--x' 'title=A; b' --write"
        );
        let whole = whole(&names);
        assert!(whole.contains(" /x/b.pdf --type "), "{whole}");
        assert!(whole.contains(" --folder "), "{whole}");

        let foreign = |names: &[String]| own(names) + "; x";
        let not_understood = Err(Unclear::NotUnderstood);
        assert_eq!(run(&["a.pdf"], &foreign), not_understood);
        for wrong in [&["../a.pdf"][..], &["/x/../a.pdf"], &["--type", "b"], &[]] {
            assert_eq!(run(wrong, &own), not_understood, "{wrong:?}");
        }
    }

    #[test]
    fn g22_a_record_of_a_set_that_does_not_exist_is_no_run() {
        let parsed = |set: &str| {
            let record = serde_json::json!({
                "schema": SCHEMA, "collection": "", "command": "init",
                "names": [set], "call": "", "writes": [],
            });
            Unfinished::parse(&record.to_string()).map(|run| run.names)
        };
        for set in &crate::layers::SETS {
            assert_eq!(parsed(set.name), Ok(vec![set.name.to_string()]));
        }
        assert_eq!(parsed("household"), Err(Unclear::UnknownSet));
        assert_eq!(parsed("a set; b"), Err(Unclear::NotUnderstood));
    }

    #[test]
    fn g22_show_call_quotes_tilde_for_shell_and_masks_other_home_in_place() {
        if let Some(home) = std::env::home_dir().filter(|h| h.parent().is_some()) {
            assert_eq!(shell_native_path(&home), "~");
            assert_eq!(shell_native_path(&home.join("docs")), "~/docs");
            assert_eq!(shell_native_path(&home.join("my notes")), "~/'my notes'");
            assert_eq!(
                shell_native_path(&home.join("my's notes")),
                "~/'my'\\''s notes'"
            );
            assert!(!shell_native_path(&home.join("my notes")).starts_with("'~"));
        }

        // Another person's home folder masks only the user name, keeps the
        // command, and adds the instruction to fill the path in by hand.
        let other = "lore init '/home/otherperson99/my notes' --set personal-affairs --write";
        let shown = show_call(other);
        assert!(!shown.contains("otherperson99"), "{shown}");
        assert_ne!(shown, "[hidden]");
        assert_eq!(
            shown,
            "lore init '/home/[hidden]/my notes' --set personal-affairs --write. Put the hidden \
             path in by hand."
        );

        // Plain relative commands stay untouched.
        let rel = "lore move notes/a.md notes/b.md --write";
        assert_eq!(show_call(rel), rel);
    }

    #[test]
    fn g22_show_call_quotes_literal_tilde_and_masks_percent_encoded_names() {
        // A document path that literally starts with `~` must never turn into
        // an unquoted home-directory expansion in the copied command.
        let tilde_doc = "lore move '~/a.md' notes/b.md --write";
        assert_eq!(
            show_call(tilde_doc),
            "lore move './~/a.md' notes/b.md --write"
        );
        let bare_tilde = "lore move '~' notes/b.md --write";
        assert_eq!(show_call(bare_tilde), "lore move './~' notes/b.md --write");

        // Non-path arguments that begin with `~` (such as `--name '~draft'`
        // or a label) must not be rewritten as `./~...`; only path-position
        // arguments get `./`.
        let put_name =
            "lore put inbox/scan.pdf --type insurance --name '~draft' 'title=~note' --write";
        assert_eq!(show_call(put_name), put_name);
        let put_both = "lore put '~/scan.pdf' --type insurance --name '~draft' --write";
        assert_eq!(
            show_call(put_both),
            "lore put './~/scan.pdf' --type insurance --name '~draft' --write"
        );

        // A percent-encoded private name must be decoded before checking and
        // masked in place (never echoed).
        let pct_email = "lore move notes/%6a%6f%40corp.test.md notes/b.md --write";
        let shown_email = show_call(pct_email);
        assert!(
            !shown_email.contains("%6a") && !shown_email.contains("corp.test"),
            "{shown_email}"
        );
        assert_eq!(
            shown_email,
            "lore move 'notes/[hidden].md' notes/b.md --write. Put the hidden path in by hand."
        );

        let pct_home = "lore move %2fhome%2fbob%2fa.md notes/b.md --write";
        let shown_home = show_call(pct_home);
        assert!(
            !shown_home.contains("%2f") && !shown_home.contains("bob"),
            "{shown_home}"
        );
        assert!(
            shown_home.starts_with("lore move ")
                && shown_home.ends_with(". Put the hidden path in by hand."),
            "{shown_home}"
        );

        // A label value with a slash and a percent-encoded private name (or
        // both a raw and an encoded private value, or a home path) must be
        // masked too, independently of path-slot `~` handling.
        for (label, expected_masked) in [
            ("note=refs/%6a%6f%40corp.test", "'note=refs/[hidden]'"),
            (
                "note=a/jo@corp.test/%6a%6f%40corp.test",
                "'note=a/[hidden]/[hidden]'",
            ),
            ("note=refs/%2fhome%2fbob%2fx", "'note=refs/[hidden]'"),
            ("note=home/bob/x", "'note=home/[hidden]/x'"),
        ] {
            let call = format!(
                "lore put inbox/scan.pdf --type insurance --name draft '{}' --write",
                label
            );
            let shown = show_call(&call);
            assert!(
                !shown.contains("%6a")
                    && !shown.contains("%2f")
                    && !shown.contains("corp.test")
                    && !shown.contains("bob"),
                "label leaked private value ({label}): {shown}"
            );
            assert_eq!(
                shown,
                format!(
                    "lore put inbox/scan.pdf --type insurance --name draft {expected_masked} \
                     --write. Put the hidden path in by hand."
                ),
                "unexpected masking for {label}"
            );
        }
    }
}
