//! `lore privacy`: the search for private data.

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use lore_core::documents::refuse_old_settings;
use lore_core::folder::cause;
use lore_core::privacy::{
    may_be_private, sample_values_help, scan as scan_privacy, show_native_path, show_value,
};
use lore_core::{load_config_as, Config, InputError, Paths, PrivacyOptions, CONFIG_FILE};

use crate::args::{answer, is_symlink_path, take_value, Args, Format, ParseError, Parsed};
use crate::command::{Command, Outcome};

pub const COMMAND: Option<Command> = Some(Command {
    name: "privacy",
    usage: privacy_usage,
    run: |args| answer(parse_privacy_args(Args::new(args)), run_privacy),
});

fn privacy_usage() -> String {
    format!(
        "\
usage: lore privacy [PATH] [--format text|json] [--config FILE] [--allow-email PATTERN]... [--allow-private-ip RULE]... [--hide-paths]

Searches the Markdown files under PATH (default: the current folder), and their
names, for private network addresses, home paths, keys and tokens, and email
addresses. Writes no files and never prints a value that it found. Files as
they are now are read, older versions in Git are not.

  --format text|json        text (default) or lore-privacy/v2 JSON
  --config FILE             the settings to use (default: PATH/lore.yaml; if there is none, all *.md and *.markdown files are searched)
  --allow-email PATTERN     allow email addresses that match the glob PATTERN; capitals do not count (repeatable)
  --allow-private-ip RULE   allow private IPv4 addresses that match RULE, an exact address, glob or CIDR block (repeatable)
  --hide-paths              print path#<sha256-12> instead of file names

{}

To allow one kind in one file, or a private IP such as 192.168.1.1, write into lore.yaml:
  privacy: {{allow: [{{file: guides/setup.md, kind: email-address}}], allow_private_ips: [192.168.1.1]}}

exit status: 0 nothing found, 1 private data found, 2 something could not be read, or bad input, settings or output error",
        sample_values_help()
    )
}

struct PrivacyArgs {
    root: PathBuf,
    format: Format,
    config: Option<PathBuf>,
    options: PrivacyOptions,
    paths: Paths,
}

impl ParseError {
    fn privacy(message: impl Into<String>) -> Self {
        ParseError::with_usage(message, privacy_usage())
    }
}

/// How the arguments of a command ask to show paths. `--hide-paths` counts as
/// an option of its own, not as the value of one of the options `with_value`.
/// It is read ahead, so that an error in an earlier argument follows it too.
pub fn asked_paths(mut iter: Args, with_value: &[&str]) -> Paths {
    while let Some(arg) = iter.next() {
        match iter.split_flag(arg) {
            (Some("--hide-paths"), None) => return Paths::Redacted,
            (Some(flag), None) if with_value.contains(&flag) => iter.skip_value(),
            _ => {}
        }
    }
    Paths::Revealed
}

/// The error for the option `arg`, which the command does not have. The value
/// after `=` may be a path, and so may the whole word.
pub fn unknown_option(paths: Paths, arg: &OsStr) -> String {
    let arg = arg.to_string_lossy();
    let name = arg.split('=').next().unwrap_or_default();
    let body = name.trim_start_matches('-');
    if may_be_private(body) {
        match paths {
            Paths::Redacted => format!("unknown option `{}`", show_value(paths, name)),
            Paths::Revealed => format!("unknown option `{}`", crate::args::show_arg(name)),
        }
    } else {
        format!("unknown option `{name}`")
    }
}

fn parse_privacy_args(mut iter: Args) -> Result<Parsed<PrivacyArgs>, ParseError> {
    let mut root: Option<PathBuf> = None;
    let mut format = Format::Text;
    let mut config = None;
    let mut options = PrivacyOptions::default();
    // Each option below that takes a value.
    let with_value = [
        "--format",
        "--config",
        "--allow-email",
        "--allow-private-ip",
    ];
    let paths = asked_paths(iter.clone(), &with_value);
    let show = |value: &str| show_value(paths, value);
    while let Some(arg) = iter.next() {
        let (flag, inline) = iter.split_flag(arg);
        match flag {
            Some("-h" | "--help") => return Ok(Parsed::Help(privacy_usage())),
            Some("--format") => {
                let raw = take_value("--format", inline, &mut iter).map_err(ParseError::privacy)?;
                format = match raw.to_str() {
                    Some("text") => Format::Text,
                    Some("json") => Format::Json,
                    _ => {
                        return Err(ParseError::privacy(format!(
                            "--format `{}` is not text or json",
                            show_native_path(paths, Path::new(&raw))
                        )));
                    }
                };
            }
            Some("--config") => {
                let raw = take_value("--config", inline, &mut iter).map_err(ParseError::privacy)?;
                if raw.is_empty() {
                    return Err(ParseError::privacy("--config cannot be empty"));
                }
                config = Some(PathBuf::from(raw));
            }
            Some("--allow-email") => {
                let raw =
                    take_value("--allow-email", inline, &mut iter).map_err(ParseError::privacy)?;
                let text = raw.to_str().ok_or_else(|| {
                    ParseError::privacy("--allow-email value must be valid UTF-8")
                })?;
                let glob = PrivacyOptions::parse_email_pattern(text)
                    .map_err(|e| format!("--allow-email: {}", e.message(&show)))
                    .map_err(ParseError::privacy)?;
                options.allow_emails.push(glob);
            }
            Some("--allow-private-ip") => {
                let raw = take_value("--allow-private-ip", inline, &mut iter)
                    .map_err(ParseError::privacy)?;
                let text = raw.to_str().ok_or_else(|| {
                    ParseError::privacy("--allow-private-ip value must be valid UTF-8")
                })?;
                let rule = PrivacyOptions::parse_ip_rule(text)
                    .map_err(|e| format!("--allow-private-ip: {}", e.message(&show)))
                    .map_err(ParseError::privacy)?;
                options.allow_private_ips.push(rule);
            }
            Some("--hide-paths") if inline.is_none() => {}
            _ if iter.is_option(arg) => {
                return Err(ParseError::privacy(unknown_option(paths, arg)));
            }
            _ => {
                if root.is_some() {
                    return Err(ParseError::privacy(format!(
                        "unexpected argument {}",
                        show_native_path(paths, Path::new(arg))
                    )));
                }
                root = Some(PathBuf::from(arg));
            }
        }
    }
    Ok(Parsed::Run(PrivacyArgs {
        root: root.unwrap_or_else(|| PathBuf::from(".")),
        format,
        config,
        options,
        paths,
    }))
}

fn run_privacy(args: PrivacyArgs) -> Result<Outcome, String> {
    if is_symlink_path(&args.root) {
        return Err("the tree is a symbolic link; pass the folder it leads to".to_string());
    }
    let show = |path: &Path| show_native_path(args.paths, path);
    let canonical_root = fs::canonicalize(&args.root)
        .map_err(|e| format!("cannot open tree {}: {}", show(&args.root), cause(e.kind())))?;
    if !canonical_root.is_dir() {
        return Err(format!(
            "{} is not a directory. Pass a folder path to lore privacy.",
            show(&canonical_root)
        ));
    }
    let show_in_settings = |value: &str| show_value(args.paths, value);
    let config = match &args.config {
        Some(path) => {
            let settings = load_config_as(path, &show(path), &show_in_settings);
            Some(settings.map_err(|e| e.to_string())?)
        }
        None => {
            refuse_old_settings(&canonical_root, "the tree").map_err(|e| e.to_string())?;
            let default_path = canonical_root.join(CONFIG_FILE);
            match default_path.symlink_metadata() {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(format!(
                        "{CONFIG_FILE} in the tree is a symbolic link; pass the file with --config"
                    ));
                }
                Ok(_) => {
                    let settings =
                        Config::load_from_collection_as(&canonical_root, &show_in_settings);
                    // Here an error gives the whole path of the file.
                    let shown = |e: InputError| e.0.replacen(CONFIG_FILE, &show(&default_path), 1);
                    Some(settings.map_err(shown)?)
                }
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => {
                    return Err(format!(
                        "cannot read config {}: {}",
                        show(&default_path),
                        cause(e.kind())
                    ));
                }
            }
        }
    };
    let report =
        scan_privacy(&canonical_root, config.as_ref(), &args.options).map_err(|e| e.to_string())?;
    let output = match args.format {
        Format::Json => report.to_json(args.paths),
        Format::Text => report.to_text(args.paths),
    };
    let outcome = Outcome::done(output, report.exit_code());
    Ok(outcome.with_unfinished(&canonical_root, args.paths))
}
