//! `lore due`: what comes due.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use lore_core::due::{due, labels_to_json, labels_to_text, Within};
use lore_core::find::show_text;
use lore_core::{Date, Paths};

use crate::args::{answer, take_value, Args, Format, ParseError, Parsed};
use crate::command::{Command, Outcome};
use crate::find::{asked_paths, open};

pub const COMMAND: Option<Command> = Some(Command {
    name: "due",
    usage: || DUE_USAGE.to_string(),
    run: |args| answer(parse_due_args(Args::new(args)), run_due),
});

const DUE_USAGE: &str = "\
usage: lore due [--within TIME] [--all] [--labels] [--as-of YYYY-MM-DD] [--folder DIR]
                [--format text|json] [--hide-paths]

Lists the dates in the labels that come due, the nearest first. What is overdue
stands at the top.

  --within TIME       how far ahead: 90d, 12w or 3m for days, weeks or months
                      (default: 90d). The last day belongs to it
  --all               also documents that have ended
  --labels            only say which labels count for each type
  --as-of YYYY-MM-DD  the day that counts as today (default: today, UTC)
  --folder DIR        look for the collection from DIR upwards (default: the current folder)
  --format text|json  text (default) or lore-due/v1 JSON
  --hide-paths        print path#<sha256-12> instead of paths. In a title an
                      absolute path is hidden with all that follows it

The settings say for each type which labels count: due_labels names them, and
max_age_days adds last_reviewed with that many days. A type without due_labels
has due, cancel_by and ends, as far as it may carry them.

Left out are documents whose progress is done or dropped, or that no longer
hold. A date that has passed is overdue as long as the matter is open. Two are
not: after cancel_by the chance is gone, and after ends a document has ended,
unless it is a plan that is open or active.

At the end stand the papers that lie in the inbox for more than 7 days.

exit status: 0 everything was read, 2 something could not be read, or the call is wrong";

struct DueArgs {
    within: Within,
    all: bool,
    labels: bool,
    as_of: Option<Date>,
    folder: PathBuf,
    format: Format,
    paths: Paths,
}

fn wrong(message: impl Into<String>) -> ParseError {
    ParseError::with_usage(message, "Run `lore due --help` for the options.")
}

fn parse_due_args(mut iter: Args) -> Result<Parsed<DueArgs>, ParseError> {
    let paths = asked_paths(&iter);
    let show = |text: &OsStr| {
        let raw = text.to_string_lossy();
        match paths {
            Paths::Redacted => show_text(paths, &raw),
            Paths::Revealed => crate::args::show_arg(&raw),
        }
    };
    let mut args = DueArgs {
        within: Within::default(),
        all: false,
        labels: false,
        as_of: None,
        folder: PathBuf::from("."),
        format: Format::Text,
        paths,
    };
    while let Some(arg) = iter.next() {
        let shown = show(arg);
        let (flag, inline) = iter.split_flag(arg);
        let mut value = |name: &str| -> Result<OsString, ParseError> {
            take_value(name, inline, &mut iter).map_err(wrong)
        };
        match flag {
            Some("-h" | "--help") => return Ok(Parsed::Help(DUE_USAGE.to_string())),
            Some("--within") => {
                let text = value("--within")?;
                args.within = text.to_str().and_then(Within::parse).ok_or_else(|| {
                    let text = show(&text);
                    wrong(format!("--within \"{text}\": write 90d, 12w or 3m."))
                })?;
            }
            Some("--all") if inline.is_none() => args.all = true,
            Some("--labels") if inline.is_none() => args.labels = true,
            Some("--as-of") => {
                let text = value("--as-of")?;
                let day = text.to_str().and_then(Date::parse_iso).ok_or_else(|| {
                    let text = show(&text);
                    wrong(format!(
                        "--as-of \"{text}\" is not a date. Write a real day as YYYY-MM-DD."
                    ))
                })?;
                args.as_of = Some(day);
            }
            Some("--folder") => args.folder = value("--folder")?.into(),
            Some("--format") => {
                let text = value("--format")?;
                args.format = match text.to_str() {
                    Some("text") => Format::Text,
                    Some("json") => Format::Json,
                    _ => {
                        let text = show(&text);
                        return Err(wrong(format!("--format `{text}` is not text or json")));
                    }
                };
            }
            // Looked for at the start.
            Some("--hide-paths") if inline.is_none() => {}
            _ if shown.starts_with('-') => {
                return Err(wrong(format!("unknown option `{shown}`")));
            }
            _ => {
                return Err(wrong(format!(
                    "`{shown}` is not an option. Name a folder with --folder."
                )));
            }
        }
    }
    Ok(Parsed::Run(args))
}

fn run_due(args: DueArgs) -> Result<Outcome, String> {
    let (root, settings, collection) = open(&args.folder, args.paths)?;
    if args.labels {
        let unread = &collection.unread;
        let output = match args.format {
            Format::Text => labels_to_text(&settings, unread, args.paths),
            Format::Json => labels_to_json(&settings, unread, args.paths),
        };
        let code = if unread.is_empty() { 0 } else { 2 };
        return Ok(Outcome::done(output, code).with_unfinished(&root, args.paths));
    }
    let as_of = args.as_of.unwrap_or_else(Date::today_utc);
    let answer = due(
        &collection,
        &settings,
        args.within,
        as_of,
        args.all,
        args.paths,
    )?;
    let output = match args.format {
        Format::Text => answer.to_text(),
        Format::Json => answer.to_json(),
    };
    let code = if answer.is_complete() { 0 } else { 2 };
    Ok(Outcome::done(output, code).with_unfinished(&root, args.paths))
}
