//! `lore put`: files a paper from the inbox with a note about it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use lore_core::config::TypeRule;
use lore_core::privacy::{hidden, private_kind, show_native_path};
use lore_core::targets::is_page;
use lore_core::unfinished::{breaks_a_line, shell_native_path, show_call};
use lore_core::{Config, Paths, PrivacyCategory, TreePath};
use lore_edit::new::{self, Wanted};
use lore_edit::put::{as_argument, left_by, name_of, plan, Paper, Plan, Wish as Filed};
use lore_edit::record::Record;
use lore_edit::relocate;
use lore_edit::write::{look_anywhere, Replacement, Seen};

use crate::args::{answer, take_value, Args, ParseError, Parsed, PreviewArgs};
use crate::check::open_collection;
use crate::command::{Command, Outcome};
use crate::relocate::{carry_out, not_removed};
use crate::set::{
    change_labels, find, given_twice, holds_value, labels_of, one_value, wish, with_article, Wish,
    Wishes,
};

pub const COMMAND: Option<Command> = Some(Command {
    name: "put",
    usage: || USAGE.to_string(),
    run: |args| answer(parse(args, USAGE), put),
});

const USAGE: &str = "\
usage: lore put FILE... --type TYPE --name NAME [LABEL=VALUE]... [--folder DIR]
                [--save-preview FILE | --preview FILE] [--write]
       lore put FILE.md [--type TYPE] [--name NAME] [--folder DIR]
                [--save-preview FILE | --preview FILE] [--write]

Files a paper: the file moves to the folder of its type under the name NAME, and
gets a note with its labels. Several files make one paper with one note, in the
order of the call. A file may lie outside the collection. Lore copies and hashes
the paper without reading labels from inside it; the call says what it is.
Without --write it only shows what it would do.

  --type TYPE          what the paper is: a type in lore.yaml
  --name NAME          the name of the note and of the file, without an ending
  LABEL=VALUE          a label of the note, such as ends=2028-03-31. Without
                       title= the title comes from the name. Labels that the type
                       needs and that are missing are named
  LABEL+=ENTRY         one entry of a list, such as tags+=car
  --folder DIR         look for the collection from DIR upwards (default: the
                       current folder)
  --save-preview FILE  also save what was read and what would be written, as
                       names and checksums, in a new file
  --preview FILE       stop before the first write if anything differs from the
                       saved preview; the rest of the call stays the same
  --write              file the paper

A Markdown document needs neither --type nor --name nor labels: it has its own.
It moves to the folder of its type, and gets a name if --name is there.

Behind -- every argument is a file, also one with a = in its name.

The old file goes last, after the new one was read again and written through to
the disk, and only if it is still the file that was copied. If the run stops in
the middle, the same call finishes it.

exit status: 0 done or shown, 2 refused or not finished";

/// The arguments of a put and of a replace.
#[derive(Debug, Default)]
pub struct Filing {
    pub files: Vec<PathBuf>,
    /// The labels as the call gives them, and as they are understood.
    pub words: Vec<String>,
    pub wishes: Wishes,
    pub doc_type: Option<String>,
    pub name: Option<String>,
    pub folder: Option<PathBuf>,
    pub preview: PreviewArgs,
    pub write: bool,
}

/// Reads the arguments of a put or a replace.
pub fn parse(args: &[OsString], usage: &'static str) -> Result<Parsed<Filing>, ParseError> {
    let failed = |message: String| ParseError::with_usage(message, usage);
    let mut parsed = Filing::default();
    let mut iter = Args::new(args);
    while let Some(arg) = iter.next() {
        let (flag, inline) = iter.split_flag(arg);
        let taken = parsed.preview.take(flag, inline, &mut iter);
        if taken.map_err(failed)? {
            continue;
        }
        match (flag, inline) {
            (Some("-h" | "--help"), None) => return Ok(Parsed::Help(usage.to_string())),
            (Some("--write"), None) => parsed.write = true,
            (Some(option @ ("--type" | "--name")), _) => {
                let value = take_value(option, inline, &mut iter).map_err(failed)?;
                let value = value.to_str().map(str::trim).filter(|v| !v.is_empty());
                let Some(value) = value else {
                    return Err(failed(format!("{option} needs a value")));
                };
                let place = match option {
                    "--type" => &mut parsed.doc_type,
                    _ => &mut parsed.name,
                };
                if place.replace(value.to_string()).is_some() {
                    return Err(failed(format!("{option} is given twice")));
                }
            }
            (Some("--folder"), _) => {
                let value = take_value("--folder", inline, &mut iter).map_err(failed)?;
                parsed.folder = Some(value.into());
            }
            _ if iter.is_option(arg) => {
                let name = flag.map(crate::args::show_arg);
                let name = name.as_deref().unwrap_or("this option");
                return Err(failed(format!("unknown option {name}")));
            }
            // `flag` is empty behind `--`, where everything is a file.
            _ => match flag.and_then(|text| Some((text, wish(text)?))) {
                Some((text, (label, asked))) => {
                    let has_value = match &asked {
                        Wish::Set(value) | Wish::Add(value) => !value.trim().is_empty(),
                        _ => false,
                    };
                    if !has_value {
                        return Err(failed(format!("{label} needs a value behind the =")));
                    }
                    parsed.words.push(text.to_string());
                    parsed.wishes.push((label, asked));
                }
                None if arg.is_empty() => {}
                None => parsed.files.push(PathBuf::from(arg)),
            },
        }
    }
    if let Some(label) = given_twice(&parsed.wishes) {
        return Err(failed(format!("{label} is given twice")));
    }
    parsed.preview.check(parsed.write).map_err(failed)?;
    if parsed.files.is_empty() {
        return Err(failed("name at least one file".to_string()));
    }
    Ok(Parsed::Run(parsed))
}

impl Filing {
    /// The collection in which the paper is filed.
    pub fn collection(&self) -> Result<(PathBuf, Config), String> {
        let start = self.folder.as_deref().unwrap_or(Path::new("."));
        let (root, settings) = open_collection(start, None).map_err(|e| e.to_string())?;
        let root = root.canonicalize().map_err(|e| {
            format!(
                "The collection cannot be read: {}.",
                lore_core::folder::cause(e.kind())
            )
        })?;
        Ok((root, settings))
    }

    /// The arguments as a record holds them. It stands in the collection, so no
    /// key may come into it.
    pub fn names(&self, root: &Path) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        for file in &self.files {
            names.push(as_argument(&name_of(root, file)?));
        }
        for (option, value) in [("--type", &self.doc_type), ("--name", &self.name)] {
            if let Some(value) = value {
                names.extend([option.to_string(), value.clone()]);
            }
        }
        names.extend(self.words.iter().cloned());
        for name in &names {
            let what = match name.split_once('=') {
                Some((label, _)) if self.words.contains(name) => hidden(label),
                _ => "An argument".to_string(),
            };
            if name.contains(breaks_a_line) {
                return Err(format!(
                    "{what} holds a line break or another control sign. Nothing moved. Remove it, \
                     then run again."
                ));
            }
            if private_kind(name) == Some(PrivacyCategory::Secret) {
                return Err(format!(
                    "{what} holds a key or token. Nothing moved. Leave it out."
                ));
            }
        }
        Ok(names)
    }
}

/// Whether Lore reads this file as a document.
pub fn is_document(file: &Path) -> bool {
    is_page(&TreePath::from(&*file.to_string_lossy()))
}

fn put(args: Filing) -> Result<Outcome, String> {
    if args.write || args.preview.save.is_some() {
        lore_edit::write::check_write_support(
            lore_edit::write::Platform::current(),
            lore_edit::write::WriteKind::MoveOrRemove,
        )
        .map_err(|stopped| stopped.message())?;
    }
    let (root, settings) = args.collection()?;
    if args.files.iter().any(|file| is_document(file)) {
        return put_document(&args, &root, &settings);
    }
    let names = args.names(&root)?;
    left_by(&root, "put", &names)?;
    has_a_note(&args.files, &settings)?;
    let Some(doc_type) = &args.doc_type else {
        return Err(format!("Give --type. {}", types_of(&settings)));
    };
    let rule = new::rule_of(&root, &settings, doc_type).map_err(nothing_moved)?;
    let filed = file_as(&args, &args.files, &root, &settings, rule)?;
    let wish = Filed {
        command: "put",
        names: &names,
        papers: filed.papers.clone(),
        note: Some((filed.path.clone(), filed.text.clone())),
        old: None,
        write: args.write,
    };
    let saved = args.preview.open()?;
    let plan = plan(&root, &settings, wish, saved.as_ref())?;
    carry(&args, &plan, &filed, "")
}

pub fn nothing_moved(cause: String) -> String {
    format!("{cause} Nothing moved.")
}

/// The types that a paper can have.
fn types_of(settings: &Config) -> String {
    let own = settings.types.iter().filter(|rule| rule.owner.is_none());
    let mut types: Vec<&str> = own.map(|rule| rule.name.as_str()).collect();
    types.sort_unstable();
    format!("Types: {}.", types.join(", "))
}

/// The ending of a file in small letters.
fn ending_of(file: &Path) -> String {
    let ending = file.extension().unwrap_or_default();
    ending.to_string_lossy().to_lowercase()
}

/// Refuses files of a kind that needs no note.
pub fn has_a_note(files: &[PathBuf], settings: &Config) -> Result<(), String> {
    let has_none = |file: &&PathBuf| !settings.note_for.contains(&ending_of(file));
    match files.iter().find(has_none) {
        Some(file) => Err(format!(
            "{}: this kind of file gets no note. Kinds: {}. Add its ending to note_for in \
             lore.yaml, or move it by hand.",
            show_native_path(Paths::Revealed, file),
            settings.note_for.join(", ")
        )),
        None => Ok(()),
    }
}

/// Where a paper goes, and the note about it.
#[derive(Debug)]
pub struct AsFiled {
    pub papers: Vec<Paper>,
    /// The note, by its path and its text.
    pub path: String,
    pub text: String,
    /// What the user should know about it.
    pub notes: Vec<String>,
}

/// Works out the names and the note of a paper with the type `rule`.
pub fn file_as(
    args: &Filing,
    files: &[PathBuf],
    root: &Path,
    settings: &Config,
    rule: &TypeRule,
) -> Result<AsFiled, String> {
    let Some(name) = &args.name else {
        return Err("Give the paper a name with --name.".to_string());
    };
    let value_of = |label: &str| {
        args.wishes.iter().find_map(|(name, wish)| match wish {
            Wish::Set(value) if name == label => Some(value.as_str()),
            _ => None,
        })
    };
    for (label, _) in &args.wishes {
        let way = match &**label {
            "type" => "Give the type with --type.",
            "resource" => "Lore writes the label resource itself.",
            _ if *label == rule.successor.label => "Only lore replace names a successor.",
            _ => continue,
        };
        return Err(format!("{way} Nothing moved."));
    }
    let date = value_of("date");
    let title = value_of("title").map_or_else(|| title_from(name), |title| title.trim().into());
    let wanted = Wanted {
        doc_type: &rule.name,
        title: &title,
        date,
        name: Some(name),
    };
    let named = new::file_name(root, settings, rule, wanted, "the label date=");
    let (file, mut notes) = named.map_err(nothing_moved)?;
    let stem = file.strip_suffix(".md").unwrap_or(&file);
    let path = new::in_folder(rule, &file);
    let mut papers = Vec::new();
    for (n, given) in files.iter().enumerate() {
        let ending = ending_of(given);
        let file = match n {
            0 => format!("{stem}.{ending}"),
            n => format!("{stem}-annex-{n}.{ending}"),
        };
        papers.push(Paper {
            given: given.clone(),
            old: name_of(root, given)?,
            new: new::in_folder(rule, &file),
        });
    }
    for path in papers.iter().map(|paper| &paper.new).chain([&path]) {
        new::is_wanted(settings, path).map_err(nothing_moved)?;
    }
    let (text, _) = new::text(rule, &title, date, false).map_err(nothing_moved)?;
    let is_other = |(label, wish): &&(String, Wish)| {
        !(matches!(wish, Wish::Set(_)) && matches!(&**label, "title" | "date"))
    };
    let mut wishes: Wishes = args.wishes.iter().filter(is_other).cloned().collect();
    let names = papers.iter().map(|paper| {
        let folder = paper.new.rfind('/').map_or(0, |at| at + 1);
        paper.new[folder..].to_string()
    });
    let resource = |wish| ("resource".to_string(), wish);
    wishes.extend(match papers.len() {
        1 => names
            .map(|name| resource(Wish::Set(name)))
            .collect::<Vec<_>>(),
        _ => names.map(|name| resource(Wish::Add(name))).collect(),
    });
    let place = TreePath::from(&*path);
    let changed = change_labels(&place, &text, &wishes, settings)
        .map_err(|fault| nothing_moved(fault.cause))?;
    notes.extend(changed.notes.iter().map(|note| format!("{path}: {note}")));
    notes.extend(missing(&path, &changed.text, rule));
    Ok(AsFiled {
        papers,
        path,
        text: changed.text,
        notes,
    })
}

/// The name as a title: without a day in front and with blanks for hyphens.
fn title_from(name: &str) -> String {
    let name = name.strip_suffix(".md").unwrap_or(name);
    let is_date = |c: char| c.is_ascii_digit() || c == '-';
    let plain = match name.find(|c| !is_date(c)) {
        // `2026-12-` or `2026-12-08-`, and not the number of a house.
        Some(at @ (8 | 11)) if name[..at].ends_with('-') => &name[at..],
        _ => name,
    };
    let words = plain.replace(['-', '_'], " ");
    let mut letters = words.trim().chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => name.to_string(),
    }
}

/// Says which labels a document lacks that its type needs.
fn missing(path: &str, text: &str, rule: &TypeRule) -> Option<String> {
    let labels = labels_of(text);
    let has = |name: &&String| find(&labels, name).is_some_and(holds_value);
    let missing: Vec<&str> = rule
        .required
        .iter()
        .filter(|name| !has(name))
        .map(String::as_str)
        .collect();
    let are = match missing.len() {
        0 => return None,
        1 => "is",
        _ => "are",
    };
    let what = with_article(&rule.name).replacen('a', "A", 1);
    Some(format!(
        "{path}: {} {are} missing. {what} needs: {}.",
        missing.join(", "),
        rule.required.join(", ")
    ))
}

/// Shows what happens and, with `--write`, does it. `changes` are the lines of
/// an old document that change.
pub fn carry(
    args: &Filing,
    plan: &Plan,
    filed: &AsFiled,
    changes: &str,
) -> Result<Outcome, String> {
    if let Some(file) = &args.preview.save {
        let saved = plan.preview.save(file);
        saved.map_err(|stopped| stopped.message())?;
    }
    let mut out = String::new();
    if let Some(before) = plan.done_before() {
        let next = match args.write {
            true => "This call finishes it.",
            false => "Run the same command again to finish.",
        };
        out += &format!("{before} {next}\n");
    }
    if args.write {
        if let Err(stopped) = plan.write() {
            let mut outcome = Outcome::stopped(&stopped);
            if plan.is_over() {
                outcome
                    .stderr
                    .extend(plan.left_over().map(|name| not_removed(name)));
            }
            return Ok(outcome);
        }
        for name in plan.left_over() {
            out += &not_removed(name);
        }
    }
    for line in plan.head(args.write) {
        out += &format!("{line}\n");
    }
    if !args.write && plan.writes_note() {
        let lines = filed.text.lines().skip(1);
        for line in lines.take_while(|line| *line != "---") {
            out += &format!("{}: + {}\n", filed.path, hidden(line));
        }
    }
    out += changes;
    for note in filed.notes.iter().chain(&plan.notes) {
        out += &format!("{note}\n");
    }
    if !args.write {
        out += &args.preview.what_next();
    }
    Ok(Outcome::done(out, 0))
}

/// Files a Markdown document, which has its labels already.
fn put_document(args: &Filing, root: &Path, settings: &Config) -> Result<Outcome, String> {
    let [given] = &args.files[..] else {
        return Err(
            "A Markdown document is put by itself. Nothing moved. Name one file.".to_string(),
        );
    };
    let old = name_of(root, given)?;
    let is_inside = !Path::new(&old).is_absolute();
    let names = args.names(root)?;
    if !args.wishes.is_empty() {
        return Err(
            "A Markdown document keeps its labels. Nothing moved. Put it without labels, and \
             change them with lore set."
                .to_string(),
        );
    }
    // The move that a put began is finished by both calls, also if the old file
    // is gone and only its target holds its labels. A different --name or
    // --type is checked against the document and never finishes another move.
    if is_inside {
        if let Some(record) = Record::read(root)? {
            if let ("move", [from, to]) = (&*record.command, &record.names[..]) {
                if *from == old {
                    let seen = match look_anywhere(root, given) {
                        Ok(seen) => Ok(seen),
                        Err(_) if given.symlink_metadata().is_err() => {
                            look_anywhere(root, &root.join(to))
                        }
                        Err(stopped) => Err(stopped),
                    };
                    if let Ok(seen) = seen {
                        let filed = document_as(args, root, settings, &seen, given, &old)?;
                        if filed.path == *to {
                            return move_document(args, root, settings, to, None);
                        }
                    } else if args.name.is_none() && args.doc_type.is_none() {
                        return move_document(args, root, settings, to, None);
                    }
                }
            }
            return Err(format!(
                "Finish the {} first: {}",
                record.command,
                show_call(&record.call)
            ));
        }
    } else {
        left_by(root, "put", &names)?;
    }
    let filed = match look_anywhere(root, given) {
        Ok(seen) => document_as(args, root, settings, &seen, given, &old)?,
        // Only its copy is there. Its place is in the record.
        Err(stopped) => match left_by(root, "put", &names).ok().flatten() {
            Some(record) if !record.writes.is_empty() => AsFiled {
                papers: vec![Paper {
                    given: given.clone(),
                    old: old.clone(),
                    new: record.writes[0].path.clone(),
                }],
                path: record.writes[0].path.clone(),
                text: String::new(),
                notes: Vec::new(),
            },
            _ => return Err(stopped.message()),
        },
    };
    if is_inside {
        return move_document(args, root, settings, &filed.path, Some(&filed));
    }
    let wish = Filed {
        command: "put",
        names: &names,
        papers: filed.papers.clone(),
        note: None,
        old: None::<Replacement>,
        write: args.write,
    };
    let saved = args.preview.open()?;
    let plan = plan(root, settings, wish, saved.as_ref())?;
    carry(args, &plan, &filed, "")
}

/// Works out where the document `seen` goes by its own labels.
fn document_as(
    args: &Filing,
    root: &Path,
    settings: &Config,
    seen: &Seen,
    given: &Path,
    old: &str,
) -> Result<AsFiled, String> {
    let shown = show_native_path(Paths::Revealed, Path::new(old));
    let refuse = |cause: String| Err(format!("{shown} {cause}"));
    if seen.content.len() as u64 > settings.max_file_bytes {
        let limit = settings.max_file_bytes;
        return refuse(format!(
            "is larger than {limit} bytes. Nothing moved. Raise max_file_bytes in lore.yaml."
        ));
    }
    let Ok(text) = std::str::from_utf8(&seen.content) else {
        return refuse("is not UTF-8. Nothing moved. Save it as UTF-8.".to_string());
    };
    if let Err(refused) = lore_edit::lines::change(text, &[]) {
        let line = refused
            .line
            .map_or(String::new(), |line| format!(":{line}"));
        return Err(format!("{shown}{line}: {} Nothing moved.", refused.message));
    }
    let labels = labels_of(text);
    let value = |name: &str| find(&labels, name).and_then(one_value);
    let Some(doc_type) = value("type") else {
        return refuse(format!(
            "has no type. Nothing moved. Give it one at its top, as type: NAME. {}",
            types_of(settings)
        ));
    };
    if let Some(other) = args.doc_type.as_ref().filter(|other| *other != doc_type) {
        return refuse(format!(
            "has the type {}, and the call says {}. Nothing moved. Leave --type out, or change \
             the label first.",
            hidden(doc_type),
            hidden(other)
        ));
    }
    let rule = new::rule_of(root, settings, doc_type).map_err(nothing_moved)?;
    let own = given.file_name().unwrap_or_default().to_string_lossy();
    let (file, mut notes) = match &args.name {
        None => (own.into_owned(), Vec::new()),
        Some(name) => {
            let wanted = Wanted {
                doc_type,
                title: name,
                date: value("date"),
                name: Some(name),
            };
            new::file_name(root, settings, rule, wanted, "the label date").map_err(nothing_moved)?
        }
    };
    let path = new::in_folder(rule, &file);
    new::is_wanted(settings, &path).map_err(nothing_moved)?;
    notes.extend(missing(&path, text, rule));
    Ok(AsFiled {
        papers: vec![Paper {
            given: given.to_path_buf(),
            old: old.to_string(),
            new: path.clone(),
        }],
        path,
        text: String::new(),
        notes,
    })
}

/// Moves a document of the collection to `new`, with every link to it, as
/// `lore move` does.
fn move_document(
    args: &Filing,
    root: &Path,
    settings: &Config,
    new: &str,
    filed: Option<&AsFiled>,
) -> Result<Outcome, String> {
    let saved = args.preview.open()?;
    let target = root.join(new);
    let wish = relocate::Wish {
        old: &args.files[0],
        new: &target,
        leave_broken: false,
        write: args.write,
    };
    let plan = relocate::plan(root, settings, &wish, saved.as_ref()).map_err(|cause| {
        // Only lore move has this option, and it finishes this run too.
        let old = shell_native_path(&args.files[0]);
        let new = shell_native_path(&target);
        cause.replace(
            "add --leave-broken.",
            &format!("run: lore move {old} {new} --leave-broken --write"),
        )
    })?;
    let mut outcome = carry_out(&plan, &args.preview, args.write)?;
    if let (0 | 1, Some(filed)) = (outcome.code, filed) {
        let notes: String = filed.notes.iter().map(|note| format!("{note}\n")).collect();
        outcome.stdout = notes + &outcome.stdout;
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_13_a_title_comes_from_the_name() {
        for (name, title) in [
            ("car", "Car"),
            ("car-from-2028", "Car from 2028"),
            ("2026-12-08-electricity", "Electricity"),
            ("2026-12-giro_account", "Giro account"),
            ("12-monkeys.md", "12 monkeys"),
            ("öl", "Öl"),
            ("2026", "2026"),
        ] {
            assert_eq!(title_from(name), title, "{name}");
        }
    }

    #[test]
    fn a_wrong_call_is_refused() {
        for (args, message) in [
            (&["--type", "bill"][..], "name at least one file"),
            (&["a.pdf", "--type"], "--type needs a value"),
            (&["a.pdf", "--name="], "--name needs a value"),
            (
                &["a.pdf", "--name", "a", "--name=b"],
                "--name is given twice",
            ),
            (&["a.pdf", "title="], "title needs a value behind the ="),
            (&["a.pdf", "tags-=x"], "tags needs a value behind the ="),
            (&["a.pdf", "ends=1", "ends=2"], "ends is given twice"),
            (&["a.pdf", "--wrte"], "unknown option --wrte"),
        ] {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            match parse(&args, USAGE) {
                Err(error) => assert_eq!(error.message, message, "{args:?}"),
                Ok(_) => panic!("{args:?} was taken"),
            }
        }
    }
}
