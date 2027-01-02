//! `lore find`: questions by label and by words.

use std::fs;
use std::path::{Path, PathBuf};

use lore_core::config::Config;
use lore_core::documents::{read, Collection};
use lore_core::find::{find, show_text, Condition, Query, DEFAULT_LIMIT};
use lore_core::report::redact;
use lore_core::{Date, Paths};

use crate::args::{answer, take_value, Args, Format, ParseError, Parsed};
use crate::check::open_shown;
use crate::command::{Command, Outcome};

pub const COMMAND: Option<Command> = Some(Command {
    name: "find",
    usage: || FIND_USAGE.to_string(),
    run: |args| answer(parse_find_args(Args::new(args)), run_find),
});

const FIND_USAGE: &str = "\
usage: lore find [WORDS...] [--type TYPE]... [--where 'LABEL=WORD' [--or-missing]]... [--missing LABEL]...
                 [--LABEL-before DAY] [--LABEL-after DAY]
                 [--all] [--limit N] [--as-of YYYY-MM-DD] [--folder DIR] [--format text|json] [--hide-paths]

Finds documents of a collection by their labels, by words, or by both.
The first line says how many match; the last lines say what is not in the
answer.

  --type TYPE         only documents of this type; given several times, one of them
  --where 'LABEL=WORD'
                      only documents whose label holds this; given several times,
                      all of them. Dates and numbers also take <, <=, > and >=.
                      For a list, = means that the list contains the word.
                      Keep the quotes: the shell takes < and > for itself.
                      'about.progress=done' asks the document that about names
  --or-missing        after a --where: also documents without this label
  --missing LABEL     only documents without this label
  --ends-before DAY   short for --where 'ends<DAY'; --ends-after DAY for 'ends>DAY'.
                      Every label with a date has both, such as --cancel-by-before
  --all               also documents that are replaced or have ended
  --limit N           show at most N documents (default: 20)
  --as-of YYYY-MM-DD  the day that counts as today (default: today, UTC)
  --folder DIR        look for the collection from DIR upwards (default: the current folder)
  --format text|json  text (default) or lore-find/v1 JSON
  --hide-paths        print path#<sha256-12> instead of paths. In a value or a
                      line of text an absolute path is hidden with all that
                      follows it; a relative one in a line of text stays

Words are searched in titles, tags, headings, text and the names of the files
that a note describes. The text inside a PDF or another file is not searched.
Capitals do not count, and ae, oe, ue and ss also find umlauts and sharp s.

The answer shows text of the documents, private values too.

A document that has ended is left out only when the question asks for ends
before a day after today. A plan that is open or active never counts as ended.

exit status: 0 everything was read, 2 something could not be read or compared, or the question is wrong";

struct FindArgs {
    query: Query,
    as_of: Option<Date>,
    folder: PathBuf,
    format: Format,
    paths: Paths,
}

fn wrong(message: impl Into<String>) -> ParseError {
    ParseError::with_usage(message, "Run `lore find --help` for the options.")
}

/// Whether the call asks to hide paths. The option counts wherever it stands,
/// also where another option takes it for its value, so that no message about a
/// wrong call shows a path.
pub fn asked_paths(args: &Args) -> Paths {
    if args.clone().any(|arg| arg == "--hide-paths") {
        Paths::Redacted
    } else {
        Paths::Revealed
    }
}

fn parse_find_args(mut iter: Args) -> Result<Parsed<FindArgs>, ParseError> {
    let paths = asked_paths(&iter);
    let show = |text: &str| match paths {
        Paths::Redacted => show_text(paths, text),
        Paths::Revealed => crate::args::show_arg(text),
    };
    // The value of the option `name`, which must be text.
    let text_value = |name: &str, inline: Option<&[u8]>, iter: &mut Args| {
        let name = show(name);
        take_value(&name, inline, iter)
            .map_err(wrong)?
            .into_string()
            .map_err(|raw| {
                let raw = show(&raw.to_string_lossy());
                wrong(format!("{name} `{raw}` is not text"))
            })
    };
    let mut words: Vec<String> = Vec::new();
    let mut query = Query {
        words: String::new(),
        types: Vec::new(),
        conditions: Vec::new(),
        missing: Vec::new(),
        all: false,
        limit: DEFAULT_LIMIT,
    };
    let mut as_of = None;
    let mut folder = PathBuf::from(".");
    let mut format = Format::Text;
    let mut only_words = false;
    // Whether the option read last was a condition.
    let mut after_condition = false;
    while let Some(arg) = iter.next() {
        let shown = show(&arg.to_string_lossy());
        if only_words || !iter.is_option(arg) {
            let word = arg
                .to_str()
                .ok_or_else(|| wrong(format!("`{shown}` is not text")))?;
            words.push(word.to_string());
            after_condition = false;
            continue;
        }
        let (flag, inline) = iter.split_flag(arg);
        let follows_condition = std::mem::take(&mut after_condition);
        match flag {
            Some("-h" | "--help") => return Ok(Parsed::Help(FIND_USAGE.to_string())),
            Some("--") if inline.is_none() => only_words = true,
            Some("--type") => query.types.push(text_value("--type", inline, &mut iter)?),
            Some("--where") => {
                let text = text_value("--where", inline, &mut iter)?;
                query
                    .conditions
                    .push(Condition::parse(&text, paths).map_err(wrong)?);
                after_condition = true;
            }
            Some("--or-missing") if inline.is_none() => {
                match query.conditions.last_mut().filter(|_| follows_condition) {
                    Some(condition) => condition.or_missing = true,
                    None => return Err(wrong("--or-missing stands right after a --where")),
                }
            }
            Some("--missing") => query
                .missing
                .push(text_value("--missing", inline, &mut iter)?),
            Some("--all") if inline.is_none() => query.all = true,
            Some("--limit") => {
                let text = text_value("--limit", inline, &mut iter)?;
                query.limit = text.parse().ok().filter(|&n| n > 0).ok_or_else(|| {
                    let text = show(&text);
                    wrong(format!("--limit `{text}` is not a whole number above 0"))
                })?;
            }
            Some("--as-of") => {
                let text = text_value("--as-of", inline, &mut iter)?;
                as_of = Some(Date::parse_iso(&text).ok_or_else(|| {
                    let text = show(&text);
                    wrong(format!(
                        "--as-of \"{text}\" is not a date. Write a real day as YYYY-MM-DD."
                    ))
                })?);
            }
            Some("--folder") => {
                folder = take_value("--folder", inline, &mut iter)
                    .map_err(wrong)?
                    .into();
            }
            Some("--format") => {
                format = match text_value("--format", inline, &mut iter)?.as_str() {
                    "text" => Format::Text,
                    "json" => Format::Json,
                    other => {
                        let other = show(other);
                        return Err(wrong(format!("--format `{other}` is not text or json")));
                    }
                };
            }
            // Looked for at the start.
            Some("--hide-paths") if inline.is_none() => {}
            Some(option) if Condition::short_form(option).is_some() => {
                let value = text_value(option, inline, &mut iter)?;
                query.conditions.extend(Condition::short(option, &value));
                after_condition = true;
            }
            _ => return Err(wrong(format!("unknown option `{shown}`"))),
        }
    }
    query.words = words.join(" ");
    Ok(Parsed::Run(FindArgs {
        query,
        as_of,
        folder,
        format,
        paths,
    }))
}

fn run_find(args: FindArgs) -> Result<Outcome, String> {
    let FindArgs {
        query,
        as_of,
        folder,
        format,
        paths,
    } = args;
    let (root, settings, collection) = open(&folder, paths)?;
    let as_of = as_of.unwrap_or_else(Date::today_utc);
    let answer = find(&collection, &settings, &query, as_of, paths)?;
    let output = match format {
        Format::Text => answer.to_text(),
        Format::Json => answer.to_json(),
    };
    let code = if answer.is_complete() { 0 } else { 2 };
    Ok(Outcome::done(output, code).with_unfinished(&root, paths))
}

/// The collection that holds `folder`: its own folder, its settings and its
/// documents.
pub fn open(folder: &Path, paths: Paths) -> Result<(PathBuf, Config, Collection), String> {
    let (root, settings) = open_shown(folder, None, paths)?;
    let hide = |message: String| match paths {
        Paths::Revealed => message,
        Paths::Redacted => hide_folders(folder, message),
    };
    let collection = read(&root, &settings).map_err(|e| hide(e.to_string()))?;
    Ok((root, settings, collection))
}

/// Hides `folder` and every folder above it where `message` names them.
fn hide_folders(folder: &Path, mut message: String) -> String {
    let full = fs::canonicalize(folder).unwrap_or_default();
    for path in full.ancestors().chain([folder]) {
        let shown = path.display().to_string();
        if !matches!(shown.as_str(), "" | "/" | ".") {
            let redacted = redact(&shown);
            let masked = lore_core::privacy::show_native_path(Paths::Revealed, path);
            if !matches!(masked.as_str(), "" | "/" | "." | "~") {
                message = message.replace(&masked, &redacted);
            }
            message = message.replace(&shown, &redacted);
        }
    }
    message
}
