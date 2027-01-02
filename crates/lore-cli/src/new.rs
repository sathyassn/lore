//! `lore new`: a new document with its labels.

use std::ffi::OsString;
use std::path::Path;

use lore_core::{Config, CONFIG_FILE};
use lore_edit::guard::refuse_unfinished;
use lore_edit::new::{draft, write, Wanted};
use lore_edit::preview::Preview;

use crate::args::{answer, take_value, Args, ParseError, Parsed, PreviewArgs};
use crate::check::open_collection;
use crate::command::{Command, Outcome};

pub const COMMAND: Option<Command> = Some(Command {
    name: "new",
    usage: || USAGE.to_string(),
    run: |args| answer(parse(args), new),
});

const USAGE: &str = "\
usage: lore new TYPE TITLE [--date YYYY-MM-DD] [--name NAME]
                [--save-preview FILE | --preview FILE] [--write]

Makes a document of a type in lore.yaml, in the folder of that type, with every
label that the type needs. The collection is the nearest one from the current
folder upwards. Without --write it only shows what it would write.

  --date YYYY-MM-DD    the date of the document; needed if its name begins with it
  --name NAME          a name for the file in place of the one from the title
  --save-preview FILE  also save what was read and what would be written, as
                       names and checksums, in a new file
  --preview FILE       stop before the first write if anything differs from the
                       saved preview; the rest of the call stays the same
  --write              make the document

exit status: 0 done or shown, 2 refused";

#[derive(Debug)]
struct NewArgs {
    doc_type: String,
    title: String,
    date: Option<String>,
    name: Option<String>,
    preview: PreviewArgs,
    write: bool,
}

fn parse(args: &[OsString]) -> Result<Parsed<NewArgs>, ParseError> {
    let failed = |message: String| ParseError::with_usage(message, USAGE);
    let as_text = |value: &OsString| {
        let text = value.to_str().map(str::to_string);
        text.ok_or_else(|| failed("an argument is not valid Unicode".to_string()))
    };
    let (mut date, mut name, mut write) = (None, None, false);
    let mut words = Vec::new();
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
            (Some("--date"), _) => {
                let value = take_value("--date", inline, &mut iter).map_err(failed)?;
                date = Some(as_text(&value)?);
            }
            (Some("--name"), _) => {
                let value = take_value("--name", inline, &mut iter).map_err(failed)?;
                name = Some(as_text(&value)?);
            }
            _ if iter.is_option(arg) => {
                let name = flag.map(crate::args::show_arg);
                let name = name.as_deref().unwrap_or("this option");
                return Err(failed(format!("unknown option {name}")));
            }
            _ => words.push(as_text(arg)?),
        }
    }
    preview.check(write).map_err(failed)?;
    let mut words = words.into_iter();
    let (Some(doc_type), Some(title)) = (words.next(), words.next()) else {
        return Err(failed("name a type and a title".to_string()));
    };
    if words.next().is_some() {
        return Err(failed(
            "too many arguments. Put a title of several words in quotes".to_string(),
        ));
    }
    Ok(Parsed::Run(NewArgs {
        doc_type,
        title,
        date,
        name,
        preview,
        write,
    }))
}

/// What is wrong with a document that holds `text`, and what to do next, if no
/// command could read it again.
pub fn too_large(settings: &Config, text: &str) -> Option<(String, &'static str)> {
    let limit = settings.max_file_bytes;
    (text.len() as u64 > limit).then(|| {
        let cause = format!("would be larger than {limit} bytes.");
        (cause, "Raise max_file_bytes in lore.yaml.")
    })
}

fn new(args: NewArgs) -> Result<Outcome, String> {
    if args.write || args.preview.save.is_some() {
        lore_edit::write::check_write_support(
            lore_edit::write::Platform::current(),
            lore_edit::write::WriteKind::NewDocument,
        )
        .map_err(|stopped| stopped.message())?;
    }
    let (root, settings) = open_collection(Path::new("."), None).map_err(|e| e.to_string())?;
    refuse_unfinished(&root)?;
    let saved = args.preview.open()?;
    let mut now = Preview::new("new", &root);
    now.reads(CONFIG_FILE, settings.source());
    if let Some(saved) = &saved {
        saved.check_read(&now)?;
    }
    let wanted = Wanted {
        doc_type: &args.doc_type,
        title: &args.title,
        date: args.date.as_deref(),
        name: args.name.as_deref(),
    };
    let draft = draft(&root, &settings, wanted)?;
    if let Some(cause) = too_large(&settings, &draft.text) {
        let (cause, next) = cause;
        return Err(format!("{} {cause} Nothing written. {next}", draft.path));
    }
    if let Some(folder) = &draft.new_folder {
        now.writes(folder, Some(b""));
    }
    now.writes(&draft.path, Some(draft.text.as_bytes()));
    if let Some(saved) = &saved {
        saved.check(&now)?;
    }
    if let Some(file) = &args.preview.save {
        now.save(file).map_err(|stopped| stopped.message())?;
    }
    let mut out = String::new();
    for note in &draft.notes {
        out += &format!("{note}\n");
    }
    let (made, wrote) = if args.write {
        write(&root, &draft).map_err(|stopped| stopped.message())?;
        ("Made", "Wrote")
    } else {
        ("Would make", "Would write")
    };
    if let Some(folder) = &draft.new_folder {
        out += &format!("{made} the folder {folder}.\n");
    }
    if !draft.sections.is_empty() {
        let s = if draft.sections.len() == 1 { "" } else { "s" };
        out += &format!(
            "{wrote} {} heading{s}: {}.\n",
            draft.sections.len(),
            draft.sections.join(", ")
        );
    }
    let to_fill = if draft.to_fill.is_empty() {
        String::new()
    } else {
        format!("; to fill in: {}", draft.to_fill.join(", "))
    };
    out += &format!(
        "{wrote} {} (type {}{to_fill}).\n",
        draft.path, args.doc_type
    );
    if !args.write {
        out += &args.preview.what_next();
    }
    Ok(Outcome::done(out, 0))
}
