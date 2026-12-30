//! `lore init`: settings and rules into a folder.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use lore_core::config::OLD_CONFIG_FILE;
use lore_core::folder::cause;
use lore_core::privacy::show_native_path;
use lore_core::unfinished::{breaks_a_line, call_of_init, show_call};
use lore_core::{Config, Paths, CONFIG_FILE};
use lore_edit::init::{
    self, folder_has_hidden, hook, hook_line_shown, is_codeflow, Content, Hook, Part, Set,
    SKILL_FILES,
};
use lore_edit::record::Record;

use crate::args::{answer, take_value, Args, ParseError, Parsed, PreviewArgs};
use crate::command::{Command, Outcome};

pub const COMMAND: Option<Command> = Some(Command {
    name: "init",
    usage: || USAGE.to_string(),
    run: |args| answer(parse(args), run),
});

const USAGE: &str = "\
usage: lore init [FOLDER] --set NAME [--save-preview FILE | --preview FILE]
                 [--write]
       lore init [FOLDER] --moved [--set NAME] [--save-preview FILE | --preview FILE]
                 [--write]

Makes a folder (default: the current one) a collection. It writes lore.yaml from
a ready set, the folders of its types, one line for AGENTS.md and a skill for
Claude and Codex. Whatever is there already stays. Without --write it only shows
what it would write.

  --set NAME           technical-project, personal-project, personal-affairs, or
                       codeflow for a project that CodeFlow manages
  --moved              finish an init that stopped before this folder was moved
                       here as a whole
  --save-preview FILE  also save what was read and what would be written, as
                       names and checksums, in a new file
  --preview FILE       stop before the first write if anything differs from the
                       saved preview; the rest of the call stays the same
  --write              make the collection

exit status: 0 done, shown or nothing to do, 2 refused or not finished";

#[derive(Debug)]
struct InitArgs {
    folder: PathBuf,
    set: Option<String>,
    moved: bool,
    preview: PreviewArgs,
    write: bool,
}

fn parse(args: &[OsString]) -> Result<Parsed<InitArgs>, ParseError> {
    let failed = |message: String| ParseError::with_usage(message, USAGE);
    let (mut folder, mut set, mut moved, mut write) = (None, None, false, false);
    let mut preview = PreviewArgs::default();
    let mut iter = Args::new(args);
    while let Some(arg) = iter.next() {
        let (flag, inline) = iter.split_flag(arg);
        let taken = preview.take(flag, inline, &mut iter);
        if taken.map_err(failed)? {
            continue;
        }
        match (flag, inline) {
            (Some("-h" | "--help"), None) => return Ok(Parsed::Help(USAGE.to_string())),
            (Some("--write"), None) => write = true,
            (Some("--moved"), None) => moved = true,
            (Some("--set"), _) => {
                let value = take_value("--set", inline, &mut iter).map_err(failed)?;
                set = Some(value.to_string_lossy().into_owned());
            }
            _ if iter.is_option(arg) => {
                let name = flag.map(crate::args::show_arg);
                let name = name.as_deref().unwrap_or("this option");
                return Err(failed(format!("unknown option {name}")));
            }
            _ if folder.is_some() => return Err(failed("name one folder".to_string())),
            _ => folder = Some(PathBuf::from(arg)),
        }
    }
    preview.check(write).map_err(failed)?;
    Ok(Parsed::Run(InitArgs {
        folder: folder.unwrap_or_else(|| PathBuf::from(".")),
        set,
        moved,
        preview,
        write,
    }))
}

fn run(args: InitArgs) -> Result<Outcome, String> {
    if args.write || args.preview.save.is_some() {
        lore_edit::write::check_write_support(
            lore_edit::write::Platform::current(),
            lore_edit::write::WriteKind::EditExisting,
        )
        .map_err(|stopped| stopped.message())?;
    }
    let given = show_native_path(Paths::Revealed, &args.folder);
    let root = args
        .folder
        .canonicalize()
        .map_err(|e| format!("cannot open {given}: {}", cause(e.kind())))?;
    if !root.is_dir() {
        return Err(format!(
            "{given} is not a folder. Pass a folder path to lore init."
        ));
    }
    // The path becomes a part of AGENTS.md and of the printed commands.
    let what = match (root.to_str(), args.folder.to_str()) {
        (Some(real), Some(given)) if real.chars().chain(given.chars()).any(breaks_a_line) => {
            Some("holds a line break or another control sign")
        }
        (Some(_), Some(_)) => None,
        _ => Some("is not UTF-8"),
    };
    if let Some(what) = what {
        return Err(format!(
            "The path of this folder {what}. Nothing written. Rename the folder, then run again."
        ));
    }
    let mut out = String::new();
    if leads_through_a_link(&args.folder) {
        out += &format!(
            "{given} leads through a symbolic link to {}.\n",
            show_native_path(Paths::Revealed, &root)
        );
    }
    let shown = shown_folder(&root);
    let holds = |name: &str| root.join(name).symlink_metadata().is_ok();
    // The record of a stopped run comes before every other refusal.
    let stopped = if args.moved {
        Record::read_moved(&root)?
    } else {
        Record::read(&root)?
    };
    let set = match &stopped {
        Some(record) => set_of(record, args.set.as_deref())?,
        None if args.moved => {
            return Err("No init stopped in this folder. Leave out --moved.".to_string());
        }
        None if holds(CONFIG_FILE) && holds(OLD_CONFIG_FILE) => {
            return Err(format!(
                "Two settings files: {CONFIG_FILE} and {OLD_CONFIG_FILE}. Lore reads \
                 {CONFIG_FILE}. Remove {OLD_CONFIG_FILE}."
            ));
        }
        None if holds(CONFIG_FILE) => {
            // It is one only if the other commands can read its settings.
            Config::load_from_collection(&root).map_err(|e| e.to_string())?;
            out += &format!("{shown} is already a collection. Nothing to do.\n");
            return Ok(Outcome::done(out, 0));
        }
        None => {
            refuse_inside(&root)?;
            named_set(args.set.as_deref())?
        }
    };
    if fs::metadata(&root).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(format!(
            "{shown} is read-only. Nothing written. Make it writable, then run lore init again."
        ));
    }
    let is_finishing = stopped.is_some();
    let saved = args.preview.open()?;
    let setup = init::plan(&root, set, stopped)?;
    let now = setup.preview();
    if let Some(saved) = &saved {
        saved.check(&now).map_err(|stale| match &setup.stopped {
            None => stale,
            // A preview from before the stop cannot fit any more.
            Some(record) => format!(
                "This preview does not fit the rest of the unfinished init. Nothing written. \
                 Finish the init first, without --preview: {}",
                show_call(&record.call)
            ),
        })?;
    }
    if let Some(file) = &args.preview.save {
        now.save(file).map_err(|stopped| stopped.message())?;
    }

    if is_codeflow(&root) {
        out += "CodeFlow project: rules and hooks come from CodeFlow.\n";
    }
    if holds(OLD_CONFIG_FILE) {
        out += &format!("{OLD_CONFIG_FILE} is not read any more.\n");
    }
    let hide_agents = folder_has_hidden(&root);
    for part in &setup.parts {
        out += &match (&part.kept, &part.content) {
            (Some(kept), _) => format!("{kept}\n"),
            (None, Content::Line(_)) if part.is_agents() && hide_agents => {
                format!(
                    "{}: + (1 line for this collection; path hidden because it holds a private \
                     name)\n",
                    part.path
                )
            }
            (None, Content::Line(line)) => format!("{}: + {line}\n", part.path),
            (None, _) => format!("{} (new)\n", part.path),
        };
    }
    for note in &setup.notes {
        out += &format!("{note}\n");
    }
    let mut what = summary(setup.missing(), set);
    if what.is_empty() {
        what = "nothing".to_string();
    }
    if args.write {
        setup
            .write(&call_of_init(&root, set.name))
            .map_err(|stopped| {
                let left = match stopped.left.len() {
                    0 => String::new(),
                    _ => format!("\nNot written: {}", stopped.left.join(", ")),
                };
                format!("{}{left}", stopped.message())
            })?;
        if is_finishing {
            out += "Finished the setup that stopped earlier. ";
        }
        out += &format!("Wrote {what}.\n");
    } else if is_finishing {
        out += &format!("Initialization incomplete. Missing: {what}. Run again with --write.\n");
    } else {
        let only = if is_codeflow(&root) { " only" } else { "" };
        out += &format!("Would write {what}{only}.\n");
    }
    if set.name == "codeflow" {
        out += "With the set codeflow, broken links and label faults are listed, not stopped \
                (enforce: list); add enforce: block to lore.yaml to stop on them.\n";
    }
    out += &what_to_do_next(&root, holds(OLD_CONFIG_FILE));
    if !args.write && (!is_finishing || args.preview.save.is_some()) {
        out += &args.preview.what_next();
    }
    Ok(Outcome::done(out, 0))
}

/// The last folder name of `root`, masked by the same helper as every other
/// command (so `/home/<user>` or a private folder name prints `[hidden]/`).
fn shown_folder(root: &Path) -> String {
    let masked = show_native_path(Paths::Revealed, root);
    match root.file_name() {
        Some(_) => {
            let last = masked
                .rsplit(['/', '\\'])
                .find(|part| !part.is_empty())
                .unwrap_or(&masked);
            format!("{last}/")
        }
        None => masked,
    }
}

/// Whether any part of the path is a symbolic link. The person named it, so it
/// is followed, but where it leads is said.
fn leads_through_a_link(path: &Path) -> bool {
    let is_link = |part: &Path| part.symlink_metadata().is_ok_and(|m| m.is_symlink());
    path.ancestors().any(is_link)
}

/// The set that a stopped run began with. A call for another one is refused.
fn set_of(record: &Record, named: Option<&str>) -> Result<&'static Set, String> {
    let begun = record.names.first().map(String::as_str);
    let is_same = record.command == "init" && (named.is_none() || named == begun);
    let set = begun.and_then(init::set).filter(|_| is_same);
    set.ok_or_else(|| {
        format!(
            "Finish the {} first: {}",
            record.command,
            show_call(&record.call)
        )
    })
}

fn named_set(name: Option<&str>) -> Result<&'static Set, String> {
    let sets = init::SETS.map(|set| set.name).join(", ");
    match name {
        None => Err(format!("No set is named. Add --set NAME. Sets: {sets}.")),
        Some(name) => init::set(name).ok_or_else(|| {
            let shown = crate::args::show_arg(name);
            format!("Set \"{shown}\" is unknown. Sets: {sets}. Run again with --set NAME.")
        }),
    }
}

/// One collection has one `lore.yaml`, so none begins inside another. As in
/// the search for a collection, nothing above the home folder counts. Old
/// settings on the way up do not end this search.
fn refuse_inside(root: &Path) -> Result<(), String> {
    let home = std::env::home_dir().and_then(|home| home.canonicalize().ok());
    for folder in root.ancestors() {
        if folder != root && folder.join(CONFIG_FILE).is_file() {
            let top = folder.parent().unwrap_or(folder);
            let masked_root = show_native_path(Paths::Revealed, root);
            let masked_folder = show_native_path(Paths::Revealed, folder);
            let masked_top = show_native_path(Paths::Revealed, top);
            let prefix = if masked_top.ends_with('/') {
                masked_top
            } else {
                format!("{masked_top}/")
            };
            let inside = masked_root.strip_prefix(&prefix).unwrap_or(&masked_root);
            let other = masked_folder
                .strip_prefix(&prefix)
                .unwrap_or(&masked_folder);
            return Err(format!(
                "{inside} lies inside the collection {other}/. Nothing written. Run lore init in \
                 a folder outside {other}/."
            ));
        }
        if home.as_deref() == Some(folder) {
            break;
        }
    }
    Ok(())
}

/// The parts in a few words: `lore.yaml (set x), 9 folders, 1 line in AGENTS.md`.
fn summary<'a>(parts: impl Iterator<Item = &'a Part>, set: &Set) -> String {
    let mut found: Vec<String> = Vec::new();
    let mut folders = 0;
    let mut lines = Vec::new();
    let mut has_skill = false;
    for part in parts {
        match &part.content {
            Content::Folder => folders += 1,
            Content::Line(_) => {
                let file = part.path.trim_start_matches("../");
                lines.push(format!("1 line in {file}"));
            }
            Content::File(_) if SKILL_FILES.contains(&&*part.path) => has_skill = true,
            Content::File(_) => found.push(format!("{} (set {})", part.path, set.name)),
        }
    }
    if folders > 0 {
        let s = if folders == 1 { "" } else { "s" };
        found.push(format!("{folders} folder{s}"));
    }
    found.extend(lines);
    if has_skill {
        found.push("the skill".to_string());
    }
    found.join(", ")
}

/// Why the line for the hook stops a commit before Lore reads anything.
const STAGED: &str = "Lore reads the files as they lie in the folder, so the line stops a \
                      commit in which a staged file is not as it lies there.\n";

/// What Lore leaves to the user: the old settings and the Git hook.
fn what_to_do_next(root: &Path, has_old: bool) -> String {
    let mut out = String::new();
    if has_old {
        out += &format!("Move the settings over by hand, then remove {OLD_CONFIG_FILE}.\n");
    }
    if is_codeflow(root) {
        return out;
    }
    let line = hook_line_shown(root);
    out += &match hook(root) {
        Hook::NoGit => "No Git here: nothing can block. The daily list comes from lore check and \
                        lore due.\n"
            .to_string(),
        Hook::CallsLore => "pre-commit calls lore check already.\n".to_string(),
        Hook::NotRunnable(file) => format!(
            "{file} calls lore check, but Git does not run it: it is not executable. Make it \
             executable, such as with chmod +x.\n"
        ),
        Hook::Other => match line {
            Some(line) => {
                format!("pre-commit belongs to another tool. Add this line to it: {line}\n{STAGED}")
            }
            None => format!(
                "pre-commit belongs to another tool. The collection path holds a private name, so \
                 no line to copy is printed here; add the lore check call by hand.\n{STAGED}"
            ),
        },
        Hook::Missing(file) => match line {
            Some(line) if !file.contains("[hidden]") => format!(
                "No Git hook checks a commit yet. If you want one, make {file} executable with \
                 these two lines:\n#!/bin/sh\n{line}\n{STAGED}"
            ),
            _ => format!(
                "No Git hook checks a commit yet. A hook path holds a private name, so no line to \
                 copy is printed here; configure {file} by hand.\n{STAGED}"
            ),
        },
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g20_the_finishing_call_names_its_folder() {
        for (root, shown) in [("/a/docs", "/a/docs"), ("/a/my docs", "'/a/my docs'")] {
            assert_eq!(
                call_of_init(Path::new(root), "personal-affairs"),
                format!("lore init {shown} --set personal-affairs --write")
            );
        }
    }

    #[test]
    fn g35_shown_folder_masks_home_and_private_names() {
        assert_eq!(shown_folder(Path::new("/home/homeowner42")), "[hidden]/");
        assert_eq!(shown_folder(Path::new("/Users/homeowner42")), "[hidden]/");
        assert_eq!(shown_folder(Path::new("/tmp/jo@corp.test")), "[hidden]/");
        assert_eq!(shown_folder(Path::new("/tmp/notes")), "notes/");
    }
}
