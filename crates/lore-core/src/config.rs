//! The settings of a collection, in its file `lore.yaml`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::path::Path;

use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser};
use yaml_rust2::scanner::{Marker, TScalarStyle};

use crate::folder::{
    cause, format_limit, open_regular_nonblock, read_bounded, Folder, NotOpened, ReadBounded,
    MAX_CONFIG_BYTES, MAX_OUTPUT_BYTES,
};
use crate::glob::{Glob, GlobError, Show};
use crate::layers::{self, Base, Layer};
use crate::links::{is_drive_path, is_unc_path};
use crate::privacy::{may_be_private, IpAllowRule, PrivacyOptions};
use crate::{is_special, InputError};

/// The settings file. The folder that holds it is the collection.
pub const CONFIG_FILE: &str = "lore.yaml";

/// The settings file of earlier versions, which is not read any more.
pub const OLD_CONFIG_FILE: &str = "lore.json";

/// Files larger than this are reported and not read, unless configured.
pub const DEFAULT_MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// One kind of private data that one file may hold.
#[derive(Clone, Debug)]
pub struct PrivacyAllow {
    pub file: Glob,
    /// The kind as the report names it, such as `email-address`.
    pub kind: String,
}

/// What the settings say about private data.
#[derive(Clone, Debug, Default)]
pub struct PrivacyConfig {
    pub allow: Vec<PrivacyAllow>,
    /// Kinds that are not reported.
    pub off: Vec<String>,
    pub allow_emails: Vec<Glob>,
    pub allow_private_ips: Vec<IpAllowRule>,
    pub allow_paths: Vec<Glob>,
}

/// A key or type name in an error: as written, unless it may be private.
pub(crate) fn show_name(name: &str, show: Show) -> String {
    if may_be_private(name) {
        show(name)
    } else {
        name.to_string()
    }
}

/// Whether `lore check --web` is built. Until then the key `web` is refused.
pub const WEB_BUILT: bool = false;

/// Whether Lore finds a document by an id in the label of its successor.
pub const SUCCESSOR_ID_BUILT: bool = true;

/// The labels that every type needs, whatever the settings say.
pub const ALWAYS_REQUIRED: [&str; 3] = ["type", "title", "date"];

/// Pages that carry no labels, in every folder.
const LEFT_ALONE: [&str; 4] = ["README.md", "AGENTS.md", "CLAUDE.md", "CHANGELOG.md"];

/// Endings of files that need a note beside them.
const NOTE_FOR: [&str; 13] = [
    "pdf", "jpg", "jpeg", "png", "heic", "tif", "doc", "docx", "xls", "xlsx", "csv", "odt", "pptx",
];

/// Labels whose date counts for `lore due` when a type names none itself.
const DUE_LABELS: [&str; 3] = ["due", "cancel_by", "ends"];

/// Kinds of private data that a collection may switch off.
const PRIVACY_KINDS: [&str; 7] = [
    "email-address",
    "linux-home-path",
    "macos-home-path",
    "windows-home-path",
    "rfc1918-ip",
    "cgnat-ip",
    "tailscale-host",
];

/// Kinds of private data that can be allowed for one file and never be
/// switched off.
const SECRET_KINDS: [&str; 5] = [
    "private-key",
    "github-token",
    "gitlab-token",
    "api-key-sk",
    "aws-access-key",
];

/// Where a key or value stands: in which layer, and on which line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// 0 is the settings file itself, 1 what it extends, and so on.
    pub layer: usize,
    pub line: usize,
}

impl Place {
    const START: Place = Place { layer: 0, line: 1 };
}

/// Why Lore cannot use a settings file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    /// The line in the settings file, when one line is to blame.
    pub line: Option<usize>,
    /// What is wrong and what to do next.
    pub message: String,
    /// The set or file below the settings file that `line` stands in, if it is
    /// not the settings file itself.
    pub below: Option<String>,
    layer: usize,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.line, &self.below) {
            (Some(line), Some(below)) => write!(f, " {below}:{line}: {}", self.message),
            (Some(line), None) => write!(f, "{line}: {}", self.message),
            (None, _) => write!(f, " {}", self.message),
        }
    }
}

impl std::error::Error for ConfigError {}

fn fault_at(place: Place, message: impl Into<String>) -> ConfigError {
    ConfigError {
        line: Some(place.line),
        message: message.into(),
        below: None,
        layer: place.layer,
    }
}

pub(crate) fn fault<T>(place: Place, message: impl Into<String>) -> Result<T, ConfigError> {
    Err(fault_at(place, message))
}

/// What the value of a label must look like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Word,
    Text,
    Date,
    Number,
    Path,
    ListOfWords,
    ListOfIds,
}

impl Form {
    const ALL: [Form; 7] = [
        Form::Word,
        Form::Text,
        Form::Date,
        Form::Number,
        Form::Path,
        Form::ListOfWords,
        Form::ListOfIds,
    ];

    /// The form as the settings write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Form::Word => "word",
            Form::Text => "text",
            Form::Date => "date",
            Form::Number => "number",
            Form::Path => "path",
            Form::ListOfWords => "list of words",
            Form::ListOfIds => "list of ids",
        }
    }
}

/// A word that a label may hold, with what it means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub meaning: String,
}

/// One label that a document may carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    pub form: Form,
    pub meaning: String,
    /// The words it may hold; empty when any word will do.
    pub words: Vec<Word>,
    /// Where each key stands.
    places: BTreeMap<String, Place>,
}

/// How the name of a document of one type begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameForm {
    /// `2026-12-08-electricity.md`
    Day,
    /// `2026-11-bank.md`
    Month,
    /// `gym.md`
    Plain,
    /// `ADR-0007-store-the-readings.md`, or only `TSK-012.md`
    Id,
}

/// How a label names the document that has taken the place of this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuccessorForm {
    Path,
    /// By the label `id` of another document of the same type.
    Id,
}

/// How a document of one type says that another has taken its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Successor {
    pub label: String,
    pub form: SuccessorForm,
    /// The word in `status` of a document that no longer holds.
    pub closing_word: String,
}

impl Default for Successor {
    fn default() -> Successor {
        Successor {
            label: "replaced_by".to_string(),
            form: SuccessorForm::Path,
            closing_word: "deprecated".to_string(),
        }
    }
}

/// What the settings say about one type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeRule {
    pub name: String,
    /// The folder for new documents, without slashes at its ends.
    pub folder: Option<String>,
    /// Older folders where documents of this type may still lie.
    pub also_in: Vec<String>,
    /// Whether a document in one of these folders has this type without the
    /// label `type`.
    pub by_folder: bool,
    /// The program that writes and checks these documents. For Lore they are
    /// records, which it reads and never changes.
    pub owner: Option<&'static str>,
    pub purpose: String,
    pub differs: String,
    /// Always begins with `type`, `title` and `date`.
    pub required: Vec<String>,
    pub optional: Vec<String>,
    /// The words that a label may hold on this type.
    pub allowed: Vec<(String, Vec<String>)>,
    /// Days after which `last_reviewed` is too old; without it, never.
    pub max_age_days: Option<u32>,
    /// Headings that a document of this type needs.
    pub sections: Vec<String>,
    pub file_name: Option<NameForm>,
    /// As the settings give them; see [`Config::due_labels`].
    pub due_labels: Option<Vec<String>>,
    pub successor: Successor,
    /// Where each key stands, for messages about it. The words allowed for a
    /// label are under `allowed.` and its name.
    lines: BTreeMap<String, Place>,
}

impl TypeRule {
    fn line(&self, key: &str) -> Place {
        let own = self.lines.get(key).or_else(|| self.lines.get(""));
        own.copied().unwrap_or(Place::START)
    }

    /// The length of the folder of this type that `path` lies in, or `None`
    /// if it lies in none.
    fn folder_of(&self, path: &str) -> Option<usize> {
        let folders = self.also_in.iter().chain(&self.folder);
        folders
            .filter(|folder| {
                path.strip_prefix(folder.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            })
            .map(String::len)
            .max()
    }
}

/// The type of the record that lies at `inside`, a path within the folder of the
/// type `holder`, or `None` for a file that is no record. The types are those
/// of [`RECORD_TYPES`]. These are the places and names that CodeFlow itself
/// reads, and this is the one place for the rule; it needs no settings.
pub fn record_type(holder: &str, inside: &str) -> Option<&'static str> {
    let parts: Vec<&str> = inside.split('/').collect();
    let (doc_type, file) = match (holder, parts.as_slice()) {
        ("task", [file]) => ("task", *file),
        ("spec", [file]) => ("spec", *file),
        ("epic", [file]) => ("epic", *file),
        // An older layout keeps an epic in a folder of its own, with its tasks.
        ("epic", [_, "tasks", file]) => ("task", *file),
        ("epic", [epic, file]) if file.strip_suffix(".md") == Some(epic) => ("epic", *file),
        ("feedback", [file]) => ("feedback", *file),
        ("decision", [file]) => ("decision", *file),
        _ => return None,
    };
    let is_number =
        |text: &str, least| text.len() >= least && text.bytes().all(|b| b.is_ascii_digit());
    let id = file.strip_suffix(".md")?;
    let is_id = match doc_type {
        "task" => id.strip_prefix("TSK-").is_some_and(|number| {
            // The older layout numbers the tasks of each epic, TSK-001-002.
            let (epic, task) = number.split_once('-').unwrap_or((number, number));
            is_number(epic, 3) && is_number(task, 3)
        }),
        "epic" => id.strip_prefix("EPC-").is_some_and(|n| is_number(n, 3)),
        "spec" => id.strip_prefix("SPC-").is_some_and(|n| is_number(n, 3)),
        "feedback" => id.strip_prefix("FB-").is_some_and(|n| is_number(n, 3)),
        // Only here words may follow, as in ADR-0007-store-the-readings.
        _ => id.strip_prefix("ADR-").is_some_and(|rest| {
            let number = rest.split_once('-').map_or(rest, |(number, _)| number);
            is_number(number, 4)
        }),
    };
    is_id.then_some(doc_type)
}

/// The types that CodeFlow writes records of.
pub const RECORD_TYPES: [&str; 5] = ["task", "epic", "spec", "feedback", "decision"];

/// Whether faults stop the check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Enforce {
    #[default]
    Block,
    /// Faults are shown as "would stop".
    List,
}

/// Where the index lives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IndexPlace {
    #[default]
    Local,
    Committed,
}

/// What one check does when it finds something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Off,
    List,
    Stop,
}

/// The checks that a collection may switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checks {
    /// Documents that nobody links to.
    pub orphans: Switch,
    /// Documents without labels.
    pub unlabelled: Switch,
    /// Files that need a note and have none.
    pub without_note: Switch,
    pub style: Switch,
}

impl Default for Checks {
    fn default() -> Checks {
        Checks {
            orphans: Switch::List,
            unlabelled: Switch::List,
            without_note: Switch::List,
            style: Switch::Off,
        }
    }
}

/// Website addresses that stand for files of the collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub begins: String,
    pub folder: String,
    pub lower_case: bool,
    /// The file that a folder stands for, such as `index.md`.
    pub index: Option<String>,
    /// Signs that the file names write in another way.
    pub replace: Vec<(String, String)>,
    /// As [`Config::heading_space`], for this site alone.
    pub heading_space: Option<char>,
}

/// The settings of a collection.
#[derive(Clone, Debug)]
pub struct Config {
    /// What messages call the settings file: `lore.yaml`, or the path that the
    /// call gives.
    pub shown: String,
    /// The name of the ready set these settings come from.
    pub set: Option<String>,
    pub labels: Vec<Label>,
    pub always_optional: Vec<String>,
    /// The tags in use; empty when any tag will do.
    pub tag_list: Vec<Word>,
    pub types: Vec<TypeRule>,
    /// Applied before anything else, including privacy scanning.
    pub exclude: Vec<Glob>,
    /// Left out of document, link, label and style checks, but still scanned
    /// by `lore privacy`.
    pub exclude_checks: Vec<Glob>,
    pub max_file_bytes: u64,
    pub entry_points: Vec<Glob>,
    /// Pages that carry no labels.
    pub without_labels: Vec<Glob>,
    pub enforce: Enforce,
    pub privacy: PrivacyConfig,
    pub index: IndexPlace,
    pub web: bool,
    /// The set or file that these settings build on, as the file names it.
    /// Everything else here holds the settings of all layers together.
    pub extends: Option<String>,
    /// The layers below the settings file, if it extends something.
    pub base: Option<Base>,
    /// Endings in small letters, without the point.
    pub note_for: Vec<String>,
    pub addresses: Vec<Address>,
    /// What a space becomes in the name of a heading: `-`, or `_`.
    pub heading_space: char,
    /// The folder where papers wait to be filed.
    pub inbox: String,
    /// Folders that hold papers of several types.
    pub matters: Vec<String>,
    pub checks: Checks,
    /// Where each key at the top stands. The keys below `checks` are under
    /// `checks.` and their name.
    lines: BTreeMap<String, Place>,
    /// The text of every file that these settings were read from.
    source: Vec<u8>,
}

/// Which later parts of Lore are built. Their keys are refused before.
#[derive(Clone, Copy, Debug)]
struct Parts {
    addresses: bool,
    files: bool,
    layers: bool,
    style: bool,
    successor_id: bool,
    web: bool,
}

const BUILT: Parts = Parts {
    addresses: crate::addresses::BUILT,
    files: crate::files::BUILT,
    layers: layers::BUILT,
    style: crate::style::BUILT,
    successor_id: SUCCESSOR_ID_BUILT,
    web: WEB_BUILT,
};

fn open_file(path: &Path, shown: &str) -> Result<File, InputError> {
    // Opening a named pipe would wait for a writer.
    if is_special(path) {
        return Err(InputError(format!("{shown} is not a regular file")));
    }
    let file = open_regular_nonblock(path)
        .map_err(|e| InputError(format!("cannot read {shown}: {}", cause(e.kind()))))?;
    let meta = file
        .metadata()
        .map_err(|e| InputError(format!("cannot read {shown}: {}", cause(e.kind()))))?;
    if !meta.is_file() {
        return Err(InputError(format!("{shown} is not a regular file")));
    }
    Ok(file)
}

/// Holds the folder of the settings open, for the files of all layers. An error
/// names the file `shown` in it.
fn hold(folder: &Path, shown: &str) -> Result<Folder, InputError> {
    let real = fs::canonicalize(folder).map_err(|e| unreadable(shown, e))?;
    Folder::open(&real).map_err(|e| not_opened(shown, e))
}

/// Opens the file `name` in `folder`. A link may stand in the place of the file,
/// but only to another file of the collection.
fn open_in(folder: &Folder, name: &str, shown: &str) -> Result<File, InputError> {
    // The path tells where a link leads, so it must still be the path of the
    // folder that is held open.
    let now = Folder::open(folder.path());
    if !now.is_ok_and(|now| now.id() == folder.id()) {
        return Err(not_opened(shown, NotOpened::Exchanged));
    }
    let real = fs::canonicalize(folder.path().join(name)).map_err(|e| unreadable(shown, e))?;
    let Ok(inside) = real.strip_prefix(folder.path()) else {
        return Err(InputError(format!(
            "{shown} is a link that leads out of the collection. Put the file itself there."
        )));
    };
    // From here on only the open file counts, whatever takes its place.
    folder.file(inside).map_err(|e| not_opened(shown, e))
}

fn unreadable(shown: &str, error: std::io::Error) -> InputError {
    InputError(format!("cannot read {shown}: {}", cause(error.kind())))
}

fn not_opened(shown: &str, error: NotOpened) -> InputError {
    match error {
        NotOpened::Unreadable(e) => unreadable(shown, e),
        NotOpened::NoFile => InputError(format!("{shown} is not a regular file")),
        NotOpened::Exchanged => {
            InputError(format!("{shown} changed while it was opened. Run again."))
        }
    }
}

fn read_text(file: File, shown: &str) -> Result<String, InputError> {
    let bytes = read_bounded(&file, MAX_CONFIG_BYTES).map_err(|e| match e {
        ReadBounded::NotRegular => InputError(format!("{shown} is not a regular file")),
        ReadBounded::TooLarge { limit, .. } => {
            InputError(format!("{shown} is larger than {}.", format_limit(limit)))
        }
        ReadBounded::Io(e) => unreadable(shown, e),
    })?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| InputError(format!("{shown} is not UTF-8. Save it as UTF-8.")))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text).to_string())
}

impl Config {
    /// Parses and validates the text of a `lore.yaml` file.
    pub fn parse(text: &str) -> Result<Config, ConfigError> {
        Config::parse_as(text, &str::to_string)
    }

    /// [`Config::parse`], with errors that give patterns, and names that
    /// may be paths, as `show` does. `extends` can only name a ready set, as
    /// there is no folder to look for a file.
    pub fn parse_as(text: &str, show: Show) -> Result<Config, ConfigError> {
        Config::parse_with(text, show, BUILT, None)
    }

    /// Reads the settings file at `path`. Errors call it `shown` and name its
    /// line; `show` is as for [`Config::parse_as`]. A file that it extends is
    /// looked for from its own folder.
    pub fn load(path: &Path, shown: &str, show: Show) -> Result<Config, InputError> {
        let folder = match path.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder,
            _ => Path::new("."),
        };
        // Held before the first file is read. Settings that extend nothing do
        // not need it, so a fault counts only when another file is asked for.
        let folder = hold(folder, shown);
        Config::from_file(open_file(path, shown)?, shown, show, &folder)
    }

    /// Reads the settings file of the collection `folder`. A link may stand in
    /// its place, but only to another file of the collection.
    pub fn load_from_collection(folder: &Path) -> Result<Config, InputError> {
        Config::load_from_collection_as(folder, &str::to_string)
    }

    /// [`Config::load_from_collection`], with `show` as for
    /// [`Config::parse_as`].
    pub fn load_from_collection_as(folder: &Path, show: Show) -> Result<Config, InputError> {
        let folder = hold(folder, CONFIG_FILE)?;
        let file = open_in(&folder, CONFIG_FILE, CONFIG_FILE)?;
        Config::from_file(file, CONFIG_FILE, show, &Ok(folder))
    }

    /// The text of the files that these settings were read from, for whoever
    /// notes what a run is based on. Read again, a file may be another one.
    pub fn source(&self) -> &[u8] {
        &self.source
    }

    fn from_file(
        file: File,
        shown: &str,
        show: Show,
        folder: &Result<Folder, InputError>,
    ) -> Result<Config, InputError> {
        let text = read_text(file, shown)?;
        let settings = Config::parse_with(&text, show, BUILT, Some(folder));
        let mut settings = settings.map_err(|e| InputError(format!("{shown}:{e}")))?;
        settings.shown = shown.to_string();
        Ok(settings)
    }

    fn parse_with(
        text: &str,
        show: Show,
        built: Parts,
        folder: Option<&Result<Folder, InputError>>,
    ) -> Result<Config, ConfigError> {
        let source = RefCell::new(text.as_bytes().to_vec());
        let read_file = |name: &str, shown: &str| {
            let sentence = |e: &InputError| format!("{}.", e.0.trim_end_matches('.'));
            let Some(folder) = folder else {
                return Err(format!("{shown} cannot be read here, only a ready set."));
            };
            let folder = folder.as_ref().map_err(sentence)?;
            let text = open_in(folder, name, shown)
                .and_then(|file| read_text(file, shown))
                .map_err(|e| sentence(&e))?;
            // This sign parts the files. No settings hold it.
            let mut source = source.borrow_mut();
            source.push(0);
            source.extend(text.as_bytes());
            Ok(text)
        };
        let mut below = Vec::new();
        let settings = read_tree(text, 0)
            .and_then(|own| layers::join(own, &mut below, show, &read_file))
            .and_then(|tree| {
                let mut settings = Reader { show, built }.settings(&tree)?;
                if !below.is_empty() {
                    settings.base = Some(Base::new(&tree, below.clone()));
                }
                settings.source = source.take();
                settings.validate(show)?;
                Ok(settings)
            });
        settings.map_err(|mut e| {
            let place = Place {
                layer: e.layer,
                line: 0,
            };
            e.below = layers::layer_at(&below, place).map(|layer| layer.shown(show));
            e
        })
    }

    /// Whether the settings hold the key `name` at their top, in any layer.
    pub fn is_given(&self, name: &str) -> bool {
        self.lines.contains_key(name)
    }

    /// Has the style listed for one call if the settings leave it out. A layer
    /// that switches it off does not give the rule then.
    pub fn ask_for_style(&mut self) {
        if self.checks.style == Switch::Off {
            self.checks.style = Switch::List;
            self.lines.remove("checks.style");
        }
    }

    fn layer_of(&self, place: Option<&Place>) -> Option<&Layer> {
        self.base.as_ref()?.layer_of(*place?)
    }

    /// The layer below that gives `rule` its `key`, if one does.
    pub(crate) fn layer_of_rule(&self, rule: &TypeRule, key: &str) -> Option<&Layer> {
        self.layer_of(rule.lines.get(key))
    }

    /// The layer below that gives `label` its `key`, if one does.
    pub(crate) fn layer_of_label(&self, label: &Label, key: &str) -> Option<&Layer> {
        self.layer_of(label.places.get(key))
    }

    /// The layer below that sets the switch `name` under `checks`, if one does.
    pub(crate) fn layer_of_check(&self, name: &str) -> Option<&Layer> {
        self.layer_of(self.lines.get(&format!("checks.{name}")))
    }

    /// The type that the document at `path` has by its folder, without a label.
    /// In a folder of records only a file that is named by its id has one.
    pub fn type_by_folder(&self, path: &str) -> Option<&TypeRule> {
        let rules = self.types.iter().filter_map(|rule| {
            let length = match rule.owner {
                Some(_) => self.record_folder_of(rule, path),
                None => rule.folder_of(path).filter(|_| rule.by_folder),
            };
            Some((length?, rule))
        });
        rules
            .max_by_key(|(length, _)| *length)
            .map(|(_, rule)| rule)
    }

    /// The program whose record the document at `path` is, if it is one.
    pub fn owner_of(&self, path: &str) -> Option<&'static str> {
        self.type_by_folder(path)?.owner
    }

    /// As [`TypeRule::folder_of`], if the file is a record of the type `rule`.
    fn record_folder_of(&self, rule: &TypeRule, path: &str) -> Option<usize> {
        let within = |holder: &TypeRule| {
            let length = holder.folder_of(path)?;
            let found = record_type(&holder.name, &path[length + 1..])?;
            (found == rule.name).then_some(length)
        };
        // A task may lie in the folder of its epic.
        let epic = || self.type_rule("epic").filter(|epic| epic.owner.is_some());
        within(rule).or_else(|| within(epic()?))
    }

    pub fn type_rule(&self, name: &str) -> Option<&TypeRule> {
        self.types.iter().find(|t| t.name == name)
    }

    pub fn label(&self, name: &str) -> Option<&Label> {
        self.labels.iter().find(|l| l.name == name)
    }

    /// Whether a document of the type `rule` may carry `label`.
    pub fn may_carry(&self, rule: &TypeRule, label: &str) -> bool {
        [&rule.required, &rule.optional, &self.always_optional]
            .iter()
            .any(|names| names.iter().any(|n| n == label))
    }

    /// The words that `label` may hold on the type `rule`, or `None` when
    /// any word will do.
    pub fn allowed_words<'a>(&'a self, rule: &'a TypeRule, label: &str) -> Option<Vec<&'a str>> {
        if let Some((_, words)) = rule.allowed.iter().find(|(name, _)| name == label) {
            return Some(words.iter().map(String::as_str).collect());
        }
        let words = &self.label(label)?.words;
        (!words.is_empty()).then(|| words.iter().map(|w| w.text.as_str()).collect())
    }

    /// The labels of the type `rule` whose date counts for `lore due`.
    pub fn due_labels<'a>(&self, rule: &'a TypeRule) -> Vec<&'a str> {
        match &rule.due_labels {
            Some(own) => own.iter().map(String::as_str).collect(),
            None => DUE_LABELS
                .into_iter()
                .filter(|l| self.may_carry(rule, l))
                .collect(),
        }
    }

    /// True when `path` is excluded from document, link, label and style
    /// checks.
    pub fn is_excluded(&self, path: &str) -> bool {
        self.exclude
            .iter()
            .chain(&self.exclude_checks)
            .any(|g| g.is_match(path))
    }

    /// True when `path` is excluded from privacy scanning (`exclude` only;
    /// `exclude_checks` stays privacy-scanned).
    pub fn is_excluded_from_privacy(&self, path: &str) -> bool {
        self.exclude.iter().any(|g| g.is_match(path))
    }

    /// True when `path` may have no inbound link.
    pub fn is_entry_point(&self, path: &str) -> bool {
        self.entry_points.iter().any(|g| g.is_match(path))
    }

    /// True when the page at `path` carries no labels.
    pub fn is_without_labels(&self, path: &str) -> bool {
        self.without_labels.iter().any(|g| g.is_match(path))
    }

    /// Checks what only the whole of the settings can show: that every label
    /// and word a type names exists.
    pub fn validate(&self, show: Show) -> Result<(), ConfigError> {
        let top = |key: &str| self.lines.get(key).copied().unwrap_or(Place::START);
        if self.types.is_empty() {
            return fault(
                top("types"),
                "types is empty. Name at least one type of document.",
            );
        }
        let known: Vec<&str> = self.labels.iter().map(|l| l.name.as_str()).collect();
        let check_label = |name: &str, line: Place| match known.contains(&name) {
            true => Ok(()),
            false => fault(
                line,
                format!(
                    "\"{}\" is not under labels.{}",
                    show_name(name, show),
                    or_else(
                        did_you_mean(name, known.iter().copied()),
                        " Add it there first."
                    )
                ),
            ),
        };
        for name in &self.always_optional {
            check_label(name, top("always_optional"))?;
        }
        for rule in &self.types {
            let type_name = show_name(&rule.name, show);
            for (key, names) in [("required", &rule.required), ("optional", &rule.optional)] {
                for name in names {
                    check_label(name, rule.line(key))?;
                }
            }
            for (label, words) in &rule.allowed {
                let line = rule.line(&format!("allowed.{label}"));
                check_label(label, line)?;
                if !self.may_carry(rule, label) {
                    return fault(
                        line,
                        format!(
                            "{type_name} allows words for \"{label}\", but does not have this \
                             label. Add it to required or optional."
                        ),
                    );
                }
                let all = self.label(label).map(|l| l.words.as_slice()).unwrap_or(&[]);
                if all.is_empty() {
                    continue;
                }
                for word in words {
                    if !all.iter().any(|w| &w.text == word) {
                        return fault(
                            line,
                            format!(
                                "\"{}\" is not a word of the label \"{label}\".{}",
                                show_name(word, show),
                                or_else(
                                    did_you_mean(word, all.iter().map(|w| w.text.as_str())),
                                    " Add it under labels first."
                                )
                            ),
                        );
                    }
                }
            }
            for name in rule.due_labels.iter().flatten() {
                let line = rule.line("due_labels");
                check_label(name, line)?;
                if self.label(name).is_some_and(|l| l.form != Form::Date) {
                    return fault(
                        line,
                        format!("\"{name}\" does not hold a date. due_labels needs dates."),
                    );
                }
            }
            if rule.lines.contains_key("successor") {
                let line = rule.line("successor");
                check_label(&rule.successor.label, line)?;
                let word = rule.successor.closing_word.as_str();
                let words = self.allowed_words(rule, "status");
                if words.is_some_and(|words| !words.contains(&word)) {
                    return fault(
                        line,
                        format!(
                            "\"{}\" is not a word that status may have on {type_name}. Use one \
                             that it has.",
                            show_name(word, show)
                        ),
                    );
                }
                if rule.successor.form == SuccessorForm::Id {
                    self.validate_id(rule, line, &type_name)?;
                }
            }
        }
        self.validate_folders(show)
    }

    /// Checks that a type whose successors are named by their id has ids.
    fn validate_id(&self, rule: &TypeRule, line: Place, name: &str) -> Result<(), ConfigError> {
        if self.label("id").is_none() || !self.may_carry(rule, "id") {
            return fault(
                line,
                format!(
                    "form: id looks for the label id, which {name} does not have. Add id under \
                     labels, and to required or optional of {name}."
                ),
            );
        }
        let holds_path = self.label(&rule.successor.label);
        if holds_path.is_some_and(|label| label.form == Form::Path) {
            return fault(
                line,
                format!(
                    "the label {} holds a path, not an id. Write form: path here, or form: text \
                     under labels.",
                    rule.successor.label
                ),
            );
        }
        Ok(())
    }

    /// Checks that a folder can stand for one type only.
    fn validate_folders(&self, show: Show) -> Result<(), ConfigError> {
        let mut taken: BTreeMap<&str, &TypeRule> = BTreeMap::new();
        for rule in &self.types {
            let key = match rule.owner {
                Some(_) => "owner",
                None if rule.by_folder => "by_folder",
                None => continue,
            };
            let line = rule.line(key);
            if rule.folder.is_none() {
                let message = format!(
                    "{key} needs the key folder beside it, for example folder: docs/decisions."
                );
                return fault(line, message);
            }
            for folder in rule.also_in.iter().chain(&rule.folder) {
                match taken.insert(folder, rule) {
                    Some(other) if other.name != rule.name => {
                        return fault(
                            line,
                            format!(
                                "{key}: {} and {} have the same folder. Give one of them \
                                 another folder.",
                                show_name(&other.name, show),
                                show_name(&rule.name, show)
                            ),
                        );
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

fn or_else(text: String, other: &str) -> String {
    if text.is_empty() {
        other.to_string()
    } else {
        text
    }
}

/// ` Did you mean "x"?` for the candidate nearest to `word`, or nothing.
pub fn did_you_mean<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> String {
    match nearest(word, candidates) {
        Some(near) => format!(" Did you mean \"{near}\"?"),
        None => String::new(),
    }
}

/// The candidate that differs from `word` by few enough letters to be the
/// same word with a slip; the first one when several are equally near.
pub fn nearest<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let word: Vec<char> = word.to_lowercase().chars().take(80).collect();
    let limit = match word.len() {
        0..=2 => 0,
        3..=4 => 1,
        5..=9 => 2,
        _ => 3,
    };
    candidates
        .map(|candidate| {
            let letters: Vec<char> = candidate.to_lowercase().chars().collect();
            (letter_distance(&word, &letters), candidate)
        })
        .filter(|(distance, _)| *distance <= limit)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// How many letters must be put in, left out, exchanged or swapped with
/// their neighbour to turn `a` into `b`.
fn letter_distance(a: &[char], b: &[char]) -> usize {
    let mut before = vec![0; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let mut best = (last[j - 1] + usize::from(a[i - 1] != b[j - 1]))
                .min(last[j] + 1)
                .min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row.push(best);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

// The YAML of the settings, with the line of every key and value.

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub line: Place,
    pub value: Tree,
}

#[derive(Clone, Debug)]
pub(crate) enum Tree {
    Nothing,
    Text(String),
    List(Vec<Node>),
    Map(Vec<Entry>),
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub key: String,
    pub line: Place,
    pub node: Node,
}

enum Open {
    List(Place, Vec<Node>),
    /// The entries so far, and the key that waits for its value.
    Map(Place, Vec<Entry>, Option<(String, Place)>),
}

#[derive(Default)]
struct TreeReceiver {
    /// The layer that the text belongs to.
    layer: usize,
    open: Vec<Open>,
    root: Option<Node>,
    documents: usize,
    problem: Option<ConfigError>,
}

impl TreeReceiver {
    fn fail(&mut self, line: Place, message: impl Into<String>) {
        if self.problem.is_none() {
            self.problem = Some(fault_at(line, message));
        }
    }

    fn add(&mut self, node: Node) {
        match self.open.last_mut() {
            None => self.root = Some(node),
            Some(Open::List(_, items)) => items.push(node),
            Some(Open::Map(_, entries, key)) => match (key.take(), node.value) {
                (Some((key, line)), value) => entries.push(Entry {
                    key,
                    line,
                    node: Node {
                        line: node.line,
                        value,
                    },
                }),
                (None, Tree::Text(text)) => {
                    let first = entries.iter().find(|e| e.key == text).map(|e| e.line);
                    *key = Some((text, node.line));
                    if let Some(first) = first {
                        self.fail(
                            node.line,
                            format!(
                                "this key stands twice (lines {} and {}). Remove one.",
                                first.line, node.line.line
                            ),
                        );
                    }
                }
                (None, _) => self.fail(node.line, "a key must be a plain word."),
            },
        }
    }
}

impl MarkedEventReceiver for TreeReceiver {
    fn on_event(&mut self, event: Event, mark: Marker) {
        if self.problem.is_some() {
            return;
        }
        let line = Place {
            layer: self.layer,
            line: mark.line(),
        };
        match event {
            Event::DocumentStart => {
                self.documents += 1;
                if self.documents > 1 {
                    self.fail(line, "a second part begins here. Remove the line ---.");
                }
            }
            Event::StreamStart | Event::StreamEnd | Event::DocumentEnd | Event::Nothing => {}
            Event::Alias(_) => self.fail(
                line,
                "a reference (*) is not read here. Write the value out.",
            ),
            Event::Scalar(text, style, ..) => {
                let waits_for_key = matches!(self.open.last(), Some(Open::Map(_, _, None)));
                let empty = style == TScalarStyle::Plain
                    && matches!(text.as_str(), "" | "~" | "null" | "Null" | "NULL");
                let value = if empty && !waits_for_key {
                    Tree::Nothing
                } else {
                    Tree::Text(text)
                };
                self.add(Node { line, value });
            }
            Event::SequenceStart(..) => self.open.push(Open::List(line, Vec::new())),
            Event::MappingStart(..) => self.open.push(Open::Map(line, Vec::new(), None)),
            Event::SequenceEnd | Event::MappingEnd => {
                let node = match self.open.pop() {
                    Some(Open::List(line, items)) => Node {
                        line,
                        value: Tree::List(items),
                    },
                    Some(Open::Map(line, entries, _)) => Node {
                        line,
                        value: Tree::Map(entries),
                    },
                    None => return,
                };
                self.add(node);
            }
        }
    }
}

/// Reads the text of the settings file, or of the one so many layers below it.
pub(crate) fn read_tree(text: &str, layer: usize) -> Result<Node, ConfigError> {
    let mut receiver = TreeReceiver {
        layer,
        ..TreeReceiver::default()
    };
    if let Err(e) = Parser::new_from_str(text).load(&mut receiver, true) {
        return fault(
            Place {
                layer,
                line: e.marker().line(),
            },
            format!(
                "this cannot be read as YAML ({}). Repair the line.",
                e.info()
            ),
        );
    }
    match (receiver.problem, receiver.root) {
        (Some(problem), _) => Err(problem),
        (None, Some(root)) => Ok(root),
        (None, None) => Ok(Node {
            line: Place { layer, line: 1 },
            value: Tree::Nothing,
        }),
    }
}

/// Turns the tree into settings and names the line of what it cannot use.
struct Reader<'a> {
    show: Show<'a>,
    built: Parts,
}

impl Reader<'_> {
    fn name(&self, name: &str) -> String {
        show_name(name, self.show)
    }

    fn unknown<T>(&self, entry: &Entry, known: &[&str]) -> Result<T, ConfigError> {
        let near = did_you_mean(&entry.key, known.iter().copied());
        let help = or_else(near, &format!(" Known here: {}.", known.join(", ")));
        fault(
            entry.line,
            format!("\"{}\" is not a known key.{help}", self.name(&entry.key)),
        )
    }

    fn map<'n>(&self, entry: &'n Entry) -> Result<&'n [Entry], ConfigError> {
        match &entry.node.value {
            Tree::Map(entries) => Ok(entries),
            _ => fault(
                entry.line,
                format!(
                    "{} needs keys of its own below it, each as name: value.",
                    self.name(&entry.key)
                ),
            ),
        }
    }

    fn text<'n>(&self, entry: &'n Entry) -> Result<&'n str, ConfigError> {
        match &entry.node.value {
            Tree::Text(text) if !text.trim().is_empty() => Ok(text),
            _ => fault(
                entry.line,
                format!("{} needs one value.", self.name(&entry.key)),
            ),
        }
    }

    fn texts(&self, entry: &Entry) -> Result<Vec<(String, Place)>, ConfigError> {
        let wrong = |line| {
            fault(
                line,
                format!(
                    "{} needs a list, for example [one, two].",
                    self.name(&entry.key)
                ),
            )
        };
        let Tree::List(items) = &entry.node.value else {
            return wrong(entry.line);
        };
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match &item.value {
                Tree::Text(text) if !text.trim().is_empty() => out.push((text.clone(), item.line)),
                _ => return wrong(item.line),
            }
        }
        Ok(out)
    }

    fn names(&self, entry: &Entry) -> Result<Vec<String>, ConfigError> {
        Ok(self.texts(entry)?.into_iter().map(|(t, _)| t).collect())
    }

    fn patterns<T>(
        &self,
        entry: &Entry,
        compile: impl Fn(&str) -> Result<T, GlobError>,
    ) -> Result<Vec<T>, ConfigError> {
        let mut out = Vec::new();
        for (text, line) in self.texts(entry)? {
            match compile(&text) {
                Ok(pattern) => out.push(pattern),
                Err(e) => return fault(line, format!("{}: {}.", entry.key, e.message(self.show))),
            }
        }
        Ok(out)
    }

    fn number(&self, entry: &Entry, least: u64, most: u64) -> Result<u64, ConfigError> {
        let number = match &entry.node.value {
            Tree::Text(text) if text.bytes().all(|b| b.is_ascii_digit()) => text.parse().ok(),
            _ => None,
        };
        match number {
            Some(number) if (least..=most).contains(&number) => Ok(number),
            _ => fault(
                entry.line,
                format!(
                    "{} needs a whole number from {least} to {most}.",
                    self.name(&entry.key)
                ),
            ),
        }
    }

    fn one_of<T: Copy>(
        &self,
        entry: &Entry,
        choices: &[(&'static str, T)],
    ) -> Result<T, ConfigError> {
        let given = match &entry.node.value {
            Tree::Text(text) => text.as_str(),
            _ => "",
        };
        if let Some((_, value)) = choices.iter().find(|(word, _)| *word == given) {
            return Ok(*value);
        }
        let words: Vec<&str> = choices.iter().map(|(word, _)| *word).collect();
        fault(
            entry.line,
            format!("{} is one of: {}.", self.name(&entry.key), words.join(", ")),
        )
    }

    fn folder(&self, text: &str, line: Place) -> Result<String, ConfigError> {
        let folder = text.trim_matches('/');
        let outside = folder
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."));
        if outside
            || folder.contains('\\')
            || is_drive_path(text)
            || is_drive_path(folder)
            || is_unc_path(text)
        {
            return fault(
                line,
                format!(
                    "\"{}\" is not a folder of the collection. Write it as seen from the \
                     settings file, for example guides.",
                    self.name(text)
                ),
            );
        }
        Ok(folder.to_string())
    }

    fn folders(&self, entry: &Entry) -> Result<Vec<String>, ConfigError> {
        self.texts(entry)?
            .iter()
            .map(|(text, line)| self.folder(text, *line))
            .collect()
    }

    /// Words with their meanings (`word: meaning`), or only words.
    fn words(&self, entry: &Entry) -> Result<Vec<Word>, ConfigError> {
        if let Tree::List(_) = entry.node.value {
            let words = self.names(entry)?.into_iter();
            return Ok(words
                .map(|text| Word {
                    text,
                    meaning: String::new(),
                })
                .collect());
        }
        let words = self.map(entry)?.iter().map(|word| match &word.node.value {
            Tree::Nothing => Ok((word, String::new())),
            _ => Ok((word, self.text(word)?.to_string())),
        });
        words
            .map(|word| {
                word.map(|(word, meaning)| Word {
                    text: word.key.clone(),
                    meaning,
                })
            })
            .collect()
    }

    fn settings(&self, root: &Node) -> Result<Config, ConfigError> {
        let top: &[Entry] = match &root.value {
            Tree::Map(entries) => entries,
            Tree::Nothing => &[],
            _ => return fault(root.line, "the settings are written as name: value."),
        };
        let mut known = vec![
            "set",
            "labels",
            "always_optional",
            "tag_list",
            "types",
            "exclude",
            "exclude_checks",
            "max_file_bytes",
            "entry_points",
            "without_labels",
            "enforce",
            "privacy",
            "index",
            "heading_space",
            "inbox",
            "matters",
            "checks",
        ];
        for (name, built) in [
            ("web", self.built.web),
            ("extends", self.built.layers),
            ("note_for", self.built.files),
            ("addresses", self.built.addresses),
        ] {
            if built {
                known.push(name);
            }
        }
        let glob = |text: &str| Glob::new(text).expect("a ready pattern is valid");
        let mut out = Config {
            shown: CONFIG_FILE.to_string(),
            set: None,
            labels: Vec::new(),
            always_optional: Vec::new(),
            tag_list: Vec::new(),
            types: Vec::new(),
            exclude: Vec::new(),
            exclude_checks: Vec::new(),
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            entry_points: vec![glob("README.md"), glob("index.md")],
            without_labels: LEFT_ALONE.map(|n| glob(&format!("**/{n}"))).to_vec(),
            enforce: Enforce::default(),
            privacy: PrivacyConfig::default(),
            index: IndexPlace::default(),
            web: false,
            extends: None,
            base: None,
            note_for: NOTE_FOR.map(str::to_string).to_vec(),
            addresses: Vec::new(),
            heading_space: '-',
            inbox: "inbox".to_string(),
            matters: Vec::new(),
            checks: Checks::default(),
            lines: top.iter().map(|e| (e.key.clone(), e.line)).collect(),
            source: Vec::new(),
        };
        for entry in top {
            if !known.contains(&entry.key.as_str()) {
                return self.unknown(entry, &known);
            }
            match entry.key.as_str() {
                "set" => out.set = Some(self.text(entry)?.to_string()),
                "labels" => out.labels = self.labels(entry)?,
                "always_optional" => out.always_optional = self.names(entry)?,
                "tag_list" => out.tag_list = self.words(entry)?,
                "types" => {
                    for item in self.map(entry)? {
                        out.types.push(self.type_rule(item)?);
                    }
                }
                "exclude" => out.exclude = self.patterns(entry, Glob::new)?,
                "exclude_checks" => out.exclude_checks = self.patterns(entry, Glob::new)?,
                "max_file_bytes" => out.max_file_bytes = self.number(entry, 1, MAX_OUTPUT_BYTES)?,
                "entry_points" => out.entry_points = self.patterns(entry, Glob::new)?,
                "without_labels" => {
                    // A plain name counts in every folder.
                    out.without_labels = self.patterns(entry, |text| {
                        if text.contains('/') {
                            Glob::new(text)
                        } else {
                            Glob::new(&format!("**/{text}"))
                        }
                    })?;
                }
                "enforce" => {
                    let choices = [("block", Enforce::Block), ("list", Enforce::List)];
                    out.enforce = self.one_of(entry, &choices)?;
                }
                "privacy" => out.privacy = self.privacy(entry)?,
                "index" => {
                    let choices = [
                        ("local", IndexPlace::Local),
                        ("committed", IndexPlace::Committed),
                    ];
                    out.index = self.one_of(entry, &choices)?;
                }
                "heading_space" => out.heading_space = self.heading_space(entry)?,
                "inbox" => out.inbox = self.folder(self.text(entry)?, entry.line)?,
                "matters" => out.matters = self.folders(entry)?,
                "checks" => {
                    out.checks = self.checks(entry)?;
                    for key in self.map(entry)? {
                        out.lines.insert(format!("checks.{}", key.key), key.line);
                    }
                }
                "web" => out.web = self.one_of(entry, &[("true", true), ("false", false)])?,
                "note_for" => {
                    let endings = self.names(entry)?;
                    out.note_for = endings
                        .iter()
                        .map(|e| e.trim_start_matches('.').to_lowercase())
                        .collect();
                }
                "addresses" => out.addresses = self.addresses(entry)?,
                // The layers below are joined already.
                "extends" => out.extends = Some(self.text(entry)?.to_string()),
                other => unreachable!("{other} is known and has no arm"),
            }
        }
        if !out.is_given("types") {
            return Err(ConfigError {
                line: None,
                ..fault_at(
                    Place::START,
                    "types is missing. Name at least one type of document.",
                )
            });
        }
        for (name, form) in [
            ("type", Form::Word),
            ("title", Form::Text),
            ("date", Form::Date),
        ] {
            match out.label(name) {
                None => out.labels.push(Label {
                    name: name.to_string(),
                    form,
                    meaning: String::new(),
                    words: Vec::new(),
                    places: BTreeMap::new(),
                }),
                Some(label) if label.form == form => {}
                Some(_) => {
                    return fault(
                        out.lines.get("labels").copied().unwrap_or(Place::START),
                        format!("the label {name} needs form: {}.", form.as_str()),
                    )
                }
            }
        }
        Ok(out)
    }

    fn labels(&self, entry: &Entry) -> Result<Vec<Label>, ConfigError> {
        let mut out = Vec::new();
        for item in self.map(entry)? {
            let mut label = Label {
                name: item.key.clone(),
                form: Form::Text,
                meaning: String::new(),
                words: Vec::new(),
                places: BTreeMap::new(),
            };
            let mut has_form = false;
            for key in self.map(item)? {
                label.places.insert(key.key.clone(), key.line);
                match key.key.as_str() {
                    "form" => {
                        let choices = Form::ALL.map(|form| (form.as_str(), form));
                        label.form = self.one_of(key, &choices)?;
                        has_form = true;
                    }
                    "meaning" => label.meaning = self.text(key)?.to_string(),
                    "words" => label.words = self.words(key)?,
                    _ => return self.unknown(key, &["form", "meaning", "words"]),
                }
            }
            if !has_form {
                return fault(
                    item.line,
                    format!(
                        "the label {} has no form. Add for example form: word.",
                        self.name(&item.key)
                    ),
                );
            }
            out.push(label);
        }
        Ok(out)
    }

    fn type_rule(&self, item: &Entry) -> Result<TypeRule, ConfigError> {
        const KNOWN: [&str; 14] = [
            "folder",
            "also_in",
            "by_folder",
            "owner",
            "purpose",
            "differs",
            "required",
            "optional",
            "allowed",
            "max_age_days",
            "sections",
            "file_name",
            "due_labels",
            "successor",
        ];
        let mut rule = TypeRule {
            name: item.key.clone(),
            required: ALWAYS_REQUIRED.map(str::to_string).to_vec(),
            ..TypeRule::default()
        };
        rule.lines.insert(String::new(), item.line);
        for entry in self.map(item)? {
            rule.lines.insert(entry.key.clone(), entry.line);
            match entry.key.as_str() {
                "folder" => rule.folder = Some(self.folder(self.text(entry)?, entry.line)?),
                "also_in" => rule.also_in = self.folders(entry)?,
                "by_folder" => {
                    rule.by_folder = self.one_of(entry, &[("true", true), ("false", false)])?;
                }
                "owner" => {
                    rule.owner = Some(self.one_of(entry, &[("CodeFlow", "CodeFlow")])?);
                    if !RECORD_TYPES.contains(&item.key.as_str()) {
                        let message = format!(
                            "owner: CodeFlow fits only a type of its records: {}.",
                            RECORD_TYPES.join(", ")
                        );
                        return fault(entry.line, message);
                    }
                }
                "purpose" => rule.purpose = self.text(entry)?.to_string(),
                "differs" => rule.differs = self.text(entry)?.to_string(),
                "required" => {
                    for name in self.names(entry)? {
                        if !rule.required.contains(&name) {
                            rule.required.push(name);
                        }
                    }
                }
                "optional" => rule.optional = self.names(entry)?,
                "allowed" => {
                    for label in self.map(entry)? {
                        rule.lines
                            .insert(format!("allowed.{}", label.key), label.line);
                        rule.allowed.push((label.key.clone(), self.names(label)?));
                    }
                }
                "max_age_days" => {
                    let days = self.number(entry, 0, u64::from(u32::MAX))?;
                    rule.max_age_days = u32::try_from(days).ok();
                }
                "sections" => rule.sections = self.names(entry)?,
                "file_name" => {
                    let choices = [
                        ("day", NameForm::Day),
                        ("month", NameForm::Month),
                        ("plain", NameForm::Plain),
                        ("id", NameForm::Id),
                    ];
                    rule.file_name = Some(self.one_of(entry, &choices)?);
                }
                "due_labels" => rule.due_labels = Some(self.names(entry)?),
                "successor" => rule.successor = self.successor(entry)?,
                _ => return self.unknown(entry, &KNOWN),
            }
        }
        Ok(rule)
    }

    fn successor(&self, entry: &Entry) -> Result<Successor, ConfigError> {
        let mut out = Successor::default();
        for key in self.map(entry)? {
            match key.key.as_str() {
                "label" => out.label = self.text(key)?.to_string(),
                "form" => {
                    let choices = [("path", SuccessorForm::Path), ("id", SuccessorForm::Id)];
                    out.form = self.one_of(key, &choices)?;
                    if out.form == SuccessorForm::Id && !self.built.successor_id {
                        return fault(
                            key.line,
                            "a successor named by its id is not built yet. Write form: path.",
                        );
                    }
                }
                "closing_word" => out.closing_word = self.text(key)?.to_string(),
                _ => return self.unknown(key, &["label", "form", "closing_word"]),
            }
        }
        Ok(out)
    }

    fn checks(&self, entry: &Entry) -> Result<Checks, ConfigError> {
        let mut known = vec!["orphans", "unlabelled"];
        if self.built.files {
            known.push("without_note");
        }
        if self.built.style {
            known.push("style");
        }
        let choices = [
            ("off", Switch::Off),
            ("list", Switch::List),
            ("stop", Switch::Stop),
        ];
        let mut out = Checks::default();
        for key in self.map(entry)? {
            if !known.contains(&key.key.as_str()) {
                return self.unknown(key, &known);
            }
            let switch = self.one_of(key, &choices)?;
            match key.key.as_str() {
                "orphans" => out.orphans = switch,
                "unlabelled" => out.unlabelled = switch,
                "without_note" => out.without_note = switch,
                _ => out.style = switch,
            }
        }
        Ok(out)
    }

    fn heading_space(&self, entry: &Entry) -> Result<char, ConfigError> {
        self.one_of(entry, &[("-", '-'), ("_", '_')])
    }

    fn privacy(&self, entry: &Entry) -> Result<PrivacyConfig, ConfigError> {
        const KNOWN: [&str; 5] = [
            "allow",
            "off",
            "allow_emails",
            "allow_private_ips",
            "allow_paths",
        ];
        let mut out = PrivacyConfig::default();
        for key in self.map(entry)? {
            match key.key.as_str() {
                "allow" => out.allow = self.privacy_allow(key)?,
                "off" => {
                    for (kind, line) in self.texts(key)? {
                        if SECRET_KINDS.contains(&kind.as_str()) {
                            return fault(
                                line,
                                format!(
                                    "{kind} cannot be switched off. Allow it for one file under \
                                     allow."
                                ),
                            );
                        }
                        self.privacy_kind(&kind, line, &PRIVACY_KINDS)?;
                        out.off.push(kind);
                    }
                }
                "allow_emails" => {
                    out.allow_emails = self.patterns(key, PrivacyOptions::parse_email_pattern)?;
                }
                "allow_private_ips" => {
                    out.allow_private_ips = self.patterns(key, PrivacyOptions::parse_ip_rule)?;
                }
                "allow_paths" => out.allow_paths = self.patterns(key, Glob::new)?,
                _ => return self.unknown(key, &KNOWN),
            }
        }
        Ok(out)
    }

    fn privacy_kind(&self, kind: &str, line: Place, known: &[&str]) -> Result<(), ConfigError> {
        if known.contains(&kind) {
            return Ok(());
        }
        let near = did_you_mean(kind, known.iter().copied());
        let help = or_else(near, &format!(" Known here: {}.", known.join(", ")));
        fault(
            line,
            format!(
                "\"{}\" is not a kind of private data.{help}",
                self.name(kind)
            ),
        )
    }

    fn privacy_allow(&self, entry: &Entry) -> Result<Vec<PrivacyAllow>, ConfigError> {
        let mut out = Vec::new();
        for (line, keys) in self.maps(entry, "file and kind")? {
            let (mut file, mut kind) = (None, None);
            for key in keys {
                match key.key.as_str() {
                    "file" => match Glob::new(self.text(key)?) {
                        Ok(glob) => file = Some(glob),
                        Err(e) => return fault(key.line, format!("{}.", e.message(self.show))),
                    },
                    "kind" => {
                        let text = self.text(key)?;
                        let known = [&PRIVACY_KINDS[..], &SECRET_KINDS[..]].concat();
                        self.privacy_kind(text, key.line, &known)?;
                        kind = Some(text.to_string());
                    }
                    _ => return self.unknown(key, &["file", "kind"]),
                }
            }
            match (file, kind) {
                (Some(file), Some(kind)) => out.push(PrivacyAllow { file, kind }),
                _ => return fault(line, "allow needs file and kind in every entry."),
            }
        }
        Ok(out)
    }

    /// The entries of a list of maps, each with its line.
    fn maps<'n>(
        &self,
        entry: &'n Entry,
        needs: &str,
    ) -> Result<Vec<(Place, &'n [Entry])>, ConfigError> {
        let wrong = |line| {
            fault(
                line,
                format!(
                    "{} needs a list, and {needs} in every entry.",
                    self.name(&entry.key)
                ),
            )
        };
        let Tree::List(items) = &entry.node.value else {
            return wrong(entry.line);
        };
        let mut out = Vec::new();
        for item in items {
            match &item.value {
                Tree::Map(keys) => out.push((item.line, keys.as_slice())),
                _ => return wrong(item.line),
            }
        }
        Ok(out)
    }

    fn addresses(&self, entry: &Entry) -> Result<Vec<Address>, ConfigError> {
        const KNOWN: [&str; 6] = [
            "begins",
            "folder",
            "lower_case",
            "index",
            "replace",
            "heading_space",
        ];
        let mut out: Vec<Address> = Vec::new();
        for (line, keys) in self.maps(entry, "begins and folder")? {
            let (mut begins, mut folder) = (None, None);
            let mut address = Address {
                begins: String::new(),
                folder: String::new(),
                lower_case: false,
                index: None,
                replace: Vec::new(),
                heading_space: None,
            };
            for key in keys {
                match key.key.as_str() {
                    "begins" => begins = Some(self.text(key)?.trim_end_matches('/').to_string()),
                    "folder" => folder = Some(self.folder(self.text(key)?, key.line)?),
                    "lower_case" => {
                        address.lower_case =
                            self.one_of(key, &[("true", true), ("false", false)])?;
                    }
                    "index" => address.index = Some(self.text(key)?.to_string()),
                    "replace" => {
                        for pair in self.map(key)? {
                            let to = self.text(pair)?.to_string();
                            address.replace.push((pair.key.clone(), to));
                        }
                    }
                    "heading_space" => address.heading_space = Some(self.heading_space(key)?),
                    _ => return self.unknown(key, &KNOWN),
                }
            }
            let (Some(begins), Some(folder)) = (begins, folder) else {
                return fault(line, "addresses needs begins and folder in every entry.");
            };
            if out.iter().any(|other| other.begins == begins) {
                return fault(
                    line,
                    "two entries of addresses have the same beginning. Remove one.",
                );
            }
            let address = Address {
                begins,
                folder,
                ..address
            };
            if let Some(message) = crate::addresses::fault_of(&address) {
                return fault(line, message);
            }
            out.push(address);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_BUILT: Parts = Parts {
        addresses: true,
        files: true,
        layers: true,
        style: true,
        successor_id: true,
        web: true,
    };

    fn parse(text: &str) -> Config {
        Config::parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn error(text: &str) -> String {
        match Config::parse(text) {
            Ok(_) => panic!("accepted:\n{text}"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn a_short_file_gets_the_ready_values() {
        let settings = parse("types:\n  note: {}\n");
        let note = settings.type_rule("note").unwrap();
        assert_eq!(note.required, ALWAYS_REQUIRED);
        assert_eq!(note.max_age_days, None);
        assert_eq!(note.successor, Successor::default());
        assert_eq!(settings.label("date").unwrap().form, Form::Date);
        assert_eq!(settings.max_file_bytes, DEFAULT_MAX_FILE_BYTES);
        assert_eq!(settings.enforce, Enforce::Block);
        assert_eq!(settings.checks, Checks::default());
        assert_eq!(settings.inbox, "inbox");
        assert_eq!(settings.heading_space, '-');
        assert!(settings.is_entry_point("README.md"));
        assert!(!settings.is_entry_point("docs/README.md"));
        for page in ["README.md", "docs/a/AGENTS.md", "CLAUDE.md", "CHANGELOG.md"] {
            assert!(settings.is_without_labels(page), "{page}");
        }
        assert!(!settings.is_without_labels("docs/readme-first.md"));
        assert!(settings.is_given("types"));
        assert!(!settings.is_given("enforce"));
    }

    #[test]
    fn every_key_of_today_is_read() {
        let settings = parse(
            "\
set: example
labels:
  status: {form: word, words: {draft: Not yet., old: Not any more.}}
  superseded_by: {form: text}
  about: {form: path, meaning: The other document.}
  due: {form: date}
always_optional: [about]
tag_list: {battery: The battery.}
exclude: ['drafts/**']
max_file_bytes: 1000
entry_points: [start.md]
without_labels: [INFO.md, 'legal/*.md']
enforce: list
privacy:
  allow: [{file: guides/setup.md, kind: email-address}]
  off: [linux-home-path]
  allow_emails: ['*@example.org']
  allow_private_ips: [10.0.0.0/8]
  allow_paths: ['samples/**']
index: committed
heading_space: \"_\"
inbox: incoming/
matters: [car]
checks: {orphans: off, unlabelled: stop}
types:
  decision:
    folder: decisions
    also_in: [older/decisions]
    purpose: Why.
    differs: Not a plan.
    required: [type, title, date, status]
    optional: [superseded_by, due]
    allowed: {status: [draft, old]}
    max_age_days: 30
    sections: [Context]
    file_name: plain
    due_labels: [due]
    successor: {label: superseded_by, form: path, closing_word: old}
",
        );
        let rule = settings.type_rule("decision").unwrap();
        assert_eq!(rule.required, ["type", "title", "date", "status"]);
        assert_eq!(rule.also_in, ["older/decisions"]);
        assert_eq!(rule.max_age_days, Some(30));
        assert_eq!(rule.file_name, Some(NameForm::Plain));
        assert_eq!(rule.successor.label, "superseded_by");
        assert_eq!(rule.successor.closing_word, "old");
        assert_eq!(settings.due_labels(rule), ["due"]);
        assert_eq!(
            settings.allowed_words(rule, "status"),
            Some(vec!["draft", "old"])
        );
        assert_eq!(settings.allowed_words(rule, "about"), None);
        assert!(settings.may_carry(rule, "about"));
        assert!(!settings.may_carry(rule, "tags"));
        assert!(settings.is_without_labels("a/INFO.md"));
        assert!(settings.is_without_labels("legal/terms.md"));
        assert!(!settings.is_without_labels("a/legal/terms.md"));
        assert!(!settings.is_without_labels("README.md"));
        assert_eq!(settings.inbox, "incoming");
        assert_eq!(settings.heading_space, '_');
        assert_eq!(settings.index, IndexPlace::Committed);
        assert_eq!(settings.enforce, Enforce::List);
        assert_eq!(settings.checks.orphans, Switch::Off);
        assert_eq!(settings.checks.unlabelled, Switch::Stop);
        assert_eq!(settings.privacy.allow[0].kind, "email-address");
        assert_eq!(settings.privacy.off, ["linux-home-path"]);
        assert_eq!(settings.privacy.allow_paths.len(), 1);
    }

    #[test]
    fn due_labels_default_to_those_the_type_has() {
        let settings = parse(
            "labels:\n  ends: {form: date}\n  cancel_by: {form: date}\n  due: {form: date}\n\
             types:\n  contract: {optional: [ends, cancel_by]}\n  note: {}\n",
        );
        let of = |name| settings.due_labels(settings.type_rule(name).unwrap());
        assert_eq!(of("contract"), ["cancel_by", "ends"]);
        assert!(of("note").is_empty());
    }

    #[test]
    fn an_error_names_the_line_and_the_next_step() {
        assert_eq!(
            error("types:\n  note:\n    requried: [type]\n"),
            "3: \"requried\" is not a known key. Did you mean \"required\"?"
        );
        assert_eq!(
            error("types: {}\ntypes: {}\n"),
            "2: this key stands twice (lines 1 and 2). Remove one."
        );
        assert_eq!(
            error(
                "types:\n  note:\n    required: [type, staus]\nlabels:\n  status: {form: word}\n"
            ),
            "3: \"staus\" is not under labels. Did you mean \"status\"?"
        );
        assert_eq!(
            error("types: {}\nenforce: stop\n"),
            "2: enforce is one of: block, list."
        );
        assert_eq!(
            error("types: {}\nlabels:\n  due: {form: day}\n"),
            "3: form is one of: word, text, date, number, path, list of words, list of ids."
        );
        assert_eq!(
            error("types: {}\ninbox: ../inbox\n"),
            "2: \"../inbox\" is not a folder of the collection. Write it as seen from the \
             settings file, for example guides."
        );
        // The collection itself is no folder of a type.
        for types in ["{a: {folder: .}}", "{a: {folder: b, also_in: [./]}}"] {
            let error = error(&format!("types: {types}\n"));
            assert!(
                error.contains("is not a folder of the collection"),
                "{error}"
            );
        }
        assert_eq!(
            error("types: {}\nprivacy:\n  off: [github-token]\n"),
            "3: github-token cannot be switched off. Allow it for one file under allow."
        );
        assert_eq!(
            error(""),
            " types is missing. Name at least one type of document."
        );
        assert_eq!(
            error("enforce: list\ntypes: {}\n"),
            "2: types is empty. Name at least one type of document."
        );
    }

    #[test]
    fn a_successor_named_by_its_id_needs_ids() {
        let with = |labels: &str, optional: &str| {
            format!(
                "types:\n  note:\n    optional: [{optional}]\n    successor:\n      \
                 {{label: next, form: id}}\nlabels: {{{labels}}}\n"
            )
        };
        let settings = parse(&with("id: {form: text}, next: {form: text}", "id, next"));
        let successor = &settings.type_rule("note").unwrap().successor;
        assert_eq!(successor.form, SuccessorForm::Id);
        assert_eq!(
            error(&with("next: {form: text}", "next")),
            "4: form: id looks for the label id, which note does not have. Add id under \
             labels, and to required or optional of note."
        );
        assert_eq!(
            error(&with("id: {form: text}, next: {form: path}", "id, next")),
            "4: the label next holds a path, not an id. Write form: path here, or form: text \
             under labels."
        );
    }

    /// The forms of CodeFlow's `record_id_from_path` and `format_id.rs`.
    #[test]
    fn a_record_lies_and_is_named_as_codeflow_reads_it() {
        for (holder, inside, doc_type) in [
            ("task", "TSK-012.md", "task"),
            ("task", "TSK-1000.md", "task"),
            ("task", "TSK-001-002.md", "task"),
            ("spec", "SPC-001.md", "spec"),
            ("epic", "EPC-001.md", "epic"),
            ("epic", "EPC-001/EPC-001.md", "epic"),
            ("epic", "EPC-001/tasks/TSK-001-002.md", "task"),
            ("feedback", "FB-001.md", "feedback"),
            ("decision", "ADR-0007.md", "decision"),
            ("decision", "ADR-0007-store-the-readings.md", "decision"),
        ] {
            assert_eq!(record_type(holder, inside), Some(doc_type), "{inside}");
        }
        for (holder, inside) in [
            ("task", "TSK-012.notes.md"),
            ("task", "TSK-012-battery.md"),
            ("task", "TSK-012-01.md"),
            ("task", "TSK-001-002-003.md"),
            ("task", "TSK-01.md"),
            ("task", "TSK-012a.md"),
            ("task", "TSK-012.MD"),
            ("task", "TSK-012"),
            ("task", "tsk-012.md"),
            ("task", "EPC-012.md"),
            ("task", "old/TSK-012.md"),
            ("spec", "SPC-001-a.md"),
            ("epic", "EPC-001/EPC-002.md"),
            ("epic", "EPC-001/SPC-001.md"),
            ("epic", "EPC-001/tasks/notes.md"),
            ("epic", "notes/notes.md"),
            ("feedback", "INDEX.md"),
            ("decision", "ADR-007-a.md"),
            ("decision", "ADR-0007.notes.md"),
            ("decision", "old/ADR-0007.md"),
            ("note", "TSK-012.md"),
        ] {
            assert_eq!(record_type(holder, inside), None, "{inside}");
        }
    }

    #[test]
    fn a_folder_gives_a_type_only_where_the_settings_say_so() {
        let settings = parse(
            "types:\n  decision: {folder: docs, also_in: [old], by_folder: true}\n  \
             task: {folder: docs/tasks, by_folder: true, owner: CodeFlow}\n  \
             note: {folder: notes}\n",
        );
        let of = |path| settings.type_by_folder(path).map(|rule| rule.name.as_str());
        assert_eq!(of("docs/a.md"), Some("decision"));
        assert_eq!(of("old/2025/a.md"), Some("decision"));
        assert_eq!(of("docs/tasks/TSK-012.md"), Some("task"));
        // Only its id makes a record, as CodeFlow writes it.
        for other in ["a", "TSK-12", "TSK-012.notes", "TSK-012-a", "old/TSK-012"] {
            let path = format!("docs/tasks/{other}.md");
            assert_eq!(settings.type_by_folder(&path).unwrap().name, "decision");
            assert_eq!(settings.owner_of(&path), None, "{path}");
        }
        assert_eq!(of("docs-2/a.md"), None);
        assert_eq!(of("notes/a.md"), None);
        assert_eq!(settings.type_rule("task").unwrap().owner, Some("CodeFlow"));

        assert_eq!(
            error("types:\n  note:\n    by_folder: true\n"),
            "3: by_folder needs the key folder beside it, for example folder: docs/decisions."
        );
        assert_eq!(
            error(
                "types:\n  a: {folder: x, by_folder: true}\n  b: {folder: y, also_in: [x], \
                 by_folder: true}\n"
            ),
            "3: by_folder: a and b have the same folder. Give one of them another folder."
        );
        assert_eq!(
            error("types:\n  note:\n    owner: somebody\n"),
            "3: owner is one of: CodeFlow."
        );
        assert_eq!(
            error("types:\n  note: {folder: notes, owner: CodeFlow}\n"),
            "2: owner: CodeFlow fits only a type of its records: task, epic, spec, feedback, \
             decision."
        );
        assert_eq!(
            error("types:\n  task:\n    owner: CodeFlow\n"),
            "3: owner needs the key folder beside it, for example folder: docs/decisions."
        );
    }

    #[test]
    fn very_deep_nesting_is_refused_without_a_crash() {
        for (open, close) in [("[", "]"), ("{a: ", "}")] {
            let deep = format!("types: {}{}", open.repeat(50_000), close.repeat(50_000));
            assert!(Config::parse(&deep).is_err());
        }
    }

    #[test]
    fn unusable_settings_are_refused() {
        for bad in [
            "[]",
            "just text",
            "types: []",
            "types:\n",
            "types: {note: }",
            "types: {note: {max_age_days: -1}}",
            "types: {note: {max_age_days: 1.5}}",
            "types: {note: {max_age_days: 4294967296}}",
            "types: {note: {allowed: {status: [a]}}}",
            "types: {note: {file_name: year}}",
            "types: {note: {due_labels: [title]}}",
            "types: {note: {successor: {label: next}}}",
            "types: {}",
            "types: {note: {}}\nexclude: ['[x']",
            "types: {note: {}}\nexclude: x",
            "types: {note: {}}\nmax_file_bytes: 0",
            "types: {note: {}}\nmax_file_bytes: 99999999999999999999",
            "types: {note: {}}\nprivacy: []",
            "types: {note: {}}\nprivacy: {allow_emails: [a/b@example.com]}",
            "types: {note: {}}\nprivacy: {allow_private_ips: [10.0.0.0/33]}",
            "types: {note: {}}\nprivacy: {allow: [{file: a.md}]}",
            "types: {note: {}}\nprivacy: {allow: [{file: a.md, kind: adress}]}",
            "types: {note: {}}\nlabels: {status: {}}",
            "types: {note: {}}\nlabels: {date: {form: text}}",
            "types: {note: {}}\nchecks: {orphans: yes}",
            "types: {note: {}}\n---\ntypes: {note: {}}",
            "types: {note: &a {}}\nlabels: *a",
            "types: {",
            "? [a]\n: b",
        ] {
            assert!(Config::parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn keys_of_parts_that_are_not_built_are_unknown() {
        // Each of these leaves the list when its part is built.
        let later = [
            ("web: true", WEB_BUILT),
            ("extends: technical-project", crate::layers::BUILT),
            ("note_for: [pdf]", crate::files::BUILT),
            (
                "addresses: [{begins: /docs, folder: docs}]",
                crate::addresses::BUILT,
            ),
            ("checks: {without_note: stop}", crate::files::BUILT),
            ("checks: {style: list}", crate::style::BUILT),
        ];
        for (key, built) in later {
            let text = format!("types: {{note: {{}}}}\n{key}\n");
            match Config::parse(&text) {
                Ok(_) => assert!(built, "{key}"),
                Err(e) => {
                    assert!(!built, "{key}: {e}");
                    assert!(e.message.contains("is not a known key"), "{key}: {e}");
                }
            }
        }
    }

    #[test]
    fn keys_of_later_parts_are_read_once_they_are_built() {
        let text = "\
extends: technical-project
web: true
note_for: [.PDF, jpg]
addresses:
  - begins: /docs/css/
    folder: web/css
    lower_case: true
    index: index.md
    replace: {\":\": _colon_}
    heading_space: \"_\"
checks: {style: list, without_note: stop}
types:
  fault:
  guide: {required: [status]}
";
        let settings = Config::parse_with(text, &str::to_string, ALL_BUILT, None).unwrap();
        assert_eq!(settings.extends.as_deref(), Some("technical-project"));
        assert!(settings.web);
        assert_eq!(settings.note_for, ["pdf", "jpg"]);
        assert!(settings.type_rule("fault").is_none());
        assert_eq!(settings.checks.style, Switch::List);
        assert_eq!(settings.checks.without_note, Switch::Stop);
        let address = &settings.addresses[0];
        assert_eq!(address.begins, "/docs/css");
        assert_eq!(address.replace, [(":".to_string(), "_colon_".to_string())]);
        assert_eq!(address.heading_space, Some('_'));
    }

    #[test]
    fn a_name_that_may_be_private_is_shown_as_asked() {
        let hide = |_: &str| "hidden".to_string();
        let error = Config::parse_as("types: {}\nme@corp.test: 1\n", &hide).unwrap_err();
        assert!(!error.message.contains("corp.test"), "{error}");
        assert!(error.message.contains("hidden"), "{error}");
    }

    #[test]
    fn the_nearest_word_is_a_slip_and_not_another_word() {
        let near = |word| nearest(word, ["battery", "hardware", "pdf"].into_iter());
        assert_eq!(near("batery"), Some("battery"));
        assert_eq!(near("abttery"), Some("battery"));
        assert_eq!(near("Battery"), Some("battery"));
        assert_eq!(near("software"), None);
        assert_eq!(near("akku"), None);
        assert_eq!(near("xy"), None);
    }

    #[test]
    fn g36_and_g37_folders_with_drive_letter_or_backslash_stop() {
        for bad in [
            "C:/drop",
            "C:drop",
            "C:\\drop",
            "\\\\server\\share",
            "sub\\drop",
        ] {
            for yaml in [
                format!("inbox: '{bad}'\ntypes: {{note: {{}}}}\n"),
                format!("types: {{note: {{folder: '{bad}'}}}}\n"),
                format!("types: {{note: {{also_in: ['{bad}']}}}}\n"),
                format!("matters: ['{bad}']\ntypes: {{note: {{}}}}\n"),
            ] {
                let error = Config::parse(&yaml).expect_err(&yaml);
                assert!(
                    error.message.contains("is not a folder of the collection"),
                    "{yaml}: {error}"
                );
            }
        }
    }
}
