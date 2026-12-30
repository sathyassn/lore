//! `lore adopt`: takes over an existing folder.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use lore_core::adoption::{Doubt, Folder, Gap, Note, Survey};
use lore_core::documents::Cause;
use lore_core::privacy::{scan, show_native_path};
use lore_core::{Paths, PrivacyOptions};
use lore_edit::adopt::{plan, Plan, Wish};
use lore_edit::fix::name_shown;
use lore_edit::init::in_quotes;

use crate::args::{answer, take_value, Args, ParseError, Parsed, PreviewArgs};
use crate::check::open_collection;
use crate::command::{Command, Outcome};

pub const COMMAND: Option<Command> = Some(Command {
    name: "adopt",
    usage: || USAGE.to_string(),
    run: |args| answer(parse(args), run),
});

const USAGE: &str = "\
usage: lore adopt [PATH]... [--type TYPE] [--all]
                  [--save-preview FILE | --preview FILE] [--write]

Takes over a folder that holds documents already. It shows folder by folder what
is there and which type it proposes, adds the labels type, title and date where
they are missing, and writes a note for each PDF, photo or office file that has
none. Every line that is there stays as it is, and nothing is moved.
Without --write it only shows what it would write.

A folder is sure if lore.yaml names it for one type and nothing in it speaks
against that. Only there Lore writes by itself. For everything else, say the type:
  lore adopt plan/roadmap.md plan/battery.md --type plan --write
The title is the first heading, or else the name of the file. A date comes only
from a file name that begins with a day.

  PATH                 only these files and folders (default: the collection)
  --type TYPE          the type for the documents and files in PATH that have none
  --all                show every line, not only the first ten of each list
  --save-preview FILE  also save what was read and what would be written, as
                       names and checksums, in a new file
  --preview FILE       stop before the first write if anything differs from the
                       saved preview; the rest of the call stays the same
  --write              write the labels and notes

If the run stops in the middle, every file is whole, and the same call goes on.

exit status: 0 done or shown, 2 refused, not finished, or a file or folder that
could not be read. A document whose labels cannot be read or changed is listed and
gives 0. lore check stops at labels that cannot be read.";

/// So many lines of a list are shown without `--all`.
const SHOWN: usize = 10;

#[derive(Debug)]
struct AdoptArgs {
    paths: Vec<PathBuf>,
    doc_type: Option<String>,
    all: bool,
    preview: PreviewArgs,
    write: bool,
}

fn parse(args: &[OsString]) -> Result<Parsed<AdoptArgs>, ParseError> {
    let failed = |message: String| ParseError::with_usage(message, USAGE);
    let mut parsed = AdoptArgs {
        paths: Vec::new(),
        doc_type: None,
        all: false,
        preview: PreviewArgs::default(),
        write: false,
    };
    let mut iter = Args::new(args);
    while let Some(arg) = iter.next() {
        let (flag, inline) = iter.split_flag(arg);
        let taken = parsed.preview.take(flag, inline, &mut iter);
        if taken.map_err(failed)? {
            continue;
        }
        match (flag, inline) {
            (Some("-h" | "--help"), None) => return Ok(Parsed::Help(USAGE.to_string())),
            (Some("--write"), None) => parsed.write = true,
            (Some("--all"), None) => parsed.all = true,
            (Some("--type"), _) => {
                let value = take_value("--type", inline, &mut iter).map_err(failed)?;
                let value = value.into_string();
                let value = value.map_err(|_| failed("--type must be valid UTF-8".to_string()))?;
                if parsed.doc_type.replace(value).is_some() {
                    return Err(failed("--type is given twice".to_string()));
                }
            }
            _ if iter.is_option(arg) => {
                let name = flag.map(crate::args::show_arg);
                let name = name.as_deref().unwrap_or("this option");
                return Err(failed(format!("unknown option {name}")));
            }
            _ => parsed.paths.push(PathBuf::from(arg)),
        }
    }
    parsed.preview.check(parsed.write).map_err(failed)?;
    if parsed.doc_type.is_some() && parsed.paths.is_empty() {
        return Err(failed(
            "--type needs the files or folders that have this type".to_string(),
        ));
    }
    Ok(Parsed::Run(parsed))
}

fn run(args: AdoptArgs) -> Result<Outcome, String> {
    if args.write || args.preview.save.is_some() {
        lore_edit::write::check_write_support(
            lore_edit::write::Platform::current(),
            lore_edit::write::WriteKind::EditExisting,
        )
        .map_err(|stopped| stopped.message())?;
    }
    let start = args.paths.first().cloned();
    let start = start.unwrap_or_else(|| PathBuf::from("."));
    let (root, settings) = open_collection(&start, None).map_err(|e| e.to_string())?;
    let saved = args.preview.open()?;
    let wish = Wish {
        paths: &args.paths,
        doc_type: args.doc_type.as_deref(),
    };
    let plan = plan(&root, &settings, &wish)?;
    if let Some(saved) = &saved {
        saved.check(&plan.preview)?;
    }
    if let Some(file) = &args.preview.save {
        let saved = plan.preview.save(file);
        saved.map_err(|stopped| stopped.message())?;
    }
    if args.write {
        if let Err(stopped) = plan.write() {
            return Ok(Outcome::stopped(&stopped));
        }
    }

    let is_saved = args.preview.save.is_some();
    let mut out = overview(&plan, args.all, args.write, is_saved);
    if args.paths.is_empty() {
        let private = scan(&root, Some(&settings), &PrivacyOptions::default());
        match private.map_err(|e| e.to_string())?.findings.len() {
            0 => {}
            n => {
                out += &format!(
                    "Private data: {}. See with: lore privacy\n\n",
                    count(n, "place")
                );
            }
        }
    }
    let before = plan.survey.not_labelled();
    let then = plan.not_labelled_then();
    out += &match args.write {
        true => format!("Not yet labelled: {then} (before this run {before}).\n"),
        false => format!("Not yet labelled: {before}. After this run: {then}.\n"),
    };
    let documents = count(plan.labelled.len(), "document");
    let notes_count = plan.new_notes().count();
    let notes = count(notes_count, "note");
    let still_missing: Vec<&Gap> = plan
        .labelled
        .iter()
        .map(|at| &plan.survey.gaps[*at])
        .filter(|gap| !gap.missing.is_empty())
        .collect();
    let mut missing_names: Vec<&str> = Vec::new();
    for gap in &still_missing {
        for label in &gap.missing {
            if !missing_names.contains(&label.as_str()) {
                missing_names.push(label.as_str());
            }
        }
    }
    let lacking = still_missing.len();
    let lack_verb = if lacking == 1 { "lacks" } else { "lack" };
    let missing_list = missing_names.join(", ");
    out += &match (plan.is_empty(), args.write) {
        (true, _) => "Nothing to write.\n".to_string(),
        (_, true) if lacking > 0 && notes_count == 0 => format!(
            "Labels added to {documents}, {lacking} still {lack_verb} required labels \
             ({missing_list}).\n"
        ),
        (_, true) if lacking > 0 => format!(
            "Labels added to {documents} and wrote {notes}, {lacking} still {lack_verb} required \
             labels ({missing_list}).\n"
        ),
        (_, true) => format!("Added labels to {documents} and wrote {notes}.\n"),
        (_, false) if lacking > 0 && notes_count == 0 => format!(
            "Would add labels to {documents}, {lacking} still {lack_verb} required labels \
             ({missing_list}).\n{}",
            args.preview.what_next()
        ),
        (_, false) if lacking > 0 => format!(
            "Would add labels to {documents} and write {notes}, {lacking} still {lack_verb} \
             required labels ({missing_list}).\n{}",
            args.preview.what_next()
        ),
        (_, false) => format!(
            "Would add labels to {documents} and write {notes}.\n{}",
            args.preview.what_next()
        ),
    };
    // Broken labels are a fault of the document, which `lore check` stops at.
    let is_unread = |cause: Cause| cause != Cause::Labels;
    let has_gap = plan.survey.unread.iter().any(|u| is_unread(u.cause));
    Ok(Outcome::done(out, if has_gap { 2 } else { 0 }))
}

/// A list of the overview under its head, with an empty line behind it.
struct Lists {
    out: String,
    all: bool,
}

impl Lists {
    fn add(&mut self, head: &str, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        self.out += &format!("{head}\n");
        // One more line would take the place of the line that counts it.
        let shown = match self.all || lines.len() <= SHOWN + 1 {
            true => lines.len(),
            false => SHOWN,
        };
        for line in &lines[..shown] {
            self.out += &format!("  {line}\n");
        }
        if shown < lines.len() {
            let left = lines.len() - shown;
            self.out += &format!("  and {left} more, shown with --all\n");
        }
        self.out.push('\n');
    }
}

/// All that was found, one list after the other. `is_saved` is true for a call
/// with `--save-preview`.
fn overview(plan: &Plan, all: bool, is_written: bool, is_saved: bool) -> String {
    let survey = &plan.survey;
    let mut lists = Lists {
        out: String::new(),
        all: true,
    };
    // Every folder is shown, as each needs a decision.
    let folders = survey.folders.iter().map(folder_line).collect();
    lists.add("Folders:", folders);
    lists.all = all;

    let labelled = plan.labelled.iter().map(|at| &survey.gaps[*at]);
    let head = if is_written {
        "Labels added:"
    } else {
        "Labels to add:"
    };
    lists.add(head, labelled.map(gap_line).collect());
    let head = if is_written {
        "Notes written:"
    } else {
        "Notes to write:"
    };
    let notes = plan.new_notes().map(|note| note_line(note, is_written));
    lists.add(head, notes.collect());
    // A call can use what the run writes only after it.
    let first = if is_written || plan.is_empty() {
        "Give"
    } else if is_saved {
        // The last line is `PreviewArgs::what_next`, which names the call.
        "Write what the preview holds first, as the last line says. Then give"
    } else {
        "Repeat the same command with --write first. Then give"
    };
    add_what_needs_a_type(&mut lists, survey);
    let open = survey.gaps.iter().enumerate().filter(|(at, gap)| {
        gap.add.is_empty() && gap.doc_type.is_some() && !plan.labelled.contains(at)
    });
    let open = open.map(|(_, gap)| {
        let labels = gap.missing.join(" and no ");
        format!(
            "{}: no {labels}. Counts as not yet labelled.",
            name_shown(&gap.path)
        )
    });
    lists.add("Labels that only you know:", open.collect());
    let gaps = survey.gaps.iter();
    let typed = gaps.filter(|gap| gap.doc_type.is_some() && !gap.missing.is_empty());
    let notes = plan.new_notes().filter(|note| !note.missing.is_empty());
    let paths = typed.map(|gap| &gap.path);
    let paths: Vec<&String> = paths.chain(notes.map(|note| &note.path)).collect();
    if !paths.is_empty() {
        lists.out += &format!(
            "{first} the missing labels, in the folder of lore.yaml, with: lore set FILE... \
             LABEL=VALUE... --write\n{}\n",
            quotes_needed(paths)
        );
    }
    add_what_stays(&mut lists, plan);
    let moves = survey.to_move.iter().map(|(old, new)| {
        let quoted = |path: &str| in_quotes(&name_shown(path));
        format!("lore move {} {}", quoted(old), quoted(new))
    });
    lists.add(
        "To move, as the last step, one call for each document, in the folder of lore.yaml:",
        moves.collect(),
    );
    lists.out
}

/// A line that shows the first of the `paths` with a space as a shell needs it,
/// if there is one.
fn quotes_needed<'a>(paths: impl IntoIterator<Item = &'a String>) -> String {
    let spaced = paths.into_iter().find(|path| path.contains(' '));
    spaced.map_or(String::new(), |path| {
        format!(
            "A path with a space needs quotes: {}\n",
            in_quotes(&name_shown(path))
        )
    })
}

fn folder_line(folder: &Folder) -> String {
    let mut line = match folder.path.as_str() {
        "" => "./".to_string(),
        path => format!("{}/", name_shown(path)),
    };
    line += &format!(" {}", count(folder.documents, "document"));
    // Nobody has to decide anything about such a folder.
    if folder.not_labelled + folder.files == 0 {
        return line + ", all labelled";
    }
    if folder.not_labelled < folder.documents {
        line += &format!(" ({} not labelled)", folder.not_labelled);
    }
    if folder.files > 0 {
        line += &format!(", {} without a note", count(folder.files, "file"));
    }
    let name = folder.doc_type.as_deref();
    line + &match (&folder.doubt, name) {
        (None, Some(name)) => format!(" -> {name} (sure)"),
        (Some(Doubt::OnlyName), Some(name)) => {
            format!(" -> {name} (unsure: only the name of the folder fits)")
        }
        (Some(Doubt::Mixed(cause)), Some(name)) => {
            format!(" -> {name} (unsure: mixed, {})", name_shown(cause))
        }
        (Some(Doubt::Mixed(cause)), None) => format!(" (unsure: mixed, {})", name_shown(cause)),
        _ => " (unsure: no type has this folder)".to_string(),
    }
}

fn gap_line(gap: &Gap) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (label, value) in &gap.add {
        parts.push(match *label {
            "title" => format!("+ title: \"{value}\""),
            label => format!("+ {label}: {value}"),
        });
    }
    parts.extend(
        gap.missing
            .iter()
            .map(|label| format!("{label} is missing")),
    );
    let (there, needed) = gap.there;
    format!(
        "{}: {} ({there} of {needed} labels were there)",
        name_shown(&gap.path),
        parts.join(", ")
    )
}

fn note_line(note: &Note, is_written: bool) -> String {
    let files: Vec<String> = note.files.iter().map(|file| name_shown(file)).collect();
    let would = if is_written { "wrote" } else { "would write" };
    let date = note.date.iter().map(|date| format!("date {date}"));
    let missing = note.missing.iter().map(|label| format!("no {label}"));
    let rest: Vec<String> = date.chain(missing).collect();
    format!(
        "{}: {would} the note {} (type {}, title \"{}\", {})",
        files.join(" and "),
        name_shown(&note.path),
        note.doc_type.as_deref().unwrap_or_default(),
        name_shown(&note.title),
        rest.join(", ")
    )
}

/// The documents and files of the folders that do not say their type.
fn add_what_needs_a_type(lists: &mut Lists, survey: &Survey) {
    let mut any = None;
    for folder in &survey.folders {
        let documents = survey.gaps.iter().filter(|gap| {
            gap.folder == folder.path && gap.doc_type.is_none() && gap.open.contains(&"type")
        });
        let documents: Vec<String> = documents.map(|gap| name_shown(&gap.path)).collect();
        let name = match folder.path.as_str() {
            "" => "./".to_string(),
            path => format!("{}/", name_shown(path)),
        };
        let what = match folder.doubt {
            Some(Doubt::Mixed(_)) => "mixed",
            Some(Doubt::OnlyName) => "only its name fits",
            _ => "no type",
        };
        let number = count(documents.len(), "document");
        if !documents.is_empty() {
            any = Some(());
            lists.add(
                &format!("{name}: {what}. {number} to read one by one:"),
                documents,
            );
        }
    }
    let files = survey.notes.iter().filter(|note| note.doc_type.is_none());
    let files: Vec<String> = files
        .flat_map(|note| note.files.iter().map(|file| name_shown(file)))
        .collect();
    if !files.is_empty() {
        any = Some(());
        lists.add(
            "Files without a note, in a folder without a sure type:",
            files,
        );
    }
    if any.is_some() {
        let gaps = survey.gaps.iter().filter(|gap| gap.doc_type.is_none());
        let notes = survey.notes.iter().filter(|note| note.doc_type.is_none());
        let files = notes.flat_map(|note| &note.files);
        lists.out += &format!(
            "Give them their type, in the folder of lore.yaml, with: lore adopt PATH... --type \
             TYPE --write\n{}\n",
            quotes_needed(gaps.map(|gap| &gap.path).chain(files))
        );
    }
}

/// What this run does not touch, and why.
fn add_what_stays(lists: &mut Lists, plan: &Plan) {
    let survey = &plan.survey;
    let refused = plan.refused.iter();
    let refused = refused.map(|line| format!("{} Left as it is.", name_shown(line)));
    let unread = survey.unread.iter().map(|unread| {
        let line = unread.line.map_or(String::new(), |line| format!(":{line}"));
        let name = name_shown(&unread.path.display());
        format!(
            "{name}{line}: {} Left as it is.",
            name_shown(&unread.reason)
        )
    });
    lists.add("Cannot be labelled:", refused.chain(unread).collect());

    let others = survey.other_names.iter().map(|other| {
        let path = name_shown(&other.path);
        format!(
            "{path} has {}. This collection uses {}: lore set {} --rename {}={}, or keep the \
             name with a line in lore.yaml.",
            other.name,
            other.here,
            in_quotes(&path),
            other.name,
            other.here
        )
    });
    lists.add(
        "Labels with other names, with the calls for the folder of lore.yaml:",
        others.collect(),
    );

    let same = survey.same_names.iter().map(|line| name_shown(line));
    lists.add("Two names for one file on many disks:", same.collect());

    let taken = survey.taken.iter().map(|(file, other)| {
        let (file, other) = (name_shown(file), name_shown(other));
        format!("{file}: {other} has the name of its note, and Lore cannot read it as one.")
    });
    let private = survey.private_names.iter().map(|file| {
        // The folder stays visible, so that the file can be found.
        let file = show_native_path(Paths::Revealed, Path::new(file));
        format!(
            "{file}: its name holds private data, which a note would repeat. Rename the file, \
             then run again."
        )
    });
    lists.add(
        "Notes that cannot be written:",
        taken.chain(private).collect(),
    );

    let shared = survey.shared_notes.iter().map(|(note, files)| {
        let files: Vec<String> = files.iter().map(|file| name_shown(file)).collect();
        format!(
            "{} is the note of {}.",
            name_shown(note),
            files.join(" and ")
        )
    });
    lists.add("One note for several files:", shared.collect());

    let pictures = survey.pictures.iter().map(|(picture, document)| {
        let (picture, document) = (name_shown(picture), name_shown(document));
        format!("{picture} is shown by {document}. No note.")
    });
    lists.add("Pictures in documents:", pictures.collect());

    let alone = survey.left_alone.iter();
    let alone = alone.map(|path| format!("{}: left alone.", name_shown(path)));
    let records = survey.records.iter();
    let records = records.map(|(path, owner)| {
        let path = name_shown(path);
        format!("{path}: belongs to {owner}, left alone.")
    });
    let outside = survey.outside.iter().map(|path| {
        let path = name_shown(path);
        format!("{path}: a link that leaves the collection. Not read.")
    });
    let alone = alone.chain(records).chain(outside);
    lists.add("Left alone:", alone.collect());

    if survey.in_inbox > 0 {
        let papers = count(survey.in_inbox, "paper");
        lists.out += &format!("In the inbox: {papers}. File them in the folder of their type.\n\n");
    }
}

fn count(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}
