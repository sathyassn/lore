//! `lore`: the command line for lore-core.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use lore_core::{check, load_config, Date, Paths, CONFIG_FILE};

const USAGE: &str = "\
usage: lore check [PATH] [--as-of YYYY-MM-DD] [--format text|json] [--config FILE] [--reveal-paths]

Checks the Markdown tree at PATH (default: the current folder) and writes a
report to standard output. It reads files only: it writes nothing, opens no
network connection and calls no model.

  --as-of YYYY-MM-DD  the date freshness is measured against (default: today, UTC)
  --format text|json  a short text summary (default) or the lore-report/v1 JSON report
  --config FILE       the config to use (default: PATH/lore.json)
  --reveal-paths      print tree paths and link targets instead of path#<sha256-12>

exit status: 0 no findings, 1 findings, 2 bad input or config";

#[derive(Debug, PartialEq, Eq)]
enum Format {
    Text,
    Json,
}

struct Args {
    root: PathBuf,
    as_of: Option<Date>,
    format: Format,
    config: Option<PathBuf>,
    paths: Paths,
}

enum Command {
    Help,
    Version,
    Check(Args),
}

/// Parses the arguments as the operating system gave them. PATH and the
/// `--config` value are kept as native paths, so a name that is not valid
/// UTF-8 is used as is; every other flag and value must be text.
fn parse_args(args: &[OsString]) -> Result<Command, String> {
    let mut iter = args.iter();
    match iter.next().map(|a| a.to_str()) {
        Some(Some("check")) => {}
        Some(Some("-h" | "--help" | "help")) => return Ok(Command::Help),
        Some(Some("-V" | "--version")) => return Ok(Command::Version),
        Some(_) => return Err(format!("unknown command `{}`", args[0].to_string_lossy())),
        None => return Err("missing command".to_string()),
    }
    let mut root: Option<PathBuf> = None;
    let mut as_of = None;
    let mut format = Format::Text;
    let mut config = None;
    let mut paths = Paths::Redacted;
    while let Some(arg) = iter.next() {
        let shown = arg.to_string_lossy();
        let bytes = arg.as_encoded_bytes();
        // `--flag=value`: the flag must be text; the value is split off at
        // the first `=`, an ASCII byte, so it keeps its exact bytes.
        let (flag, inline) = match bytes.iter().position(|&b| b == b'=') {
            Some(i) if bytes.starts_with(b"--") => {
                (std::str::from_utf8(&bytes[..i]).ok(), Some(&bytes[i + 1..]))
            }
            _ => (arg.to_str(), None),
        };
        let mut value = |name: &str| -> Result<OsString, String> {
            match inline {
                Some(v) => {
                    os_from_bytes(v).ok_or_else(|| format!("{name} value is not valid Unicode"))
                }
                None => iter
                    .next()
                    .cloned()
                    .ok_or_else(|| format!("{name} needs a value")),
            }
        };
        match flag {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("--as-of") => {
                let raw = value("--as-of")?;
                let text = raw.to_string_lossy();
                as_of = Some(
                    raw.to_str()
                        .and_then(Date::parse_iso)
                        .ok_or_else(|| format!("--as-of `{text}` is not a YYYY-MM-DD date"))?,
                );
            }
            Some("--format") => {
                let raw = value("--format")?;
                format = match raw.to_str() {
                    Some("text") => Format::Text,
                    Some("json") => Format::Json,
                    _ => {
                        return Err(format!(
                            "--format `{}` is not text or json",
                            raw.to_string_lossy()
                        ))
                    }
                };
            }
            Some("--config") => config = Some(PathBuf::from(value("--config")?)),
            Some("--reveal-paths") if inline.is_none() => paths = Paths::Revealed,
            _ if bytes.starts_with(b"-") && bytes != b"-" => {
                return Err(format!("unknown option `{shown}`"))
            }
            _ => {
                if root.is_some() {
                    return Err(format!("unexpected argument `{shown}`"));
                }
                root = Some(PathBuf::from(arg));
            }
        }
    }
    Ok(Command::Check(Args {
        root: root.unwrap_or_else(|| PathBuf::from(".")),
        as_of,
        format,
        config,
        paths,
    }))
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

fn run(args: Args) -> Result<(String, bool), String> {
    let config_path = args.config.unwrap_or_else(|| args.root.join(CONFIG_FILE));
    let config = load_config(&config_path).map_err(|e| e.to_string())?;
    let as_of = args.as_of.unwrap_or_else(Date::today_utc);
    let report = check(&args.root, &config, as_of).map_err(|e| e.to_string())?;
    let output = match args.format {
        Format::Json => report.to_json(args.paths),
        Format::Text => report.to_text(args.paths),
    };
    Ok((output, report.is_clean()))
}

fn main() -> ExitCode {
    // `args_os`, not `args`: `args` panics on an argument that is not valid
    // Unicode, and a tree or config path may be one.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let command = match parse_args(&args) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("lore: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let args = match command {
        Command::Help => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("lore {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::Check(args) => args,
    };
    match run(args) {
        Ok((output, clean)) => {
            let mut stdout = std::io::stdout().lock();
            // A closed pipe is the reader's choice, not a check failure.
            let _ = stdout.write_all(output.as_bytes());
            let _ = stdout.flush();
            if clean {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(message) => {
            eprintln!("lore: {message}");
            ExitCode::from(2)
        }
    }
}
