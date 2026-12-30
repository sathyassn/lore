//! `lore`: the command line for lore-core.

mod adopt;
mod args;
mod check;
mod command;
mod due;
mod find;
mod fix;
mod index;
mod init;
mod new;
mod privacy;
mod put;
mod relocate;
mod replace;
mod set;

use std::ffi::OsString;
use std::io::{ErrorKind, Write};
use std::process::ExitCode;

use args::top_usage;
use command::{Command, Outcome};

/// Every command. A file whose command is not built holds `None`, and its name
/// is answered like an unknown one.
const COMMANDS: [Option<Command>; 12] = [
    init::COMMAND,
    adopt::COMMAND,
    new::COMMAND,
    put::COMMAND,
    set::COMMAND,
    relocate::COMMAND,
    replace::COMMAND,
    find::COMMAND,
    due::COMMAND,
    check::COMMAND,
    index::COMMAND,
    privacy::COMMAND,
];

/// Chooses the command from the arguments as the operating system gave them.
/// Native paths (`PATH`, `--config`, `--output`, `--manifest`) keep their exact
/// bytes so a name that is not valid UTF-8 is used as is; every other flag and
/// value must be text.
fn run(args: &[OsString]) -> Outcome {
    let Some((first, rest)) = args.split_first() else {
        return Outcome::failed(&format!("missing command\n\n{}", top_usage(&COMMANDS)));
    };
    let name = first.to_str();
    if let Some(command) = COMMANDS.iter().flatten().find(|c| name == Some(c.name)) {
        return match rest.first().and_then(|arg| arg.to_str()) {
            Some("-h" | "--help") => Outcome::done(format!("{}\n", (command.usage)()), 0),
            _ => (command.run)(rest),
        };
    }
    match name {
        Some("-h" | "--help" | "help") => Outcome::done(format!("{}\n", top_usage(&COMMANDS)), 0),
        Some("-V" | "--version") => {
            Outcome::done(concat!("lore ", env!("CARGO_PKG_VERSION"), "\n").into(), 0)
        }
        _ => Outcome::failed(&format!(
            "unknown command `{}`\n\n{}",
            lore_core::privacy::show_native_path(
                lore_core::Paths::Revealed,
                std::path::Path::new(first)
            ),
            top_usage(&COMMANDS)
        )),
    }
}

/// Prints all of `text`, or says why it could not. `println!` would panic. A
/// closed pipe is the reader's choice, not an error.
fn print(mut out: impl Write, text: &str) -> std::io::Result<()> {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

/// Prints what a command found and ends with its exit status `code`, or with
/// 2 if the text did not arrive.
fn finish(text: &str, code: u8) -> ExitCode {
    match print(std::io::stdout().lock(), text) {
        Ok(()) => ExitCode::from(code),
        Err(e) => fail(&format!("cannot write to standard output: {}", e.kind())),
    }
}

fn fail(message: &str) -> ExitCode {
    // If this text does not arrive either, the exit status still says it.
    let _ = print(std::io::stderr().lock(), &format!("lore: {message}\n"));
    ExitCode::from(2)
}

fn main() -> ExitCode {
    // `args_os`, not `args`: `args` panics on an argument that is not valid
    // Unicode, and a tree, config or output path may be one.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let outcome = run(&args);
    match print(std::io::stderr().lock(), &outcome.stderr) {
        Ok(()) => finish(&outcome.stdout, outcome.code),
        Err(_) => ExitCode::from(2),
    }
}
