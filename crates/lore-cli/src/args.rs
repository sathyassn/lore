//! What several commands use to read their arguments.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use lore_edit::preview::Preview;

use crate::command::Outcome;

pub const USAGE: &str = "\
usage: lore check [PATH] [--style] [--as-of YYYY-MM-DD] [--format text|json] [--config FILE] [--hide-paths]
       lore check --changed FILE... [--style] [--as-of YYYY-MM-DD] [--format text|json] [--config FILE] [--hide-paths]
       lore check [PATH | --changed FILE...] --fix [--accept FILE:LINE=TARGET]... [--config FILE] [--save-preview FILE | --preview FILE] [--write]
       lore index [PATH] [--as-of YYYY-MM-DD] [--format markdown|json] [--config FILE] [--output PATH] [--manifest FILE] [--check] [--hide-paths]
       lore find [WORDS...] [--type TYPE]... [--where 'LABEL=WORD']... [--missing LABEL]... [--all] [--limit N] [--folder DIR] [--format text|json] [--hide-paths]
       lore due [--within TIME] [--all] [--labels] [--as-of YYYY-MM-DD] [--folder DIR] [--format text|json] [--hide-paths]
       lore privacy [PATH] [--format text|json] [--config FILE] [--allow-email PATTERN]... [--allow-private-ip RULE]... [--hide-paths]
       lore set FILE... LABEL=VALUE... [--rename OLD=NEW]... [--save-preview FILE | --preview FILE] [--write]
       lore init [FOLDER] --set NAME [--save-preview FILE | --preview FILE] [--write]
       lore adopt [PATH]... [--type TYPE] [--all] [--save-preview FILE | --preview FILE] [--write]
       lore new TYPE TITLE [--date YYYY-MM-DD] [--name NAME] [--save-preview FILE | --preview FILE] [--write]
       lore move OLD NEW [--leave-broken] [--save-preview FILE | --preview FILE] [--write]
       lore put FILE... --type TYPE --name NAME [LABEL=VALUE]... [--folder DIR] [--save-preview FILE | --preview FILE] [--write]
       lore replace OLD NEW... --name NAME [--type TYPE] [LABEL=VALUE]... [--folder DIR] [--save-preview FILE | --preview FILE] [--write]

Checks the labels, links, dates and style of a collection, writes its index as
Markdown and as lore-manifest/v2 JSON, finds documents, lists the dates that come due,
searches for private data, changes single labels, makes a folder a collection,
takes over the documents in it, makes a document, moves one with its links, files a
paper with a note about it, or names the successor of a document. A collection is a
folder that holds lore.yaml. These commands take the nearest one upwards: check,
index and adopt from PATH (default: the current folder); find, due, put and replace
from --folder (default: the current folder); new from the current folder, set from
its first FILE, and move from OLD. For check, PATH may also be one document.

check options:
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
  --fix               for each link that leads nowhere, show the files with the name in it. Such a
                      file may still be another document of the same name. Nothing is changed.
                      Everything else that stops the check has its line too. The exit status is that
                      of the check, without the links that --accept repairs or would repair.
  --accept FILE:LINE=TARGET
                      with --fix: lead the broken link at this place to this file (repeatable).
                      Lore shows the value to copy, and none if several files fit.
  --save-preview FILE with --fix: also save what was read and what would be written, as names and
                      checksums, in a new file
  --preview FILE      with --fix: stop before the first write if anything differs from it
  --write             with --fix: change the accepted links, and no others

Each line of a check begins with stops (a fault), would stop (a fault, while
lore.yaml says enforce: list), listed (a hint) or unread (Lore could not read it).

Run `lore COMMAND --help`, such as `lore find --help`, for the options of the
other commands.

exit status: 0 nothing stops, or up to date; 1 a fault, private data or an index out of date; 2 wrong call or settings, an output error, or something that could not be read";

#[derive(Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
}

/// What the arguments of a command ask for.
pub enum Parsed<T> {
    Help(&'static str),
    Run(T),
}

pub struct ParseError {
    pub message: String,
    pub usage: &'static str,
}

impl ParseError {
    pub fn main(message: impl Into<String>) -> Self {
        ParseError {
            message: message.into(),
            usage: USAGE,
        }
    }
}

/// Runs a command with its parsed arguments, or says why they are wrong.
pub fn answer<T>(
    parsed: Result<Parsed<T>, ParseError>,
    run: impl FnOnce(T) -> Result<Outcome, String>,
) -> Outcome {
    match parsed {
        Ok(Parsed::Help(usage)) => Outcome::done(format!("{usage}\n"), 0),
        Ok(Parsed::Run(args)) => run(args).unwrap_or_else(|message| Outcome::failed(&message)),
        Err(err) => Outcome::failed(&format!("{}\n\n{}", err.message, err.usage)),
    }
}

/// The arguments behind the name of a command, one after the other. The first
/// `--` that is not the value of an option is left out and ends the options:
/// every argument behind it is a path, even if it begins with a dash.
#[derive(Clone)]
pub struct Args<'a> {
    rest: std::slice::Iter<'a, OsString>,
    only_paths: bool,
}

impl<'a> Args<'a> {
    pub fn new(args: &'a [OsString]) -> Self {
        Args {
            rest: args.iter(),
            only_paths: false,
        }
    }

    /// The flag in `arg`, the argument read last, and the value behind its `=`.
    pub fn split_flag<'b>(&self, arg: &'b OsString) -> (Option<&'b str>, Option<&'b [u8]>) {
        if self.only_paths {
            return (None, None);
        }
        let bytes = arg.as_encoded_bytes();
        // `--flag=value`: the flag must be text; the value is split off at
        // the first `=`, an ASCII byte, so it keeps its exact bytes.
        match bytes.iter().position(|&b| b == b'=') {
            Some(i) if bytes.starts_with(b"--") => {
                (std::str::from_utf8(&bytes[..i]).ok(), Some(&bytes[i + 1..]))
            }
            _ => (arg.to_str(), None),
        }
    }

    /// Whether `arg`, the argument read last, is written like an option.
    pub fn is_option(&self, arg: &OsString) -> bool {
        let bytes = arg.as_encoded_bytes();
        !self.only_paths && bytes.starts_with(b"-") && bytes != b"-"
    }

    /// Passes over the value of the option read last.
    pub fn skip_value(&mut self) {
        self.rest.next();
    }
}

impl<'a> Iterator for Args<'a> {
    type Item = &'a OsString;

    fn next(&mut self) -> Option<Self::Item> {
        let arg = self.rest.next()?;
        if self.only_paths || *arg != "--" {
            return Some(arg);
        }
        self.only_paths = true;
        self.rest.next()
    }
}

pub fn take_value(name: &str, inline: Option<&[u8]>, iter: &mut Args) -> Result<OsString, String> {
    match inline {
        Some(v) => os_from_bytes(v).ok_or_else(|| format!("{name} value is not valid Unicode")),
        None => iter
            .rest
            .next()
            .cloned()
            .ok_or_else(|| format!("{name} needs a value")),
    }
}

/// `--save-preview FILE` and `--preview FILE`, for every command that writes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PreviewArgs {
    pub save: Option<PathBuf>,
    pub given: Option<PathBuf>,
}

impl PreviewArgs {
    /// Takes the value of `flag` if it is one of the two.
    pub fn take(
        &mut self,
        flag: Option<&str>,
        inline: Option<&[u8]>,
        iter: &mut Args,
    ) -> Result<bool, String> {
        let (name, place) = match flag {
            Some("--save-preview") => ("--save-preview", &mut self.save),
            Some("--preview") => ("--preview", &mut self.given),
            _ => return Ok(false),
        };
        let file = take_value(name, inline, iter)?;
        if file.is_empty() {
            return Err(format!("{name} needs a value"));
        }
        match place.replace(PathBuf::from(file)) {
            None => Ok(true),
            Some(_) => Err(format!("{name} is given twice")),
        }
    }

    /// Refuses to save a preview in a call that writes or compares with one.
    pub fn check(&self, write: bool) -> Result<(), String> {
        let other = match self.given {
            Some(_) => "--preview",
            None if write => "--write",
            None => return Ok(()),
        };
        match self.save {
            Some(_) => Err(format!("--save-preview does not go together with {other}")),
            None => Ok(()),
        }
    }

    /// The last line of a call without `--write`: how to go on.
    pub fn what_next(&self) -> String {
        match &self.save {
            None => "preview, nothing written yet. Run again with --write.\n".to_string(),
            Some(file) => format!(
                "preview saved, nothing else written yet. To write exactly this, run the same \
                 call with --preview {} --write in place of --save-preview.\n",
                file.display()
            ),
        }
    }

    /// The preview that is given back, if one is.
    pub fn open(&self) -> Result<Option<Preview>, String> {
        self.given.as_deref().map(Preview::open).transpose()
    }
}

/// The value after `--flag=`, from its exact bytes.
#[cfg(unix)]
fn os_from_bytes(bytes: &[u8]) -> Option<OsString> {
    use std::os::unix::ffi::OsStrExt;
    Some(std::ffi::OsStr::from_bytes(bytes).to_os_string())
}

/// The value after `--flag=`. Elsewhere only a value that is valid UTF-8 can
/// be rebuilt safely from its bytes.
#[cfg(not(unix))]
fn os_from_bytes(bytes: &[u8]) -> Option<OsString> {
    std::str::from_utf8(bytes).ok().map(OsString::from)
}

/// What is at `path` itself, even if it ends in a separator or `.`. A link is
/// not followed.
pub fn kind_of(path: &Path) -> Option<fs::FileType> {
    let cleaned: PathBuf = path.components().collect();
    let meta = cleaned.symlink_metadata().ok()?;
    Some(meta.file_type())
}

pub fn is_symlink_path(path: &Path) -> bool {
    kind_of(path).is_some_and(|kind| kind.is_symlink())
}
