//! `lore check --fix`: shows where a link that leads nowhere may lead, and
//! changes the links that the user accepts.

use std::path::Path;

use lore_core::unfinished::shell_native_path;
use lore_core::{Config, Finding, Paths, Report};
use lore_edit::fix::{plan, Wish};

use crate::args::{take_value, Args, PreviewArgs};
use crate::command::Outcome;

/// The options of `lore check` that belong to `--fix` and take a value.
pub const WITH_VALUE: [&str; 3] = ["--accept", "--save-preview", "--preview"];

/// What a call of `lore check` says about repairs.
#[derive(Default)]
pub struct FixArgs {
    pub fix: bool,
    accept: Vec<String>,
    preview: PreviewArgs,
    write: bool,
}

impl FixArgs {
    /// Takes the option `flag` with its value if it is one of `--fix`.
    pub fn take(
        &mut self,
        flag: Option<&str>,
        inline: Option<&[u8]>,
        iter: &mut Args,
    ) -> Result<bool, String> {
        match (flag, inline) {
            (Some("--fix"), None) => self.fix = true,
            (Some("--write"), None) => self.write = true,
            (Some("--accept"), _) => {
                let value = take_value("--accept", inline, iter)?;
                let value = value.into_string();
                let value = value.map_err(|_| "--accept value must be valid UTF-8".to_string())?;
                self.accept.push(value);
            }
            _ => return self.preview.take(flag, inline, iter),
        }
        Ok(true)
    }

    /// Refuses options that do not go together. `is_text` says that the output
    /// is text, and `style` that the call asks for the style.
    pub fn check(&self, is_text: bool, style: bool, paths: Paths) -> Result<(), String> {
        if !self.fix {
            let given = [
                ("--accept", !self.accept.is_empty()),
                ("--write", self.write),
                ("--save-preview", self.preview.save.is_some()),
                ("--preview", self.preview.given.is_some()),
            ];
            return match given.iter().find(|(_, is_given)| *is_given) {
                Some((name, _)) => Err(format!("{name} needs --fix")),
                None => Ok(()),
            };
        }
        if !is_text {
            return Err(
                "--fix does not go together with --format json. Leave out --format json, or run \
                 lore check --format json without --fix."
                    .to_string(),
            );
        }
        // The hints about style would be left out without a word.
        if style {
            return Err(
                "--fix does not go together with --style: beside the links, --fix shows only what \
                 stops, and --style asks for hints. Run lore check --style by itself."
                    .to_string(),
            );
        }
        // A call to copy needs the names as they are.
        if paths == Paths::Redacted {
            return Err(
                "--fix does not go together with --hide-paths. Leave out --hide-paths, or run \
                 lore check --hide-paths without --fix."
                    .to_string(),
            );
        }
        self.preview.check(self.write)
    }
}

/// The call that shows the proposals again, for this `PATH` and `--config`.
pub fn call(start: &Path, config: Option<&Path>) -> String {
    let show = shell_native_path;
    let mut call = "lore check".to_string();
    if start != Path::new(".") {
        call += &format!(" {}", show(start));
    }
    if let Some(file) = config {
        call += &format!(" --config {}", show(file));
    }
    call + " --fix"
}

/// Shows the proposals for the broken links in the report of `look`, or changes
/// the links that are accepted. `look` checks the documents of this call. The
/// exit status is that of `lore check`, without the links that the call
/// repairs or would repair.
pub fn run(
    args: &FixArgs,
    root: &Path,
    settings: &Config,
    look: &dyn Fn() -> Result<Report, String>,
    call: &str,
) -> Result<Outcome, String> {
    if args.write || args.preview.save.is_some() {
        lore_edit::write::check_write_support(
            lore_edit::write::Platform::current(),
            lore_edit::write::WriteKind::EditExisting,
        )
        .map_err(|stopped| stopped.message())?;
    }
    let report = &look()?;
    let saved = args.preview.open()?;
    let wish = Wish {
        accept: &args.accept,
        call,
    };
    let plan = plan(root, settings, report, &wish)?;
    if let Some(saved) = &saved {
        saved.check(&plan.preview)?;
    }
    if let Some(file) = &args.preview.save {
        let saved = plan.preview.save(file);
        saved.map_err(|stopped| stopped.message())?;
    }
    if args.write {
        if let Err(stopped) = plan.write() {
            return Ok(Outcome::stopped(&stopped));
        }
    }

    let mut out = String::new();
    for line in plan.proposals.iter().chain(&plan.lines).chain(&plan.notes) {
        out += &format!("{line}\n");
    }
    let mut left = report.clone();
    let is_repaired = |fault: &Finding| plan.repaired.iter().any(|link| link.is_of(fault));
    left.findings.retain(|fault| !is_repaired(fault));
    let mut trouble = String::new();
    if args.write && !plan.lines.is_empty() {
        // A new target may lack the heading that its link names.
        match look() {
            Ok(now) => left = now,
            Err(message) => {
                trouble = format!("lore: The links are changed. The check after it: {message}\n");
            }
        }
    }
    let code = match trouble.is_empty() {
        true => left.exit_code(),
        false => 2,
    };
    // The links that stay have their lines above.
    let is_open = |fault: &Finding| plan.open.iter().any(|link| link.is_of(fault));
    left.findings.retain(|fault| !is_open(fault));
    let is_shown = |line: &&str| line.starts_with("unread  ") || line.starts_with("stops   ");
    for line in left.to_text(Paths::Revealed).lines().filter(is_shown) {
        out += &format!("{line}\n");
    }
    let count = |n: usize, what: &str| match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    };
    let changed = format!(
        "{} in {}",
        count(plan.lines.len(), "link"),
        count(plan.documents(), "document")
    );
    match (plan.lines.is_empty(), args.write) {
        (false, true) => out += &format!("Changed {changed}.\n"),
        (false, false) => {
            out += &format!("Would change {changed}.\n{}", args.preview.what_next());
        }
        (true, _) if plan.open.is_empty() => out += "No link leads nowhere.\n",
        (true, true) if plan.notes.is_empty() => {
            out += "Nothing written. Name each link to change with --accept FILE:LINE=TARGET.\n";
        }
        (true, _) => out += "Nothing written.\n",
    }
    Ok(Outcome {
        stderr: trouble,
        ..Outcome::done(out, code)
    })
}
