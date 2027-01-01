//! Takes over a folder: adds the labels that are missing and writes a note for
//! each file that needs one. Whatever stands in a document stays, byte for
//! byte. No record is needed: each document is replaced as a whole, and the
//! labels themselves show what is done.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lore_core::adoption::{self, survey, Gap, Note, Survey};
use lore_core::folder::cause;
use lore_core::frontmatter::{self, FieldValue, Fields, Split};
use lore_core::privacy::{hidden, show_native_path};
use lore_core::{Config, Paths, CONFIG_FILE};

use crate::guard::{refuse_unfinished, way_of_codeflow};
use crate::lines::{self, Change, Value};
use crate::new;
use crate::preview::Preview;
use crate::write::{self, look, Before, Replacement, Source, Stopped};

/// What the call asks for.
#[derive(Clone, Copy, Debug)]
pub struct Wish<'a> {
    /// The files and folders that the call is about, seen from the current
    /// folder; none for the whole collection.
    pub paths: &'a [PathBuf],
    /// The type for those of them that have none.
    pub doc_type: Option<&'a str>,
}

/// What was found, and what would be written.
#[derive(Debug)]
pub struct Plan {
    root: PathBuf,
    pub survey: Survey,
    /// The documents that get labels, in the order of `labelled`.
    changes: Vec<Replacement>,
    /// These documents, by their place in the gaps of the survey.
    pub labelled: Vec<usize>,
    /// The notes, by their place in the survey, each with its text.
    notes: Vec<(usize, String)>,
    /// Documents that Lore cannot add a label to, with the reason.
    pub refused: Vec<String>,
    /// What was read and what is written.
    pub preview: Preview,
}

/// Works out the labels and the notes, and writes nothing.
pub fn plan(root: &Path, settings: &Config, wish: &Wish) -> Result<Plan, String> {
    let unread = |e: std::io::Error| format!("The collection cannot be read: {}.", cause(e.kind()));
    let root = root.canonicalize().map_err(unread)?;
    refuse_unfinished(&root)?;
    let paths: Result<Vec<String>, String> =
        wish.paths.iter().map(|path| inside(&root, path)).collect();
    let owner = |path: &str| {
        let full = root.join(path);
        let of_project = || way_of_codeflow(&full, &full).map(|_| "CodeFlow");
        settings.owner_of(path).or_else(of_project)
    };
    let wanted = adoption::Wish {
        paths: &paths?,
        doc_type: wish.doc_type,
    };
    let survey = survey(&root, settings, &wanted, &owner)?;

    let mut now = Preview::new("adopt", &root);
    now.reads(CONFIG_FILE, settings.source());
    let mut out = Plan {
        root,
        survey: Survey::default(),
        changes: Vec::new(),
        labelled: Vec::new(),
        notes: Vec::new(),
        refused: Vec::new(),
        preview: now.clone(),
    };
    for (at, gap) in survey.gaps.iter().enumerate() {
        if gap.add.is_empty() {
            continue;
        }
        let change = change(&out.root, settings, gap);
        match change.map_err(|message| without_private(&message, &[&gap.path]))? {
            Ok(change) => {
                now.reads(&change.seen.name, &change.seen.content);
                now.writes(&change.seen.name, Some(&change.content));
                out.changes.push(change);
                out.labelled.push(at);
            }
            Err(reason) => out.refused.push(format!("{}{reason}", gap.path)),
        }
    }
    for (at, note) in survey.notes.iter().enumerate() {
        let rule = note.doc_type.as_deref();
        if let Some(rule) = rule.and_then(|name| settings.type_rule(name)) {
            let (text, _) = new::text(rule, &note.title, note.date.as_deref(), true)
                .map_err(|e| format!("{}: {e} Nothing written.", note.path))
                .map_err(|message| without_private(&message, &[&note.path]))?;
            now.writes(&note.path, Some(text.as_bytes()));
            out.notes.push((at, text));
        }
    }
    out.survey = survey;
    out.preview = now;
    Ok(out)
}

/// `message` without the private values in the names of these `paths`. Each
/// name is hidden by itself, so that the folder can still be seen.
fn without_private(message: &str, paths: &[&str]) -> String {
    let names = paths.iter().flat_map(|path| path.split('/'));
    let private = names.filter(|name| hidden(name) != **name);
    private.fold(message.to_string(), |message, name| {
        message.replace(name, &hidden(name))
    })
}

/// The path of `given` from the folder of the collection.
fn inside(root: &Path, given: &Path) -> Result<String, String> {
    let shown = show_native_path(Paths::Revealed, given);
    let real = given.canonicalize().map_err(|e| {
        format!(
            "{shown} cannot be opened: {}. Nothing written.",
            cause(e.kind())
        )
    })?;
    let Ok(path) = real.strip_prefix(root) else {
        return Err(format!(
            "{shown} lies outside the collection. Nothing written."
        ));
    };
    let names: Option<Vec<&str>> = path.iter().map(|name| name.to_str()).collect();
    names
        .map(|names| names.join("/"))
        .ok_or_else(|| format!("The name {shown} is not UTF-8. Nothing written."))
}

/// The document with its new labels, or why Lore cannot add them. The outer
/// error stops the whole run.
fn change(
    root: &Path,
    settings: &Config,
    gap: &Gap,
) -> Result<Result<Replacement, String>, String> {
    let seen = look(root, &root.join(&gap.path)).map_err(|stopped| stopped.message())?;
    let again = || {
        format!(
            "{} changed while Lore was reading. Nothing written. Run the same command again.",
            gap.path
        )
    };
    let text = std::str::from_utf8(&seen.content).map_err(|_| again())?;
    let new = match with_labels(text, &gap.add) {
        Ok(new) => new,
        Err(Trouble::Changed) => return Err(again()),
        Err(Trouble::Form(reason)) => return Ok(Err(reason)),
        Err(Trouble::Own) => {
            return Err(format!(
                "Lore's own result did not pass its check ({}). Nothing written. Please report \
                 this.",
                gap.path
            ))
        }
    };
    let limit = settings.max_file_bytes;
    if new.len() as u64 > limit {
        return Ok(Err(format!(
            ": it would be larger than {limit} bytes. Raise max_file_bytes in lore.yaml."
        )));
    }
    let content = new.into_bytes();
    Ok(Ok(Replacement { seen, content }))
}

/// Why a document gets no labels.
#[derive(Debug, PartialEq, Eq)]
enum Trouble {
    /// It is not what the survey saw.
    Changed,
    /// Its block has a form that Lore does not change, with the line in front.
    Form(String),
    /// A fault in Lore.
    Own,
}

/// `text` with these labels: behind the last one of its block, or in a new
/// block above it. All that was there stays as it is.
fn with_labels(text: &str, add: &[(&'static str, String)]) -> Result<String, Trouble> {
    let set = |(label, value): &(&str, String)| {
        let value = match *label {
            "date" => Value::Plain(value.clone()),
            _ => Value::Text(value.clone()),
        };
        (label.to_string(), Change::Set(value))
    };
    let mut changes: Vec<(String, Change)> = add.iter().map(set).collect();
    let mark = if text.starts_with('\u{feff}') {
        "\u{feff}"
    } else {
        ""
    };
    let bare = &text[mark.len()..];
    let new = match frontmatter::split(bare) {
        Split::Block { .. } => {
            let edited = lines::change(text, &changes).map_err(|refused| {
                let line = refused
                    .line
                    .map_or(String::new(), |line| format!(":{line}"));
                Trouble::Form(format!("{line}: {}", refused.message))
            })?;
            // A label that is there by now would be overwritten.
            if edited.lines.iter().any(|line| line.old.is_some()) {
                return Err(Trouble::Changed);
            }
            edited.text
        }
        Split::Missing => {
            if !add.iter().any(|(label, _)| *label == "type") {
                changes.push(("type".to_string(), Change::Remove));
            }
            let block = lines::change("---\ntype: x\n---\n", &changes).map_err(|_| Trouble::Own)?;
            let mut block = block.text;
            if !bare.is_empty() && !bare.starts_with(['\n', '\r']) {
                block.push('\n');
            }
            let first_end = bare.find('\n');
            if first_end.is_some_and(|at| bare[..at].ends_with('\r')) {
                block = block.replace('\n', "\r\n");
            }
            format!("{mark}{block}{bare}")
        }
        Split::Unterminated => return Err(Trouble::Changed),
    };
    is_right(bare, &new[mark.len()..], add)
        .then_some(new)
        .ok_or(Trouble::Own)
}

/// Whether `new` holds every line of `old` and no more than these labels.
fn is_right(old: &str, new: &str, add: &[(&'static str, String)]) -> bool {
    let labels = |text: &str| match frontmatter::split(text) {
        Split::Block {
            yaml, body_offset, ..
        } => frontmatter::parse(yaml).ok().map(|f| (f, body_offset)),
        Split::Missing => Some((Fields::default(), 0)),
        Split::Unterminated => None,
    };
    let (Some((before, old_body)), Some((after, new_body))) = (labels(old), labels(new)) else {
        return false;
    };
    let is_same_text = match old_body {
        // The new block may end with an empty line.
        0 => {
            new[new_body..].trim_start_matches(['\r', '\n']) == old.trim_start_matches(['\r', '\n'])
        }
        _ => new[new_body..] == old[old_body..],
    };
    let holds = |(label, value): &(&str, String)| {
        after.get(label) == Some(&FieldValue::Scalar(value.clone()))
    };
    let kept = before.fields.iter().zip(&after.fields);
    is_same_text
        && new.ends_with(&old[old_body..])
        && after.fields.len() == before.fields.len() + add.len()
        && kept
            .into_iter()
            .all(|(a, b)| a.key == b.key && a.value == b.value)
        && after.duplicates.is_empty()
        && add.iter().all(holds)
}

impl Plan {
    /// The notes that are written.
    pub fn new_notes(&self) -> impl Iterator<Item = &Note> {
        self.notes.iter().map(|(at, _)| &self.survey.notes[*at])
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.notes.is_empty()
    }

    /// How many documents and files are still not labelled after this run.
    pub fn not_labelled_then(&self) -> usize {
        let gaps = self.survey.gaps.iter().enumerate();
        let refused = gaps.filter(|(at, gap)| {
            gap.missing.is_empty() && !gap.add.is_empty() && !self.labelled.contains(at)
        });
        self.survey.not_labelled_then() + refused.count()
    }

    /// Writes the notes and then the labels, one file after the other. Before
    /// the first one it finds out whether all of them can be written.
    pub fn write(&self) -> Result<(), Stopped> {
        self.write_with(&|_, _| Ok(())).map_err(|stopped| {
            let names = self.names();
            let shown = |text: &String| without_private(text, &names);
            Stopped {
                cause: shown(&stopped.cause),
                next: shown(&stopped.next),
                done: stopped.done.iter().map(shown).collect(),
                left: stopped.left.iter().map(shown).collect(),
                kept_aside: stopped.kept_aside,
            }
        })
    }

    /// The files that this run writes, in their order.
    fn names(&self) -> Vec<&str> {
        let notes = self.new_notes().map(|note| &*note.path);
        let changes = self.changes.iter().map(|change| &*change.seen.name);
        notes.chain(changes).collect()
    }

    fn write_with(&self, before: Before) -> Result<(), Stopped> {
        write::check_write_support(write::Platform::current(), write::WriteKind::EditExisting)?;
        // One note stands for all in its folder.
        let mut folders: BTreeMap<&str, &str> = BTreeMap::new();
        for note in self.new_notes() {
            let folder = note.path.rsplit_once('/').map_or("", |(folder, _)| folder);
            folders.insert(folder, &note.path);
        }
        for (folder, name) in folders {
            write::may_write_into(&self.root, Path::new(folder))?;
            write::may_link(&self.root, Path::new(folder), None, name, before)?;
        }
        write::may_replace_all(&self.changes, before)?;

        let names = self.names();
        let stop = |n: usize, stopped: Stopped| {
            // A file may be in place although something went wrong after it.
            let (done, left) = names.split_at(n + stopped.done.len());
            let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
            Stopped {
                done: owned(done),
                left: owned(left),
                ..stopped
            }
        };
        for (n, (at, text)) in self.notes.iter().enumerate() {
            let path = Path::new(&self.survey.notes[*at].path);
            let _ = write::put(
                &self.root,
                path,
                Source::Text(text.as_bytes()),
                None,
                before,
            )
            .map_err(|stopped| stop(n, stopped))?;
        }
        for (n, change) in self.changes.iter().enumerate() {
            write::replace_with(std::slice::from_ref(change), before)
                .map_err(|stopped| stop(self.notes.len() + n, stopped))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::Step;
    use lore_core::load_config;
    use std::cell::Cell;
    use std::{fs, io};

    const LABELS: [(&str, &str); 3] =
        [("type", "guide"), ("title", "A: b"), ("date", "2026-03-01")];

    fn labels(names: &[&str]) -> Vec<(&'static str, String)> {
        let wanted = LABELS.into_iter().filter(|(name, _)| names.contains(name));
        wanted
            .map(|(name, value)| (name, value.to_string()))
            .collect()
    }

    #[test]
    fn adopt_13_a_new_block_stands_above_the_text() {
        let all = labels(&["type", "title", "date"]);
        let block = "---\ntype: guide\ntitle: \"A: b\"\ndate: 2026-03-01\n---\n";
        for (old, new) in [
            ("# A\n", format!("{block}\n# A\n")),
            ("\n# A", format!("{block}\n# A")),
            ("", block.to_string()),
            ("\u{feff}# A\n", format!("\u{feff}{block}\n# A\n")),
            (
                "# A\r\nb\n",
                format!("{block}\n").replace('\n', "\r\n") + "# A\r\nb\n",
            ),
        ] {
            assert_eq!(with_labels(old, &all), Ok(new), "{old:?}");
        }
        let one = with_labels("a\n", &labels(&["title"]));
        assert_eq!(one, Ok("---\ntitle: \"A: b\"\n---\n\na\n".to_string()));
    }

    #[test]
    fn adopt_13_labels_that_are_there_stay_byte_for_byte() {
        let old = "\u{feff}---\r\ntitle:   'x'  # mine\r\nother: [a,  b]\r\n---\r\ntext  \r\n";
        let new = old.replace("b]\r\n", "b]\r\ntype: guide\r\ndate: 2026-03-01\r\n");
        assert_eq!(with_labels(old, &labels(&["type", "date"])), Ok(new));
        // A label that came in since the survey is not overwritten.
        let changed = with_labels(old, &labels(&["title"]));
        assert_eq!(changed, Err(Trouble::Changed));
    }

    #[test]
    fn adopt_13_a_comment_in_the_block_stays_wherever_it_stands() {
        let old = "---\n# on top\nmine: 1 # behind\n# between\nlist:\n  - a\n  # indented\n  - b\n\
                   # at the end\n---\n# A\n";
        let new = with_labels(old, &labels(&["type", "date"])).unwrap();
        let added = ["type: guide", "date: 2026-03-01"];
        let kept: Vec<&str> = new.lines().filter(|line| !added.contains(line)).collect();
        assert_eq!(kept, old.lines().collect::<Vec<_>>(), "{new}");
        assert_eq!(new.lines().count(), old.lines().count() + 2, "{new}");
    }

    #[test]
    fn g35_a_message_hides_each_private_name_and_keeps_the_folder() {
        let message = "notes/192.168.0.1.md is read-only.";
        let shown = without_private(message, &["notes/192.168.0.1.md"]);
        assert_eq!(shown, "notes/[hidden: network] is read-only.");
        let plain = "notes/a.md is read-only.";
        assert_eq!(without_private(plain, &["notes/a.md"]), plain);
    }

    struct Scratch(PathBuf);

    const TEXTS: [(&str, &str); 3] = [
        ("guides/2026-03-01-a.md", "# A\n\ntext\n"),
        ("guides/2026-03-01-b.md", "---\nmine: 1\n---\n# B\n"),
        ("guides/2026-03-01-c.pdf", "%PDF"),
    ];

    impl Scratch {
        fn new() -> Scratch {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("lore-adopt-{}-{n}", std::process::id());
            let root = std::env::temp_dir().join(name);
            fs::create_dir(&root).unwrap(); // fails if the folder exists
            let scratch = Scratch(root.canonicalize().unwrap());
            fs::create_dir(scratch.0.join("guides")).unwrap();
            let settings = "types: {guide: {folder: guides}}\nlabels: {mine: {form: number}}\n";
            fs::write(scratch.0.join(CONFIG_FILE), settings).unwrap();
            for (name, text) in TEXTS {
                fs::write(scratch.0.join(name), text).unwrap();
            }
            scratch
        }

        fn plan(&self) -> Plan {
            let settings = load_config(&self.0.join(CONFIG_FILE)).unwrap();
            let wish = Wish {
                paths: &[],
                doc_type: None,
            };
            plan(&self.0, &settings, &wish).unwrap()
        }

        /// The names and texts in the folder `guides`.
        fn files(&self) -> BTreeMap<String, String> {
            let entries = fs::read_dir(self.0.join("guides")).unwrap();
            let file = |entry: io::Result<fs::DirEntry>| {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                (name, fs::read_to_string(entry.path()).unwrap())
            };
            entries.map(file).collect()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn adopt_6_g6_and_g8_a_step_that_fails_loses_no_text_and_the_same_call_goes_on() {
        let whole = Scratch::new();
        whole.plan().write().unwrap();
        let end = whole.files();
        assert_eq!(end.len(), 4);
        assert!(whole.plan().is_empty(), "the second run finds something");
        let mut stops = 0;
        for at in 0.. {
            let scratch = Scratch::new();
            let step = Cell::new(0);
            let fail = |_: Step, _: &str| {
                step.set(step.get() + 1);
                match step.get() == at + 1 {
                    true => Err(io::ErrorKind::StorageFull.into()),
                    false => Ok(()),
                }
            };
            let result = scratch.plan().write_with(&fail);
            let files = scratch.files();
            for (name, text) in TEXTS {
                let name = name.strip_prefix("guides/").unwrap();
                let now = files.get(name);
                let is_whole = now == end.get(name) || now.is_some_and(|now| now == text);
                assert!(is_whole, "step {at}: {name}: {now:?}");
            }
            if step.get() <= at {
                assert!(result.is_ok());
                break;
            }
            stops += usize::from(result.is_err());
            scratch.plan().write().unwrap();
            assert_eq!(scratch.files(), end, "step {at}");
        }
        assert!(stops >= 10, "only {stops} steps stopped the run");
    }

    #[test]
    fn g6_and_g32_a_document_that_changes_before_the_first_write_stops_all() {
        let scratch = Scratch::new();
        let plan = scratch.plan();
        fs::write(scratch.0.join(TEXTS[1].0), "mine\n").unwrap();
        let before = scratch.files();
        let stopped = plan.write().unwrap_err();
        let message = stopped.message();
        assert!(message.contains("changed while Lore was writing. Nothing written."));
        assert_eq!(scratch.files(), before);
    }

    #[test]
    fn g32_a_text_saved_right_before_the_exchange_is_kept() {
        let scratch = Scratch::new();
        let file = scratch.0.join(TEXTS[1].0);
        let save = |step: Step, name: &str| {
            if step == Step::Exchange && name == TEXTS[1].0 {
                fs::write(&file, "mine\n")?;
            }
            Ok(())
        };
        let stopped = scratch.plan().write_with(&save).unwrap_err();
        assert_eq!(stopped.left, [TEXTS[1].0]);
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine\n");
    }

    #[test]
    fn g28_a_disk_without_hard_links_is_refused_before_the_first_write() {
        let scratch = Scratch::new();
        let before = scratch.files();
        let refuse = |step: Step, _: &str| match step {
            Step::Link => Err(io::ErrorKind::Unsupported.into()),
            _ => Ok(()),
        };
        let stopped = scratch.plan().write_with(&refuse).unwrap_err();
        let cause = "This disk cannot protect a new file from being overwritten.";
        assert_eq!(stopped.cause, cause);
        assert_eq!(scratch.files(), before);
    }

    #[cfg(unix)]
    #[test]
    fn g33_a_folder_exchanged_for_a_link_stops_the_run() {
        let scratch = Scratch::new();
        let folder = scratch.0.join("guides");
        let aside = scratch.0.join("aside");
        let exchange = |step: Step, name: &str| {
            if step == Step::Exchange && name == TEXTS[0].0 {
                fs::rename(&folder, &aside)?;
                fs::create_dir(scratch.0.join("other"))?;
                std::os::unix::fs::symlink(scratch.0.join("other"), &folder)?;
            }
            Ok(())
        };
        // The first document lies in the folder that Lore holds, wherever that
        // is by now. The next one finds the link and is not written.
        let stopped = scratch.plan().write_with(&exchange).unwrap_err();
        let cause = "guides/ is now a link that leads elsewhere. Stopped.";
        assert_eq!(stopped.cause, cause);
        assert_eq!(stopped.left, [TEXTS[1].0]);
        assert_eq!(fs::read_dir(scratch.0.join("other")).unwrap().count(), 0);
        let text = fs::read_to_string(aside.join("2026-03-01-b.md")).unwrap();
        assert_eq!(text, TEXTS[1].1);
    }
}
