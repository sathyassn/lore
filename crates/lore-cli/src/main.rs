//! `lore`: the command line for lore-core.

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

fn parse_args(args: &[String]) -> Result<Command, String> {
    let mut iter = args.iter();
    match iter.next().map(String::as_str) {
        Some("check") => {}
        Some("-h" | "--help" | "help") => return Ok(Command::Help),
        Some("-V" | "--version") => return Ok(Command::Version),
        Some(other) => return Err(format!("unknown command `{other}`")),
        None => return Err("missing command".to_string()),
    }
    let mut root: Option<PathBuf> = None;
    let mut as_of = None;
    let mut format = Format::Text;
    let mut config = None;
    let mut paths = Paths::Redacted;
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            match inline.clone() {
                Some(v) => Ok(v),
                None => iter
                    .next()
                    .cloned()
                    .ok_or_else(|| format!("{name} needs a value")),
            }
        };
        match flag {
            "-h" | "--help" => return Ok(Command::Help),
            "--as-of" => {
                let text = value("--as-of")?;
                as_of = Some(
                    Date::parse_iso(&text)
                        .ok_or_else(|| format!("--as-of `{text}` is not a YYYY-MM-DD date"))?,
                );
            }
            "--format" => {
                format = match value("--format")?.as_str() {
                    "text" => Format::Text,
                    "json" => Format::Json,
                    other => return Err(format!("--format `{other}` is not text or json")),
                };
            }
            "--config" => config = Some(PathBuf::from(value("--config")?)),
            "--reveal-paths" if inline.is_none() => paths = Paths::Revealed,
            _ if arg.starts_with('-') && arg != "-" => {
                return Err(format!("unknown option `{arg}`"))
            }
            _ => {
                if root.is_some() {
                    return Err(format!("unexpected argument `{arg}`"));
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
    let args: Vec<String> = std::env::args().skip(1).collect();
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
