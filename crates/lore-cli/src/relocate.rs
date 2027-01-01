//! `lore move`: moves or renames a document and corrects its links. The file
//! has another name because `move` is a reserved word in Rust.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use lore_core::{Config, InputError};
use lore_edit::relocate::{plan, Plan, Wish};

use crate::args::{answer, Args, ParseError, Parsed, PreviewArgs};
use crate::check::open_collection;
use crate::command::{Command, Outcome};

pub const COMMAND: Option<Command> = Some(Command {
    name: "move",
    usage: || USAGE.to_string(),
    run: |args| answer(parse(args), run),
});

const USAGE: &str = "\
usage: lore move OLD NEW [--leave-broken]
                 [--save-preview FILE | --preview FILE] [--write]

Moves or renames one document. NEW is its whole new name, with the folder.
Files that its label resource names go along if they lie in its folder; one with
the name of the document gets the new name. Every link to these files, and out of
the document, is corrected in all Markdown files of the collection.
Without --write it only shows the lines that would change.

The new folder must be one of the type, one under matters, or the inbox, or lie
one level below such a one.

  --leave-broken       move even if links break that Lore may not change: those in
                       excluded files, outside the collection, and addresses of a
                       website; the exit status is then 1
  --save-preview FILE  also save what was read and what would be written, as
                       names and checksums, in a new file
  --preview FILE       stop before the first write if anything differs from the
                       saved preview; the rest of the call stays the same
  --write              make the move

If the run stops in the middle, the same call finishes it. A saved preview is not
compared then, because the files are no longer those that it names. If a link that
Lore may not change came in since the stop and would break, the run asks for
--leave-broken again.

A text that another program saves in a document meanwhile is kept: the run stops,
or keeps both and names them. The disk must be able to exchange two files in one
step.

exit status: 0 done or shown, 1 done or shown and links are broken, 2 refused or
not finished";

#[derive(Debug)]
struct MoveArgs {
    old: PathBuf,
    new: PathBuf,
    leave_broken: bool,
    preview: PreviewArgs,
    write: bool,
}

fn parse(args: &[OsString]) -> Result<Parsed<MoveArgs>, ParseError> {
    let failed = |message: String| ParseError::with_usage(message, USAGE);
    let (mut leave_broken, mut write) = (false, false);
    let mut preview = PreviewArgs::default();
    let mut names = Vec::new();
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
            (Some("--leave-broken"), None) => leave_broken = true,
            _ if iter.is_option(arg) => {
                let name = flag.map(crate::args::show_arg);
                let name = name.as_deref().unwrap_or("this option");
                return Err(failed(format!("unknown option {name}")));
            }
            _ => names.push(PathBuf::from(arg)),
        }
    }
    preview.check(write).map_err(failed)?;
    let mut names = names
        .into_iter()
        .filter(|name| !name.as_os_str().is_empty());
    let (Some(old), Some(new)) = (names.next(), names.next()) else {
        return Err(failed(
            "name the document and its new name, as OLD NEW".to_string(),
        ));
    };
    if names.next().is_some() {
        return Err(failed(
            "move takes one document and its new name. Put a name with a blank in quotes"
                .to_string(),
        ));
    }
    Ok(Parsed::Run(MoveArgs {
        old,
        new,
        leave_broken,
        preview,
        write,
    }))
}

/// The collection that the document lies in. After a stop it may be gone, so
/// its folder counts, or the nearest one above that is there. A document that
/// lies in none is looked for from the new name.
fn collection(args: &MoveArgs) -> Result<(PathBuf, Config), InputError> {
    let folder = |path: &Path| {
        let whole = std::path::absolute(path).unwrap_or(path.to_path_buf());
        let mut above = whole.ancestors().skip(usize::from(!path.is_dir()));
        let found = above.find(|folder| folder.is_dir());
        found.unwrap_or(Path::new(".")).to_path_buf()
    };
    open_collection(&folder(&args.old), None)
        .or_else(|error| open_collection(&folder(&args.new), None).map_err(|_| error))
}

fn run(args: MoveArgs) -> Result<Outcome, String> {
    if args.write || args.preview.save.is_some() {
        lore_edit::write::check_write_support(
            lore_edit::write::Platform::current(),
            lore_edit::write::WriteKind::MoveOrRemove,
        )
        .map_err(|stopped| stopped.message())?;
    }
    let (root, settings) = collection(&args).map_err(|e| e.to_string())?;
    let saved = args.preview.open()?;
    let wish = Wish {
        old: &args.old,
        new: &args.new,
        leave_broken: args.leave_broken,
        write: args.write,
    };
    let plan = plan(&root, &settings, &wish, saved.as_ref())?;
    carry_out(&plan, &args.preview, args.write)
}

/// The line about a file that could be one of Lore's own.
pub(crate) fn not_removed(name: &str) -> String {
    let shown = lore_core::privacy::show_native_path(lore_core::Paths::Revealed, Path::new(name));
    format!(
        "Not removed: {shown}. It has the name of a file that Lore makes for a moment, but \
         nothing shows that Lore made it. Look at it.\n"
    )
}

/// Shows a move and, with `write`, makes it.
pub(crate) fn carry_out(
    plan: &Plan,
    preview: &PreviewArgs,
    write: bool,
) -> Result<Outcome, String> {
    if let Some(file) = &preview.save {
        let saved = plan.preview.save(file);
        saved.map_err(|stopped| stopped.message())?;
    }
    let mut out = String::new();
    if !write {
        out += &format!("{}\n", plan.head(false));
    }
    for line in plan.lines.iter().chain(&plan.notes) {
        out += &format!("{line}\n");
    }
    if write {
        if let Err(stopped) = plan.write() {
            return Ok(Outcome::stopped(&stopped));
        }
        for name in plan.left_over() {
            out += &not_removed(name);
        }
        out += &format!("{}\n", plan.head(true));
    }
    let code = u8::from(!plan.broken.is_empty());
    if code == 1 {
        let (count, are) = match plan.broken.len() {
            1 => ("1 link".to_string(), "is"),
            n => (format!("{n} links"), "are"),
        };
        let are = if write { are } else { "would be" };
        out += &format!("{count} {are} broken now: {}.\n", plan.broken.join(", "));
    }
    if !write {
        out += &preview.what_next();
    }
    Ok(Outcome::done(out, code))
}
