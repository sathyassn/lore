//! The one form that every command has.

use std::ffi::OsString;
use std::path::Path;

use lore_core::unfinished::{self, UNFINISHED};
use lore_core::Paths;
use lore_edit::write::Stopped;

/// A command that is offered. Each command file holds one as `COMMAND`, or
/// `None` while the command is not built.
pub struct Command {
    pub name: &'static str,
    pub usage: fn() -> String,
    /// Runs the command with the arguments behind its name.
    pub run: fn(&[OsString]) -> Outcome,
}

/// What a command prints, and its exit status.
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub code: u8,
}

impl Outcome {
    /// A command that did its work and ends with `code`.
    pub fn done(stdout: String, code: u8) -> Self {
        Outcome {
            stdout,
            stderr: String::new(),
            code,
        }
    }

    /// Says on standard error that a run in the collection `root` is not
    /// finished, for a command that reads. Its answer may name a document
    /// twice, or an old name. `lore check` has a fault for it.
    pub fn with_unfinished(mut self, root: &Path, paths: Paths) -> Self {
        if let Some(run) = unfinished::finding(root) {
            self.stderr += &format!("lore: {UNFINISHED}: {}\n", run.sentence(paths));
        }
        self
    }

    /// A command that stopped while it was writing.
    pub fn stopped(stopped: &Stopped) -> Self {
        let mut outcome = Outcome::failed(&stopped.message());
        if !stopped.done.is_empty() {
            outcome.stderr += &format!("Done: {}\n", stopped.done.join(", "));
        }
        if !stopped.left.is_empty() {
            outcome.stderr += &format!("Open: {}\n", stopped.left.join(", "));
        }
        outcome
    }

    /// A command that could not do its work.
    pub fn failed(message: &str) -> Self {
        Outcome {
            stdout: String::new(),
            stderr: format!("lore: {message}\n"),
            code: 2,
        }
    }
}
