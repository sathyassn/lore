//! Puts a ready set, the rules for agents and the folders of the types into a
//! folder. Whatever is there already stays. A record beside `lore.yaml` holds
//! what is still to be written, so that a stopped run can be finished.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use lore_core::folder::{
    cause, format_limit, read_bounded, read_path_bounded, Folder, NotOpened, ReadBounded,
    MAX_CONFIG_BYTES, MAX_CONTROL_BYTES, MAX_OUTPUT_BYTES,
};
use lore_core::index::is_generated;
pub use lore_core::layers::{set, Set, SETS};
use lore_core::privacy::show_native_path;
pub use lore_core::unfinished::in_quotes;
use lore_core::unfinished::UNFINISHED;
use lore_core::{Config, Paths, CONFIG_FILE};

use crate::preview::Preview;
use crate::record::Record;
use crate::write::{self, Replacement, Seen, Stopped};

/// The text of `lore.yaml` in a new collection with this set. The set for
/// CodeFlow changes with it, so a project names it and holds no copy.
fn settings_for(set: &Set) -> String {
    match set.name {
        CODEFLOW => format!("extends: {CODEFLOW}\n"),
        _ => set.settings.to_string(),
    }
}

pub(crate) const CODEFLOW: &str = "codeflow";

/// The file at the top of a project that CodeFlow manages.
const PROJECT: &str = ".codeflow/project.toml";

/// The skill, and where Claude and Codex look for it.
const SKILL: &str = include_str!("../../../integrations/skill/SKILL.md");
pub const SKILL_FILES: [&str; 2] = [
    ".claude/skills/lore/SKILL.md",
    ".agents/skills/lore/SKILL.md",
];

const AGENTS: &str = "AGENTS.md";
const IGNORE: &str = ".gitignore";
const INDEX: &str = "index.md";

/// The repository that `folder` lies in.
pub fn repository(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|dir| dir.join(".git").exists())
}

/// Whether CodeFlow keeps the rules and records of the project.
pub fn is_codeflow(folder: &Path) -> bool {
    let top = repository(folder).unwrap_or(folder);
    folder
        .ancestors()
        .take_while(|dir| dir.starts_with(top))
        .any(|dir| dir.join(PROJECT).is_file())
}

/// What one part of the setup is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Folder,
    File(String),
    /// One more line at the end of a file, which is made if it is missing.
    Line(String),
}

/// One file, folder or line of the setup.
#[derive(Clone, Debug)]
pub struct Part {
    /// Its path from the folder of the collection. That of the repository's
    /// `AGENTS.md` may begin with `../`.
    pub path: String,
    pub content: Content,
    /// What there is to say if it is there already and stays as it is.
    pub kept: Option<String>,
    /// The folder that the write must stay in, and the path from there.
    base: PathBuf,
    name: String,
    /// The file that gets a line, as it was when the setup was worked out.
    seen: Option<Seen>,
}

/// Everything that a run has to do.
#[derive(Debug)]
pub struct Setup {
    pub root: PathBuf,
    pub set: &'static Set,
    pub parts: Vec<Part>,
    /// What else the user should know.
    pub notes: Vec<String>,
    /// The record of a run that stopped.
    pub stopped: Option<Record>,
}

/// Works out the setup of the folder `root` with `set`, and changes nothing.
/// With the record of a stopped run only what that run left open is a part. If
/// the folder was moved since, the lines are looked at again, because the one
/// in `AGENTS.md` names the folder.
pub fn plan(root: &Path, set: &'static Set, stopped: Option<Record>) -> Result<Setup, String> {
    let mut notes = Vec::new();
    let mut parts = wanted(root, set, &mut notes)?;
    let is_moved = stopped.as_ref().is_some_and(|record| !record.is_of(root));
    let is_again = |part: &Part| is_moved && matches!(part.content, Content::Line(_));
    if let Some(record) = &stopped {
        fits(root, set, record).map_err(|cause| {
            format!(
                "{UNFINISHED} {cause}. Nothing written. Look at it. To begin anew, remove it and \
                 run again."
            )
        })?;
        for write in &record.writes {
            let path = &write.path;
            // Only a path that this run would write itself is looked for.
            let part = parts.iter().find(|part| part.path == *path);
            if part.is_some_and(is_again) {
                continue;
            }
            let is_part = part.is_some();
            if !is_part && !write.is_written {
                notes.push(format!(
                    "{path} does not belong to the setup any more. Left out."
                ));
            } else if is_part && write.is_written && is_missing(root, path) {
                notes.push(format!(
                    "{path} was removed since the stop. It is not written again."
                ));
            }
        }
        for Part { path, .. } in parts.iter().filter(|part| !is_again(part)) {
            let is_named = record.writes.iter().any(|write| write.path == *path);
            if !is_named && is_missing(root, path) {
                notes.push(format!(
                    "{path} is missing and the stopped run did not mean to write it. It is not \
                     written."
                ));
            }
        }
        parts.retain(|part| record.is_open(&part.path) || is_again(part));
    }
    for part in &mut parts {
        part.look()?;
        if is_moved && part.name == AGENTS && part.seen.is_some() {
            notes.push(format!(
                "{} may still name the old folder. Look at it.",
                part.path
            ));
        }
    }
    Ok(Setup {
        root: root.to_path_buf(),
        set,
        parts,
        notes,
        stopped,
    })
}

fn is_missing(root: &Path, path: &str) -> bool {
    root.join(path).symlink_metadata().is_err()
}

/// Whether the record can be one of `lore init` with this set in the folder
/// `root`. A person may have edited it, so no path in it is trusted: each must
/// be one that such a run writes, whatever has changed around it since.
fn fits(root: &Path, set: &Set, record: &Record) -> Result<(), String> {
    let folders = folders_of(set)?;
    let is_own = |path: &str| {
        path == CONFIG_FILE
            || path == IGNORE
            || path.trim_start_matches("../") == AGENTS
            || SKILL_FILES.contains(&path)
            || folders.iter().any(|folder| folder == path)
    };
    if !record.writes.iter().all(|write| is_own(&write.path)) {
        return Err("holds a path that this init does not write".to_string());
    }
    let settings = record.writes.iter().find(|w| w.path == CONFIG_FILE);
    match settings {
        None => Err(format!("does not name {CONFIG_FILE}")),
        Some(write) if write.is_written && is_missing(root, CONFIG_FILE) => Err(format!(
            "says that {CONFIG_FILE} is written, but it is gone"
        )),
        Some(_) => Ok(()),
    }
}

/// The folders of the types in a set, each with `/` at its end. Those that
/// belong to another program are for that program to make.
fn folders_of(set: &Set) -> Result<Vec<String>, String> {
    let settings = Config::parse(set.settings)
        .map_err(|e| format!("The set {} has a fault: {e}. Please report this.", set.name))?;
    let mut folders = Vec::new();
    for folder in settings
        .types
        .iter()
        .filter(|rule| rule.owner.is_none())
        .filter_map(|rule| rule.folder.as_ref())
    {
        let path = format!("{folder}/");
        if !folders.contains(&path) {
            folders.push(path);
        }
    }
    Ok(folders)
}

fn wanted(root: &Path, set: &'static Set, notes: &mut Vec<String>) -> Result<Vec<Part>, String> {
    let part = |path: &str, content: Content| Part {
        path: path.to_string(),
        content,
        kept: None,
        base: root.to_path_buf(),
        name: path.to_string(),
        seen: None,
    };
    let mut parts = vec![part(CONFIG_FILE, Content::File(settings_for(set)))];
    if is_codeflow(root) {
        if set.name == CODEFLOW && !root.join(PROJECT).is_file() {
            notes.push(format!(
                "The set {CODEFLOW} counts every path from the top of the project. Make the \
                 collection there, or write the paths anew in {CONFIG_FILE}: the folders of the \
                 types, and under without_labels the pages without labels, such as \
                 decisions/template.md."
            ));
        }
        return Ok(parts);
    }
    let folders = folders_of(set)?;
    parts.extend(folders.iter().map(|path| part(path, Content::Folder)));
    let repository = repository(root);
    if repository.is_some() {
        let index = content_of(&root.join(INDEX), MAX_OUTPUT_BYTES);
        let is_by_hand = match index {
            Ok(content) => !is_generated(&content),
            Err(ContentError::TooLarge(_)) => true,
            Err(ContentError::NotOpened(_)) => false,
        };
        if is_by_hand {
            notes.push(format!(
                "{INDEX} was written by hand and stays in Git: no line in {IGNORE}."
            ));
        } else {
            // With a slash in front, Git leaves out this one file and not
            // every index.md of the collection.
            parts.push(part(IGNORE, Content::Line(format!("/{INDEX}"))));
        }
    }
    let top = repository.unwrap_or(root);
    let inside = root.strip_prefix(top).unwrap_or(Path::new(""));
    let names: Vec<_> = inside.iter().map(|name| name.to_string_lossy()).collect();
    parts.push(Part {
        path: format!("{}{AGENTS}", "../".repeat(names.len())),
        content: Content::Line(line_for_agents(&names.join("/"))),
        kept: None,
        base: top.to_path_buf(),
        name: AGENTS.to_string(),
        seen: None,
    });
    for file in SKILL_FILES {
        parts.push(part(file, Content::File(SKILL.to_string())));
    }
    Ok(parts)
}

/// The line in `AGENTS.md`. `folder` is the collection as seen from there. As
/// an entry of a list it never becomes a part of the text above it.
fn line_for_agents(folder: &str) -> String {
    let skill = SKILL_FILES[1];
    if folder.is_empty() {
        format!(
            "- The documents here are kept with Lore. Read `{skill}` before you write or change \
             one, and run `lore check` afterwards."
        )
    } else {
        // A name with a hyphen in front would be read as an option.
        let start = if folder.starts_with('-') { "./" } else { "" };
        format!(
            "- The documents in {} are kept with Lore. Read {} before you write or change one, \
             and run {} afterwards.",
            as_code(&format!("{folder}/")),
            as_code(&format!("{folder}/{skill}")),
            as_code(&format!(
                "lore check {}",
                in_quotes(&format!("{start}{folder}"))
            )),
        )
    }
}

/// The text as code in Markdown, also if it holds a backtick.
fn as_code(text: &str) -> String {
    let mut fence = "`".to_string();
    while text.contains(&fence) {
        fence.push('`');
    }
    let space = if fence.len() > 1 { " " } else { "" };
    format!("{fence}{space}{text}{space}{fence}")
}

enum ContentError {
    NotOpened(NotOpened),
    TooLarge(u64),
}

/// The content of the file at `path`, bounded by `limit` bytes. A link that
/// stands there already may lead to it.
fn content_of(path: &Path, limit: u64) -> Result<Vec<u8>, ContentError> {
    let real = path
        .canonicalize()
        .map_err(|e| ContentError::NotOpened(NotOpened::Unreadable(e)))?;
    let (Some(folder), Some(name)) = (real.parent(), real.file_name()) else {
        return Err(ContentError::NotOpened(NotOpened::NoFile));
    };
    let file = Folder::open(folder)
        .and_then(|folder| folder.file(Path::new(name)))
        .map_err(ContentError::NotOpened)?;
    read_bounded(&file, limit).map_err(|e| match e {
        ReadBounded::NotRegular => ContentError::NotOpened(NotOpened::NoFile),
        ReadBounded::TooLarge { limit, .. } => ContentError::TooLarge(limit),
        ReadBounded::Io(e) => ContentError::NotOpened(NotOpened::Unreadable(e)),
    })
}

impl Part {
    /// Finds out whether the part is there. Fails if it cannot be written.
    fn look(&mut self) -> Result<(), String> {
        if let Some(name) = self.no_folder_on_the_way() {
            return Err(format!(
                "{name} is not a folder. Nothing written. Give it another name, then run again."
            ));
        }
        let path = &self.path;
        let place = self.base.join(&self.name);
        let there = match &self.content {
            Content::Folder => {
                self.other_spelling()?;
                if !place.is_dir() {
                    if place.symlink_metadata().is_ok() {
                        let name = path.trim_end_matches('/');
                        return Err(format!(
                            "{name} is not a folder. Nothing written. Give it another name, then \
                             run again."
                        ));
                    }
                    None
                } else {
                    // It may be a link to a folder.
                    let place = place.canonicalize().unwrap_or(place);
                    let files = lore_core::walk::walk(&place).files.len();
                    let s = if files == 1 { "" } else { "s" };
                    Some(format!("{path} exists, kept ({files} file{s})."))
                }
            }
            Content::File(_) => {
                let is_there = place.symlink_metadata().is_ok();
                is_there.then(|| format!("{path} exists, kept."))
            }
            Content::Line(line) => {
                let text = self.text()?.unwrap_or_default();
                // A byte order mark is no part of the first line.
                let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
                // Without the slash it names this file too.
                let is_same = |found: &str| {
                    let found = found.trim();
                    found == line || (self.name == IGNORE && found == INDEX)
                };
                let is_there = text.lines().any(is_same);
                if !is_there && fs::metadata(&place).is_ok_and(|m| m.permissions().readonly()) {
                    return Err(format!(
                        "{path} is read-only. Nothing written. Make it writable or leave it out."
                    ));
                }
                if !is_there && place.symlink_metadata().is_ok() {
                    let seen = write::look(&self.base, &place);
                    self.seen = Some(seen.map_err(|stopped| stopped.message())?);
                }
                is_there.then(|| format!("{path}: the line is there."))
            }
        };
        self.kept = there;
        if self.kept.is_none() && !matches!(self.content, Content::Folder) {
            let limit = self.read_limit();
            if self.new_content().len() as u64 > limit {
                return Err(format!(
                    "{} would be larger than {}. Nothing written.",
                    self.path,
                    format_limit(limit)
                ));
            }
        }
        Ok(())
    }

    /// Whether this part updates `AGENTS.md`.
    pub fn is_agents(&self) -> bool {
        self.name == AGENTS
    }

    fn read_limit(&self) -> u64 {
        if self.name == CONFIG_FILE {
            MAX_CONFIG_BYTES
        } else {
            MAX_CONTROL_BYTES
        }
    }

    /// Refuses a folder that is there in other capitals: on many disks the two
    /// are one.
    fn other_spelling(&self) -> Result<(), String> {
        let mut folder = self.base.clone();
        for name in Path::new(&self.name) {
            if let Some((other, _)) = write::other_spelling(&folder, name) {
                return Err(format!(
                    "{} exists as {other}. Nothing written. Give it the name {}, then run again.",
                    self.path,
                    name.to_string_lossy()
                ));
            }
            folder.push(name);
        }
        Ok(())
    }

    /// The text of the file that gets a line, if there is one.
    fn text(&self) -> Result<Option<String>, String> {
        let path = &self.path;
        let unread = |e: io::Error| {
            format!(
                "{path} cannot be read: {}. Nothing written.",
                cause(e.kind())
            )
        };
        match content_of(&self.base.join(&self.name), MAX_CONTROL_BYTES) {
            Ok(content) => String::from_utf8(content)
                .map(Some)
                .map_err(|_| format!("{path}: not UTF-8. Nothing written. Save it as UTF-8.")),
            Err(ContentError::NotOpened(NotOpened::Unreadable(e)))
                if e.kind() == ErrorKind::NotFound =>
            {
                Ok(None)
            }
            Err(ContentError::NotOpened(NotOpened::Unreadable(e))) => Err(unread(e)),
            Err(ContentError::NotOpened(NotOpened::NoFile)) => {
                Err(format!("{path} is not a regular file. Nothing written."))
            }
            Err(ContentError::NotOpened(NotOpened::Exchanged)) => Err(format!(
                "{path} changed while it was read. Nothing written. Run again."
            )),
            Err(ContentError::TooLarge(limit)) => Err(format!(
                "{path} is larger than {}. Nothing written.",
                format_limit(limit)
            )),
        }
    }

    /// The first name on the way to the part that is there but is no folder,
    /// as the user sees it. A link to a folder counts as the folder.
    fn no_folder_on_the_way(&self) -> Option<String> {
        let start = self.path.strip_suffix(&self.name).unwrap_or("");
        let mut on_the_way = PathBuf::new();
        for name in Path::new(&self.name).parent()?.iter() {
            on_the_way.push(name);
            let place = self.base.join(&on_the_way);
            let is_no_folder = match fs::metadata(&place) {
                Ok(meta) => !meta.is_dir(),
                // A link that leads nowhere.
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    if place.symlink_metadata().is_err() {
                        return None;
                    }
                    true
                }
                Err(_) => return None,
            };
            if is_no_folder {
                return Some(format!("{start}{}", on_the_way.display()));
            }
        }
        None
    }

    /// Finds out, before the first write, whether this one will work.
    fn may_be_written(&self) -> Result<(), Stopped> {
        if !matches!(self.content, Content::Folder) {
            let limit = self.read_limit();
            if self.new_content().len() as u64 > limit {
                return Err(Stopped {
                    cause: format!(
                        "{} would be larger than {}.",
                        self.path,
                        format_limit(limit)
                    ),
                    next: "Shorten it, then run again.".to_string(),
                    done: Vec::new(),
                    left: Vec::new(),
                    kept_aside: false,
                });
            }
        }
        if let Some(name) = self.no_folder_on_the_way() {
            return Err(Stopped {
                cause: format!("{name} is not a folder."),
                next: "Give it another name, then run again.".to_string(),
                done: Vec::new(),
                left: Vec::new(),
                kept_aside: false,
            });
        }
        if let Some(seen) = &self.seen {
            write::may_replace(seen)?;
        }
        let mut folder = Path::new(&self.name).parent().unwrap_or(Path::new(""));
        while !self.base.join(folder).is_dir() {
            folder = folder.parent().unwrap_or(Path::new(""));
        }
        write::may_write_into(&self.base, folder)
    }

    /// The whole new content of the file. A folder has none.
    fn new_content(&self) -> Vec<u8> {
        match &self.content {
            Content::Folder => Vec::new(),
            Content::File(text) => text.clone().into_bytes(),
            Content::Line(line) => {
                let old = self.seen.as_ref().map(|seen| &*seen.content);
                with_line(old.unwrap_or_default(), line)
            }
        }
    }

    /// Fails if the file is another one than when the setup was worked out.
    fn write(&self) -> Result<(), Stopped> {
        let name = Path::new(&self.name);
        match &self.seen {
            _ if self.content == Content::Folder => write::make_folder(&self.base, name),
            None => write::create(&self.base, name, &self.new_content()),
            Some(seen) => write::replace(&[Replacement {
                seen: seen.clone(),
                content: self.new_content(),
            }]),
        }
    }
}

/// The text with one more line, which ends as the other lines do.
fn with_line(text: &[u8], line: &str) -> Vec<u8> {
    let has_windows_ends = text.windows(2).any(|two| two == b"\r\n");
    let end = if has_windows_ends { "\r\n" } else { "\n" };
    let mut new = text.to_vec();
    let is_open = !text.is_empty() && !text.ends_with(b"\n") && text != "\u{feff}".as_bytes();
    if is_open {
        new.extend_from_slice(end.as_bytes());
    }
    new.extend_from_slice(line.as_bytes());
    new.extend_from_slice(end.as_bytes());
    new
}

impl Setup {
    /// The parts that are to be written.
    pub fn missing(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(|part| part.kept.is_none())
    }

    /// What was read and what would be written.
    pub fn preview(&self) -> Preview {
        let mut preview = Preview::new("init", &self.root);
        for part in self.missing() {
            if let Some(seen) = &part.seen {
                preview.reads(&part.path, &seen.content);
            }
            preview.writes(&part.path, Some(&part.new_content()));
        }
        preview
    }

    /// Writes all that is missing. `call` is the call that finishes the run if
    /// it stops.
    pub fn write(&self, call: &str) -> Result<(), Stopped> {
        self.write_while(call, &mut || true)
    }

    /// [`Setup::write`], but asks `goes_on` after every single write, its own
    /// record included, and ends at once at the first no, as if the program
    /// had been stopped there. For tests.
    pub fn write_while(
        &self,
        call: &str,
        goes_on: &mut dyn FnMut() -> bool,
    ) -> Result<(), Stopped> {
        write::check_write_support(write::Platform::current(), write::WriteKind::EditExisting)?;
        write::may_write_into(&self.root, Path::new(""))?;
        for part in self.missing() {
            part.may_be_written()?;
        }
        let mut cut = || {
            let stopped = Stopped {
                cause: "Stopped.".to_string(),
                next: String::new(),
                done: Vec::new(),
                left: Vec::new(),
                kept_aside: false,
            };
            if goes_on() {
                Ok(())
            } else {
                Err(stopped)
            }
        };
        let mut record = match &self.stopped {
            Some(record) => {
                let mut record = record.clone();
                record.call = call.to_string();
                record
            }
            None => {
                let paths = self.missing().map(|part| part.path.clone()).collect();
                let record = Record::new("init", &[self.set.name], call.to_string(), paths);
                record.begin(&self.root)?;
                cut()?;
                record
            }
        };
        let missing: Vec<&Part> = self.missing().collect();
        let names = |parts: &[&Part]| parts.iter().map(|part| part.path.clone()).collect();
        let stop = |done: usize, stopped: Stopped| Stopped {
            cause: stopped.cause,
            next: if done == 0 && self.stopped.is_none() {
                "Then run again.".to_string()
            } else {
                "Run the same command again to finish.".to_string()
            },
            done: names(&missing[..done]),
            left: names(&missing[done..]),
            kept_aside: stopped.kept_aside,
        };
        for (n, part) in missing.iter().enumerate() {
            if let Err(stopped) = part.write() {
                // A run that has written nothing leaves no record.
                if n == 0 && self.stopped.is_none() {
                    let _ = Record::end(&self.root);
                }
                return Err(stop(n, stopped));
            }
            cut()?;
            let marked = record.mark(&self.root, &part.path);
            marked.map_err(|stopped| stop(n + 1, stopped))?;
            cut()?;
        }
        Record::end(&self.root).map_err(|stopped| stop(missing.len(), stopped))?;
        cut()
    }
}

/// What stands between a commit and the documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hook {
    /// The folder lies in no repository.
    NoGit,
    /// There is no hook yet. It would be the file of this name.
    Missing(String),
    /// Somebody else's hook, which does not call Lore.
    Other,
    CallsLore,
    /// The hook calls Lore, but Git does not run it: it may not be run. It is
    /// the file of this name.
    NotRunnable(String),
}

/// Looks at the hook before a commit. Lore only names it and never writes it.
pub fn hook(root: &Path) -> Hook {
    let Some(top) = repository(root) else {
        return Hook::NoGit;
    };
    let file = hooks_folder(top).join("pre-commit");
    let shown = || {
        let shown = file.strip_prefix(top).unwrap_or(&file);
        show_native_path(Paths::Revealed, shown)
    };
    match read_path_bounded(&file, MAX_CONTROL_BYTES) {
        Ok(text) if calls_lore(&String::from_utf8_lossy(&text)) => {
            if may_run(&file) {
                Hook::CallsLore
            } else {
                Hook::NotRunnable(shown())
            }
        }
        Err(ReadBounded::Io(e)) if e.kind() == ErrorKind::NotFound => Hook::Missing(shown()),
        _ => Hook::Other,
    }
}

/// Whether Git may run the hook `file`: on Unix only one that may be executed.
fn may_run(file: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(file).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        file.is_file()
    }
}

/// Whether a line of the hook that is no comment holds the call.
fn calls_lore(hook: &str) -> bool {
    let mut lines = hook.lines().map(str::trim_start);
    lines.any(|line| !line.starts_with('#') && line.contains("lore check"))
}

/// Where Git looks for the hooks of the repository `top`. Settings outside the
/// repository are not read.
fn hooks_folder(top: &Path) -> PathBuf {
    let read_small = |path: &Path| {
        read_path_bounded(path, MAX_CONTROL_BYTES)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    };
    let mut git = top.join(".git");
    // A further working folder has a file here that names its own folder, and
    // that names the one it shares with the others.
    if let Some(text) = read_small(&git) {
        if let Some(folder) = text.trim().strip_prefix("gitdir:") {
            git = top.join(folder.trim());
        }
    }
    if let Some(shared) = read_small(&git.join("commondir")) {
        git = git.join(shared.trim());
    }
    let config = read_small(&git.join("config")).unwrap_or_default();
    match named_hooks_folder(&config) {
        Some(folder) => top.join(folder),
        None => git.join("hooks"),
    }
}

/// The value of `core.hooksPath` in a settings file of Git.
fn named_hooks_folder(config: &str) -> Option<&str> {
    let mut is_core = false;
    let mut found = None;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            is_core = line.eq_ignore_ascii_case("[core]");
        } else if let Some((key, value)) = line.split_once('=') {
            if is_core && key.trim().eq_ignore_ascii_case("hookspath") {
                found = Some(value.trim().trim_matches('"'));
            }
        }
    }
    found.filter(|folder| !folder.is_empty())
}

/// Whether the collection's path inside its repository holds a segment that
/// [`show_native_path`] hides (such as an email address or a percent-encoded
/// private folder name).
pub fn folder_has_hidden(root: &Path) -> bool {
    let top = repository(root).unwrap_or(root);
    let inside = root.strip_prefix(top).unwrap_or(Path::new(""));
    if inside.as_os_str().is_empty() {
        return false;
    }
    let raw: String = inside
        .iter()
        .map(|part| part.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    show_native_path(Paths::Revealed, Path::new(&raw)) != raw
}

/// Like [`hook_line`], but returns `None` when the collection's relative path
/// inside its repository holds a hidden private segment so callers never print
/// an unmasked path or a broken `[hidden]` shell command to copy.
pub fn hook_line_shown(root: &Path) -> Option<String> {
    (!folder_has_hidden(root)).then(|| hook_line(root))
}

/// The line that a hook needs. Git starts a hook at the top of the repository.
/// Lore looks for the collection from the current folder upwards and takes the
/// names as seen from there, so the line goes into the collection first. It
/// calls Lore only if a file in there changed.
pub fn hook_line(root: &Path) -> String {
    let top = repository(root).unwrap_or(root);
    let inside = root.strip_prefix(top).unwrap_or(Path::new(""));
    let folder = inside.to_string_lossy();
    let (only, check, call) = if folder.is_empty() {
        let plain = |run: &str| format!("xargs -0 {run}");
        (String::new(), plain(SAME_AS_STAGED), plain(CHECK))
    } else {
        // With `./` in front no name is an option, and the folders that the
        // variable CDPATH names are not searched. Emptied, it has no effect
        // in any shell.
        let place = in_quotes(&format!("./{folder}"));
        let there = |run: &str| format!("(CDPATH= cd -- {place} && xargs -0 {run})");
        let only = format!(" --relative={}/", in_quotes(&folder));
        (only, there(SAME_AS_STAGED), there(CHECK))
    };
    let names = format!("git diff --cached --name-only --no-renames -z{only}");
    // Lore reads the folder, Git commits what is staged: the two must be one.
    format!(
        "git diff --cached --quiet{only} || {{ {names} | {check} || {{ echo '{DIFFERS}' >&2; \
         exit 1; }}; {names} | {call} || exit 1; }}"
    )
}

/// Fails if a named file in the folder is not as it is staged.
const SAME_AS_STAGED: &str = "git diff --quiet --";
const CHECK: &str = "lore check --changed --";
/// What the hook says when a staged file is not the one in the folder.
pub const DIFFERS: &str = "lore: a staged file is not as it lies in the folder, and Lore checks \
                           the folder. Stage it again with git add, or set the rest aside with \
                           git stash --keep-index, then commit again.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_set_has_settings_that_lore_reads() {
        for set in &SETS {
            let settings = Config::parse(&settings_for(set)).unwrap();
            assert_eq!(settings.set.as_deref(), Some(set.name));
            // The skills are not documents of the collection.
            for file in SKILL_FILES {
                assert!(settings.is_excluded(file), "{file} in {}", set.name);
            }
        }
    }

    #[test]
    fn a_new_line_ends_as_the_others_do() {
        for (text, new) in [
            ("", "x\n"),
            ("a\n", "a\nx\n"),
            ("a", "a\nx\n"),
            ("a\r\nb", "a\r\nb\r\nx\r\n"),
            ("\u{feff}", "\u{feff}x\n"),
        ] {
            assert_eq!(with_line(text.as_bytes(), "x"), new.as_bytes(), "{text:?}");
        }
    }
}
