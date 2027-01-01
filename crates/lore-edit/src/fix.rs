//! Repairs links that lead nowhere, one by one and only where the user has
//! named the place and the new target. No record is needed: each document is
//! replaced as a whole, and a link that is repaired shows it by itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use lore_core::documents::read;
use lore_core::frontmatter::Fields;
use lore_core::labels::same_name;
use lore_core::links::new_faults_in_labels;
use lore_core::privacy::hidden;
use lore_core::proposal::{broken_links, BrokenLink};
use lore_core::targets::{Kind, Lead, Page, Place, Reference, Targets, Tree};
use lore_core::unfinished::breaks_a_line;
use lore_core::walk::walk;
use lore_core::{Check, Config, Paths, Report, TreePath, CONFIG_FILE};

use crate::guard::{refuse_unfinished, way_of_codeflow};
use crate::init::in_quotes;
use crate::preview::Preview;
use crate::relocate::shown;
use crate::rewrite::Edits;
use crate::write::{self, look, Before, Replacement, Seen, Stopped};

/// So many files are named for one link.
const NAMED: usize = 5;

/// What the call asks for.
#[derive(Clone, Copy, Debug)]
pub struct Wish<'a> {
    /// The links to change, each as `FILE:LINE=TARGET`.
    pub accept: &'a [String],
    /// The call that shows these proposals, for the ones to follow.
    pub call: &'a str,
}

/// The proposals, and the changes that the user has accepted.
#[derive(Debug)]
pub struct Plan {
    changes: Vec<Replacement>,
    /// Every link that leads nowhere and stays, with what it may mean.
    pub proposals: Vec<String>,
    /// These links.
    pub open: Vec<BrokenLink>,
    /// The links that change: the accepted ones, and those that share a
    /// definition with one of them.
    pub repaired: Vec<BrokenLink>,
    /// The links that change, each as `file:line: old -> new`.
    pub lines: Vec<String>,
    /// What else the user should know.
    pub notes: Vec<String>,
    /// What was read and what is written.
    pub preview: Preview,
}

/// Works out the changes and makes none. `report` is that of `lore check` for
/// the documents that the call is about.
pub fn plan(root: &Path, settings: &Config, report: &Report, wish: &Wish) -> Result<Plan, String> {
    let unread = |e: std::io::Error| {
        format!(
            "The collection cannot be read: {}.",
            lore_core::folder::cause(e.kind())
        )
    };
    let root = root.canonicalize().map_err(unread)?;
    refuse_unfinished(&root)?;
    let walked = walk(&root);
    let tree = Tree::new(&root, &walked);
    let links = broken_links(report, &tree, &walked, settings);
    let planner = Planner {
        root: &root,
        settings,
        tree: &tree,
        targets: Targets::new(&tree, settings),
        broken_labels: (report.findings.iter())
            .filter(|f| matches!(f.code, "malformed-frontmatter" | "duplicate-field"))
            .filter(|f| f.check == Check::Frontmatter)
            .map(|f| &f.path)
            .collect(),
        links: &links,
        call: wish.call,
    };
    planner.plan(wish.accept)
}

impl Plan {
    /// The documents that change.
    pub fn documents(&self) -> usize {
        self.changes.len()
    }

    /// Writes the documents, or none if one of them cannot be written.
    pub fn write(&self) -> Result<(), Stopped> {
        self.write_with(&|_, _| Ok(()))
    }

    fn write_with(&self, before: Before) -> Result<(), Stopped> {
        write::check_write_support(write::Platform::current(), write::WriteKind::EditExisting)?;
        write::replace_with(&self.changes, before)
    }
}

struct Planner<'a> {
    root: &'a Path,
    settings: &'a Config,
    tree: &'a Tree,
    targets: Targets<'a>,
    /// The documents whose labels cannot be read.
    broken_labels: BTreeSet<&'a TreePath>,
    links: &'a [BrokenLink],
    call: &'a str,
}

impl Planner<'_> {
    fn plan(&self, accept: &[String]) -> Result<Plan, String> {
        let mut notes = Vec::new();
        // By its document, the links that change.
        let mut accepted: BTreeMap<&TreePath, Vec<&BrokenLink>> = BTreeMap::new();
        for wanted in accept {
            let fits = |link: &&BrokenLink| {
                let key = self.target_of(link).and_then(|to| key(link, to));
                key.is_some_and(|key| same_name(&key, wanted))
            };
            let fitting: Vec<&BrokenLink> = self.links.iter().filter(fits).collect();
            if fitting.is_empty() {
                notes.push(self.done_or_refused(wanted)?);
            }
            for link in fitting {
                let of_document = accepted.entry(&link.path).or_default();
                if !of_document.contains(&link) {
                    of_document.push(link);
                }
            }
        }
        let mut now = Preview::new("check --fix", self.root);
        now.reads(CONFIG_FILE, self.settings.source());
        let mut out = Plan {
            changes: Vec::new(),
            proposals: Vec::new(),
            open: Vec::new(),
            repaired: Vec::new(),
            lines: Vec::new(),
            notes,
            preview: now.clone(),
        };
        let mut labels = Vec::new();
        for (path, links) in accepted {
            let (change, new_labels) = self.change(path, &links, &mut out)?;
            now.reads(&change.seen.name, &change.seen.content);
            now.writes(&change.seen.name, Some(&change.content));
            if links.iter().any(|l| matches!(l.kind, Kind::Label(_))) {
                labels.push((path.clone(), new_labels));
            }
            out.changes.push(change);
        }
        self.check_labels(&labels)?;
        let open = self.links.iter().filter(|l| !out.repaired.contains(l));
        out.open = open.cloned().collect();
        out.proposals = out.open.iter().map(|link| self.proposal(link)).collect();
        // Two links of one line may say the same.
        out.proposals.dedup();
        out.preview = now;
        Ok(out)
    }

    /// The document at `path` with these links changed, and its labels then.
    /// Notes in `out` each link that changes.
    fn change(
        &self,
        path: &TreePath,
        links: &[&BrokenLink],
        out: &mut Plan,
    ) -> Result<(Replacement, Fields), String> {
        let seen = self.see(path)?;
        let name = &seen.name;
        let again = || {
            format!("{name} changed while Lore was reading. Nothing written. Run the same command again.")
        };
        let content = std::str::from_utf8(&seen.content).map_err(|_| again())?;
        let page = Page::read(content);
        let from = Place::Inside(path.clone());
        let mut edits = Edits::default();
        // Several links may use one definition, and then all of them change.
        let mut definitions = BTreeMap::new();
        for link in links {
            let mut found = page.references.iter().filter(|r| link.is(r)).peekable();
            found.peek().ok_or_else(again)?;
            for reference in found {
                let to = Place::inside(self.target_of(link).unwrap_or_default());
                let new = self.targets.written(&from, reference, content, &to);
                let new = new.ok_or_else(|| {
                    let what = shown(link.kind, &link.target);
                    format!(
                        "{name}:{}: Lore has no safe form for the new target of {what}. Nothing \
                         written. Correct it by hand.",
                        link.line
                    )
                })?;
                edits.add(reference, &new);
                definitions.insert(written_at(reference), (new, to));
            }
        }
        let mut leads = Vec::with_capacity(page.references.len());
        for reference in &page.references {
            let lead = match definitions.get(&written_at(reference)) {
                Some((new, to)) => {
                    let old = reference.bytes.clone().and_then(|bytes| content.get(bytes));
                    let old = shown(reference.kind, old.unwrap_or(&reference.target));
                    let new = shown(reference.kind, new);
                    let line = format!("{name}:{}: {old} -> {new}", reference.line);
                    out.lines.push(line);
                    let of_page = self.links.iter().filter(|link| link.path == *path);
                    out.repaired
                        .extend(of_page.filter(|link| link.is(reference)).cloned());
                    Lead::To(to.clone())
                }
                None => self.targets.lead(&from, reference),
            };
            leads.push((reference.line, lead));
        }
        let lead = |reference: &_| self.targets.lead(&from, reference);
        let new = edits.apply(name, content, &leads, &lead)?;
        let limit = self.settings.max_file_bytes;
        if new.len() as u64 > limit {
            return Err(format!(
                "{name} would be larger than {limit} bytes. Nothing written. Raise \
                 max_file_bytes in lore.yaml."
            ));
        }
        let labels = Page::read(&new).labels;
        let content = new.into_bytes();
        Ok((Replacement { seen, content }, labels))
    }

    fn see(&self, path: &TreePath) -> Result<Seen, String> {
        let name = path.display();
        let seen = look(self.root, &self.root.join(&*name));
        seen.map_err(|stopped| stopped.message())
    }

    /// Fails if a label that names another file now would be a new fault: two
    /// notes for one file, or documents that replace each other in a circle.
    fn check_labels(&self, new: &[(TreePath, Fields)]) -> Result<(), String> {
        if new.is_empty() {
            return Ok(());
        }
        let all = read(self.root, self.settings).map_err(|e| e.to_string())?;
        let faults = new_faults_in_labels(self.root, self.settings, &all.documents, new);
        let Some(fault) = faults.first() else {
            return Ok(());
        };
        let line = fault.line.map_or(String::new(), |line| format!(":{line}"));
        Err(format!(
            "{}{line}: {} Nothing written.",
            name_shown(&fault.path.display()),
            fault.sentence(Paths::Revealed)
        ))
    }

    /// The one file that Lore may lead this link to, if the user says so.
    fn target_of<'l>(&self, link: &'l BrokenLink) -> Option<&'l str> {
        match link.candidates.as_slice() {
            [one] if self.locked(link).is_none() => Some(one),
            _ => None,
        }
    }

    /// Why Lore writes nothing into the document of this link.
    fn locked(&self, link: &BrokenLink) -> Option<Locked> {
        let Some(name) = link.path.as_str() else {
            return Some(Locked::Name);
        };
        let full = self.root.join(name);
        if let Some(owner) = self.settings.owner_of(name) {
            Some(Locked::Record(owner))
        } else if way_of_codeflow(&full, &full).is_some() {
            Some(Locked::Record("CodeFlow"))
        } else if self.broken_labels.contains(&link.path) {
            Some(Locked::Labels)
        } else {
            None
        }
    }

    fn proposal(&self, link: &BrokenLink) -> String {
        let place = format!("{}:{}", name_shown(&link.path.display()), link.line);
        let what = shown(link.kind, &link.target);
        if link.is_website {
            return format!(
                "{place}: {what} not found. It is the address of a website. Correct it by hand."
            );
        }
        let count = link.candidates.len();
        let mut names: Vec<String> = link.candidates.iter().map(|n| name_shown(n)).collect();
        let more = match names.len().saturating_sub(NAMED) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        names.truncate(NAMED);
        let names = format!("{}{more}", names.join(", "));
        if let (Some(Locked::Record(owner)), true) = (self.locked(link), count > 0) {
            return format!("{place} belongs to {owner}. Proposed: {names}. Not changed.");
        }
        match count {
            0 => format!("{place}: {what} not found. No file fits."),
            1 => {
                let next = match (self.locked(link), key(link, &link.candidates[0])) {
                    (Some(Locked::Labels), _) => {
                        "Its labels cannot be read. Repair them first.".to_string()
                    }
                    (None, Some(key)) => {
                        format!(
                            "Repair with: {} --accept {} --write",
                            self.call,
                            quoted(&key)
                        )
                    }
                    _ => "Correct it by hand.".to_string(),
                };
                format!("{place}: {what} not found. Candidate: {names}. {next}")
            }
            _ => format!("{place}: {what} not found. {count} files fit: {names}."),
        }
    }

    /// Says that a link was changed before, by a call that stopped later. Any
    /// other `wanted` that fits no proposal is refused.
    fn done_or_refused(&self, wanted: &str) -> Result<String, String> {
        let Some((file, line, target)) = parts(wanted) else {
            return Err(format!(
                "--accept needs FILE:LINE=TARGET, as {} shows it. Nothing written.",
                self.call
            ));
        };
        let place = format!("{}:{line}", name_shown(file));
        let of_line = |link: &&BrokenLink| {
            link.line == line && link.path.as_str().is_some_and(|path| same_name(path, file))
        };
        let of_line: Vec<&BrokenLink> = self.links.iter().filter(of_line).collect();
        let may_mean = |link: &&&BrokenLink| {
            let mut candidates = link.candidates.iter();
            candidates.any(|candidate| same_name(candidate, target))
        };
        if let Some(link) = of_line.iter().find(may_mean) {
            let cause = self.proposal(link);
            let next = match link.candidates.len() {
                1 => "",
                _ => " Correct it by hand.",
            };
            return Err(format!("{cause}{next} Nothing written."));
        }
        let mut files = self.tree.files().filter_map(TreePath::as_str);
        let page = files.find(|path| same_name(path, file));
        let seen = page.and_then(|path| self.see(&TreePath::from(path)).ok());
        let is_done = seen.is_some_and(|seen| {
            let page = Page::read(&String::from_utf8_lossy(&seen.content));
            let from = Place::Inside(seen.path.clone());
            let mut on_line = page.references.iter().filter(|r| r.line == line);
            on_line.any(|r| match self.targets.lead(&from, r) {
                Lead::To(Place::Inside(to)) => to.as_str().is_some_and(|to| same_name(to, target)),
                _ => false,
            })
        });
        if is_done {
            return Ok(format!("{place} leads to {} already.", name_shown(target)));
        }
        Err(format!(
            "{place} has no broken link that Lore would lead to {}. Nothing written. See the \
             proposals with: {}",
            name_shown(target),
            self.call
        ))
    }
}

/// What two references have in common that change together: the first byte of
/// their address, or the label and the path in it.
fn written_at(reference: &Reference) -> (Option<usize>, &str, &str) {
    match reference.kind {
        Kind::Label(label) => (None, label, &reference.target),
        _ => (reference.bytes.as_ref().map(|bytes| bytes.start), "", ""),
    }
}

/// Why a document stays as it is.
enum Locked {
    /// Another program writes it.
    Record(&'static str),
    Labels,
    /// Its name is not UTF-8, so no call can hold it.
    Name,
}

/// `FILE:LINE=TARGET` for the link, unless a call cannot or must not hold it.
fn key(link: &BrokenLink, target: &str) -> Option<String> {
    let key = format!("{}:{}={target}", link.path.as_str()?, link.line);
    let is_shown = !key.contains(breaks_a_line)
        && hidden(link.path.as_str()?) == link.path.as_str()?
        && hidden(target) == target;
    is_shown.then_some(key)
}

/// The three parts of `FILE:LINE=TARGET`. A name may hold a `=` too.
fn parts(wanted: &str) -> Option<(&str, usize, &str)> {
    wanted.match_indices('=').find_map(|(at, _)| {
        let (file, line) = wanted[..at].rsplit_once(':')?;
        let target = &wanted[at + 1..];
        let line = line.parse().ok()?;
        (!file.is_empty() && !target.is_empty()).then_some((file, line, target))
    })
}

/// `FILE:LINE=TARGET` as a shell reads it.
fn quoted(key: &str) -> String {
    match in_quotes(&key.replace([':', '='], "")) {
        plain if !plain.starts_with('\'') => key.to_string(),
        _ => in_quotes(key),
    }
}

/// A name in a message: without a private value, and on one line.
pub fn name_shown(name: &str) -> String {
    let name = hidden(name);
    match name.contains(breaks_a_line) {
        true => name.escape_debug().to_string(),
        false => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::Step;
    use lore_core::{check, load_config, Date};
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::{fs, io};

    const NAMES: [&str; 2] = ["guides/a.md", "guides/b.md"];

    /// A collection with one broken link in each of two documents.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("lore-fix-{name}-{}-{n}", std::process::id());
            let root = std::env::temp_dir().join(name);
            fs::create_dir(&root).unwrap(); // fails if the folder exists
            let scratch = Scratch(root.canonicalize().unwrap());
            fs::create_dir(scratch.0.join("guides")).unwrap();
            let settings = "types: {guide: {folder: guides}}\nlabels: {type: {form: word}}\n";
            fs::write(scratch.0.join(CONFIG_FILE), settings).unwrap();
            fs::write(scratch.0.join("car.md"), "# Car\n").unwrap();
            for name in NAMES {
                fs::write(scratch.0.join(name), "[a](car.md) text\n").unwrap();
            }
            scratch
        }

        fn plan(&self) -> Plan {
            let settings = load_config(&self.0.join(CONFIG_FILE)).unwrap();
            let report = check(&self.0, &settings, Date::today_utc()).unwrap();
            let accept = NAMES.map(|name| format!("{name}:1=car.md"));
            let wish = Wish {
                accept: &accept,
                call: "lore check --fix",
            };
            plan(&self.0, &settings, &report, &wish).unwrap()
        }

        fn texts(&self) -> [String; 2] {
            NAMES.map(|name| fs::read_to_string(self.0.join(name)).unwrap())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const OLD: &str = "[a](car.md) text\n";
    const NEW: &str = "[a](../car.md) text\n";

    #[test]
    fn check_6_a_step_that_fails_leaves_whole_documents_and_the_same_call_finishes() {
        let mut stops = 0;
        for at in 0.. {
            let scratch = Scratch::new("step");
            let step = Cell::new(0);
            let fail = |_: Step, _: &str| {
                step.set(step.get() + 1);
                match step.get() == at + 1 {
                    true => Err(io::Error::other("no")),
                    false => Ok(()),
                }
            };
            let result = scratch.plan().write_with(&fail);
            for text in scratch.texts() {
                assert!(text == OLD || text == NEW, "step {at}: {text}");
            }
            if step.get() <= at {
                assert!(result.is_ok());
                break;
            }
            stops += usize::from(result.is_err());
            scratch.plan().write().unwrap();
            assert_eq!(scratch.texts(), [NEW, NEW], "step {at}");
        }
        assert!(stops >= 6, "only {stops} steps stopped the run");
    }

    #[test]
    fn g6_a_document_that_changes_after_the_plan_is_kept() {
        let scratch = Scratch::new("changed");
        let plan = scratch.plan();
        fs::write(scratch.0.join(NAMES[1]), "mine\n").unwrap();
        let stopped = plan.write().unwrap_err();
        assert!(stopped.message().contains("Nothing written."));
        assert_eq!(scratch.texts(), [OLD, "mine\n"]);
    }
}
