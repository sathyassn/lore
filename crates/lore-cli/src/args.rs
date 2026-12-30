//! What several commands use to read their arguments.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use lore_edit::preview::Preview;

use crate::command::{Command, Outcome};

/// Builds the top-level help from each command's own usage block so both help
/// screens come from one source.
pub fn top_usage(commands: &[Option<Command>]) -> String {
    const ORDER: [&str; 12] = [
        "check", "index", "find", "due", "privacy", "set", "init", "adopt", "new", "move", "put",
        "replace",
    ];
    let mut lines: Vec<String> = Vec::new();
    for name in ORDER {
        let Some(command) = commands.iter().flatten().find(|c| c.name == name) else {
            continue;
        };
        let full = (command.usage)();
        let header = full.split("\n\n").next().unwrap_or(&full);
        for raw in header.lines() {
            let trimmed = raw
                .strip_prefix("usage: ")
                .or_else(|| raw.strip_prefix("       "))
                .unwrap_or(raw);
            if lines.is_empty() {
                lines.push(format!("usage: {trimmed}"));
            } else {
                lines.push(format!("       {trimmed}"));
            }
        }
    }
    format!(
        "{}\n\n\
Checks the labels, links, dates and style of a collection, writes its index as\n\
Markdown and as lore-manifest/v2 JSON, finds documents, lists the dates that come due,\n\
searches for private data, changes single labels, makes a folder a collection,\n\
takes over the documents in it, makes a document, moves one with its links, files a\n\
paper with a note about it, or names the successor of a document. A collection is a\n\
folder that holds lore.yaml. These commands take the nearest one upwards: check,\n\
index and adopt from PATH (default: the current folder); find, due, put and replace\n\
from --folder (default: the current folder); new from the current folder, set from\n\
its first FILE, and move from OLD. For check, PATH may also be one document.\n\n\
Run `lore COMMAND --help`, such as `lore check --help` or `lore find --help`,\n\
for the options of a command. Pass `--version` (`-V`) to print the version.\n\n\
exit status: 0 nothing stops, or up to date; 1 a fault, private data or an index out of date; 2 wrong call or settings, an output error, or something that could not be read",
        lines.join("\n")
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
}

/// What the arguments of a command ask for.
pub enum Parsed<T> {
    Help(String),
    Run(T),
}

pub struct ParseError {
    pub message: String,
    pub usage: String,
}

impl ParseError {
    pub fn with_usage(message: impl Into<String>, usage: impl Into<String>) -> Self {
        ParseError {
            message: message.into(),
            usage: usage.into(),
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
        self.what_next_as("nothing else")
    }

    /// Same as [`what_next`](Self::what_next), naming what stays untouched
    /// (for example `"no document"` in `lore set`).
    pub fn what_next_as(&self, untouched: &str) -> String {
        match &self.save {
            None => "preview, nothing written yet. Run again with --write.\n".to_string(),
            Some(file) => {
                let (shown, hidden) = lore_core::unfinished::show_shell_path(file);
                if hidden {
                    format!(
                        "preview saved, {untouched} written yet. To write exactly this, run the \
                         same call with --preview {shown} --write in place of --save-preview. \
                         Put the hidden path in by hand.\n"
                    )
                } else {
                    format!(
                        "preview saved, {untouched} written yet. To write exactly this, run the \
                         same call with --preview {shown} --write in place of --save-preview.\n"
                    )
                }
            }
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

/// Shows a CLI option or argument value in an error message without leaking
/// home directories, emails, or percent-encoded private names. Leading hyphens
/// are kept outside path masking, and any `=value` parts are masked separately.
pub fn show_arg(value: &str) -> String {
    value
        .split('=')
        .map(mask_arg_part)
        .collect::<Vec<_>>()
        .join("=")
}

fn mask_arg_part(part: &str) -> String {
    let body = part.trim_start_matches('-');
    let dashes = &part[..part.len() - body.len()];
    if body.is_empty() {
        return dashes.to_string();
    }
    let masked = lore_core::privacy::show_native_path(lore_core::Paths::Revealed, Path::new(body));
    format!("{dashes}{masked}")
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

#[cfg(test)]
mod tests {
    use super::show_arg;

    #[test]
    fn show_arg_masks_leading_hyphens_and_after_equals() {
        assert_eq!(show_arg("--/Users/alice99/opt"), "--/Users/[hidden]/opt");
        assert_eq!(show_arg("-f=/Users/alice99/opt"), "-f=/Users/[hidden]/opt");
        assert_eq!(
            show_arg("--opt=/Users/alice99/file"),
            "--opt=/Users/[hidden]/file"
        );
        assert_eq!(
            show_arg("--/Users/alice99/opt=/home/bob99/file"),
            "--/Users/[hidden]/opt=/home/[hidden]/file"
        );
        assert_eq!(show_arg("--bogus"), "--bogus");
        assert_eq!(show_arg("--"), "--");
    }
}
