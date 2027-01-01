//! `lore check`: labels, links, dates and style of a collection.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use lore_core::documents::{find_collection, find_collection_shown};
use lore_core::folder::cause;
use lore_core::links::keep_named;
use lore_core::privacy::{show_native_path, show_value};
use lore_core::{check, load_config, load_config_as, Config, Date, InputError, Paths, Report};

use crate::args::{answer, take_value, Args, Format, ParseError, Parsed};
use crate::command::{Command, Outcome};
use crate::fix::{self, FixArgs};
use crate::privacy::{asked_paths, unknown_option};

pub const COMMAND: Option<Command> = Some(Command {
    name: "check",
    usage: || CHECK_USAGE.to_string(),
    run: |args| answer(parse_check_args(Args::new(args)), run_check),
});

const CHECK_USAGE: &str = "\
usage: lore check [PATH] [--style] [--as-of YYYY-MM-DD] [--format text|json] [--config FILE] [--hide-paths]
       lore check --changed FILE... [--style] [--as-of YYYY-MM-DD] [--format text|json] [--config FILE] [--hide-paths]
       lore check [PATH | --changed FILE...] --fix [--accept FILE:LINE=TARGET]... [--as-of YYYY-MM-DD] [--config FILE] [--save-preview FILE | --preview FILE] [--write]

Checks the labels, links, dates, private data and optional style of a collection
or one document. The collection is the nearest folder upwards from PATH (default:
the current folder) that holds lore.yaml.

  --changed FILE...   check only these files, and each document with a link that a deleted one broke.
                      Lore reads the files as they lie in the folder, not as they are staged in Git;
                      the hook line of lore init stops when the two differ.
                      After a symbolic link to a folder, .. goes up from the target of the link;
                      --changed goes by the text of the path there and can miss a link that a
                      deleted file broke.
  --style             list what is wrong with the style, also if lore.yaml does not ask for it: a first
                      heading that is not the title, a second heading of level 1, a level left out, a
                      heading with nothing below it, a code block without a language, a section that
                      the type needs and that is missing. In lore.yaml, checks: {style: list} asks for
                      it in every run, and with {style: stop} each of these is a fault.
  --as-of YYYY-MM-DD  the day that review dates are compared with (default: today, UTC)
  --format text|json  one line for each fault and hint (default), or the lore-report/v2 JSON report
  --config FILE       use these settings, and take PATH itself as the collection
  --hide-paths        print path#<sha256-12> instead of file names and link targets
  --fix               for each link that leads nowhere, show the files with the name in it that
                      also hold its heading, if any. Such a file may still be another document of
                      the same name. Nothing is changed. Everything else that stops the check has
                      its line too. The exit status is that of the check, without the links that
                      --accept repairs or would repair.
  --accept FILE:LINE=TARGET
                      with --fix: lead the broken link at this place to this file (repeatable).
                      Lore shows the value to copy, and none if several files fit.
  --save-preview FILE with --fix: also save what was read and what would be written, as names and
                      checksums, in a new file
  --preview FILE      with --fix: stop before the first write if anything differs from it
  --write             with --fix: change the accepted links, and no others

Each line begins with stops (a fault), would stop (a fault, while lore.yaml says
enforce: list), listed (a hint) or unread (Lore could not read it).

exit status: 0 nothing stops, 1 a fault or private data, 2 wrong call or settings, an output error, or something that could not be read";

fn check_error(message: impl Into<String>) -> ParseError {
    ParseError::with_usage(message, CHECK_USAGE)
}

struct CheckArgs {
    root: PathBuf,
    /// The files behind `--changed`, if it was given.
    changed: Option<Vec<PathBuf>>,
    as_of: Option<Date>,
    format: Format,
    config: Option<PathBuf>,
    paths: Paths,
    /// Whether `--style` was given.
    style: bool,
    fix: FixArgs,
}

fn parse_check_args(mut iter: Args) -> Result<Parsed<CheckArgs>, ParseError> {
    let mut named: Vec<PathBuf> = Vec::new();
    let mut changed = false;
    let mut as_of = None;
    let mut format = Format::Text;
    let mut config = None;
    let mut style = false;
    let mut fix = FixArgs::default();
    // Each option below that takes a value.
    let with_value = [&["--as-of", "--format", "--config"], &fix::WITH_VALUE[..]].concat();
    let paths = asked_paths(iter.clone(), &with_value);
    let show = |value: &OsStr| show_native_path(paths, Path::new(value));
    while let Some(arg) = iter.next() {
        let (flag, inline) = iter.split_flag(arg);
        let of_fix = fix.take(flag, inline, &mut iter);
        if of_fix.map_err(check_error)? {
            continue;
        }
        match flag {
            Some("-h" | "--help") => return Ok(Parsed::Help(CHECK_USAGE.to_string())),
            Some("--as-of") => {
                let raw = take_value("--as-of", inline, &mut iter).map_err(check_error)?;
                as_of = Some(raw.to_str().and_then(Date::parse_iso).ok_or_else(|| {
                    let text = show(&raw);
                    check_error(format!("--as-of `{text}` is not a YYYY-MM-DD date"))
                })?);
            }
            Some("--format") => {
                let raw = take_value("--format", inline, &mut iter).map_err(check_error)?;
                format = match raw.to_str() {
                    Some("text") => Format::Text,
                    Some("json") => Format::Json,
                    _ => {
                        return Err(check_error(format!(
                            "--format `{}` is not text or json",
                            show(&raw)
                        )));
                    }
                };
            }
            Some("--config") => {
                let raw = take_value("--config", inline, &mut iter).map_err(check_error)?;
                config = Some(PathBuf::from(raw));
            }
            Some("--hide-paths") if inline.is_none() => {}
            Some("--style") if inline.is_none() => style = true,
            Some("--changed") if inline.is_none() => changed = true,
            _ if iter.is_option(arg) => {
                return Err(check_error(unknown_option(paths, arg)));
            }
            _ => named.push(PathBuf::from(arg)),
        }
    }
    fix.check(format == Format::Text, style, paths)
        .map_err(check_error)?;
    let here = PathBuf::from(".");
    let (root, changed) = if changed {
        // A hook that quotes an empty list passes one empty name.
        named.retain(|name| !name.as_os_str().is_empty());
        (here, Some(named))
    } else if let Some(second) = named.get(1) {
        let shown = show(second.as_os_str());
        return Err(check_error(format!("unexpected argument `{shown}`")));
    } else {
        (named.pop().unwrap_or(here), None)
    };
    Ok(Parsed::Run(CheckArgs {
        root,
        changed,
        as_of,
        format,
        config,
        paths,
        style,
        fix,
    }))
}

/// The folder of the collection that `start` lies in, with its settings. If
/// `config` names a settings file, `start` itself is the collection.
pub fn open_collection(
    start: &Path,
    config: Option<&Path>,
) -> Result<(PathBuf, Config), InputError> {
    if let Some(file) = config {
        return Ok((start.to_path_buf(), load_config(file)?));
    }
    let folder = find_collection(start)?;
    let config = Config::load_from_collection(&folder)?;
    Ok((folder, config))
}

/// [`open_collection`], with errors that give paths and private values as
/// `paths` says. One helper used across commands so home user names are hidden
/// consistently.
pub fn open_shown(
    start: &Path,
    config: Option<&Path>,
    paths: Paths,
) -> Result<(PathBuf, Config), String> {
    let show = |path: &Path| show_native_path(paths, path);
    if let Some(file) = config {
        let settings = load_config_as(file, &show(file), &|value| show_value(paths, value))
            .map_err(|e| e.to_string())?;
        let folder = start
            .canonicalize()
            .map_err(|e| format!("cannot open tree {}: {}", show(start), cause(e.kind())))?;
        if !folder.is_dir() {
            return Err(format!(
                "{} is not a directory. Pass a folder path.",
                show(&folder)
            ));
        }
        return Ok((folder, settings));
    }
    let folder = find_collection_shown(start, paths).map_err(|e| e.to_string())?;
    let settings = Config::load_from_collection_as(&folder, &|value| show_value(paths, value));
    Ok((folder, settings.map_err(|e| e.to_string())?))
}

fn run_check(args: CheckArgs) -> Result<Outcome, String> {
    if args.changed.as_ref().is_some_and(Vec::is_empty) {
        return Err(
            "--changed got no file names. The hook passes them in. For the whole folder run \
             lore check."
                .to_string(),
        );
    }
    let show = |path: &Path| show_native_path(args.paths, path);
    let (folder, mut config) = open_shown(&args.root, args.config.as_deref(), args.paths)?;
    if args.style {
        config.ask_for_style();
    }
    let as_of = args.as_of.unwrap_or_else(Date::today_utc);
    // An error in Lore itself may name the folder or a name of `--changed`.
    let hide = |said: String, path: &Path| {
        let shown = show(path);
        said.replace(&show_native_path(Paths::Revealed, path), &shown)
            .replace(&path.display().to_string(), &shown)
    };
    let one_file = args.changed.is_none() && args.root.is_file();
    let names = match args.changed {
        Some(names) => names,
        // Its own place counts, not that of a symbolic link to it.
        None if one_file => vec![args
            .root
            .canonicalize()
            .map_err(|e| format!("cannot open {}: {}", show(&args.root), cause(e.kind())))?],
        None => Vec::new(),
    };
    // `--fix` looks a second time after it has written.
    let look = || -> Result<Report, String> {
        let report = check(&folder, &config, as_of);
        let mut report = report.map_err(|e| hide(e.to_string(), &folder))?;
        if names.is_empty() {
            return Ok(report);
        }
        let here = std::env::current_dir()
            .map_err(|e| format!("cannot open the current folder: {}", cause(e.kind())))?;
        keep_named(&mut report, &folder, &config, &here, &names).map_err(|e| {
            // One name after the other, as the sentence alone does not show
            // where a name in it ends.
            let wrong = names.iter().find_map(|name| {
                let alone = std::slice::from_ref(name);
                let e = keep_named(&mut report.clone(), &folder, &config, &here, alone).err()?;
                let said = e.to_string();
                let cause = said
                    .strip_prefix(&format!(
                        "cannot open {}: ",
                        show_native_path(Paths::Revealed, name)
                    ))
                    .or_else(|| said.strip_prefix(&format!("cannot open {}: ", name.display())))?;
                Some(format!("cannot open {}: {cause}", show(name)))
            });
            wrong.unwrap_or_else(|| hide(e.to_string(), &folder))
        })?;
        if one_file && report.documents.is_empty() && report.not_read.is_empty() {
            return Err(format!(
                "{} was not checked. lore check takes a Markdown file that lore.yaml does not \
                 exclude and that lore index did not write. Run lore check for the collection, or \
                 pass another Markdown file.",
                show(&args.root)
            ));
        }
        Ok(report)
    };
    if args.fix.fix {
        let call = fix::call(&args.root, args.config.as_deref());
        return fix::run(&args.fix, &folder, &config, &look, &call);
    }
    let report = look()?;
    let output = match args.format {
        Format::Json => report.to_json(args.paths),
        Format::Text => report.to_text(args.paths),
    };
    Ok(Outcome::done(output, report.exit_code()))
}
