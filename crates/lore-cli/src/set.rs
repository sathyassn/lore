//! `lore set`: changes labels.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use lore_core::config::{Form, TypeRule};
use lore_core::documents::read;
use lore_core::frontmatter::{self, Field, FieldValue, Fields, Item, Split};
use lore_core::labels::check_value;
use lore_core::links::{new_faults_in_labels, PATH_LABELS};
use lore_core::privacy::{hidden, private_kind};
use lore_core::report::{Level, Part};
use lore_core::{Config, Fact, Finding, Paths, PrivacyCategory, TreePath, CONFIG_FILE};
use lore_edit::guard::refuse_unfinished;
use lore_edit::lines::{self, Change, LineChange, Value};
use lore_edit::preview::Preview;
use lore_edit::write::{self, Replacement, Seen};

use crate::args::{answer, take_value, Args, ParseError, Parsed, PreviewArgs};
use crate::check::open_collection;
use crate::command::{Command, Outcome};
use crate::new::too_large;

pub const COMMAND: Option<Command> = Some(Command {
    name: "set",
    usage: USAGE,
    run: |args| answer(parse(args), set),
});

const USAGE: &str = "\
usage: lore set FILE... LABEL=VALUE... [--rename OLD=NEW]...
                [--save-preview FILE | --preview FILE] [--write]

Changes labels at the top of documents. Every other byte stays as it is.
Without --write it only shows the lines that would change.

  LABEL=VALUE          give the label this value; it is added if it is not there
  LABEL=               remove the label; a comment behind its value stays
  LABEL+=ENTRY         add one entry to a list, such as tags+=storage
  LABEL-=ENTRY         remove one entry from a list
  --rename OLD=NEW     give a label another name and keep its value
  --save-preview FILE  also save what was read and what would be written, as
                       names and checksums, in a new file
  --preview FILE       stop before the first write if anything differs from the
                       saved preview; the rest of the call stays the same
  --write              make the change

Behind -- every argument is a file, also one with a = in its name.

A text that another program saves meanwhile is kept, and Lore says so. Limit: a
program that has held the old file open since before can still write into it
after Lore has removed it, and that text is lost.

exit status: 0 done, shown or nothing to change, 2 refused or not finished";

/// What the call asks for one label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Set(String),
    Remove,
    Add(String),
    Take(String),
    Rename(String),
}

pub type Wishes = Vec<(String, Wish)>;

#[derive(Debug, PartialEq, Eq)]
struct SetArgs {
    files: Vec<PathBuf>,
    wishes: Wishes,
    preview: PreviewArgs,
    write: bool,
}

fn parse(args: &[OsString]) -> Result<Parsed<SetArgs>, ParseError> {
    let failed = |message: String| ParseError {
        message,
        usage: USAGE,
    };
    let mut parsed = SetArgs {
        files: Vec::new(),
        wishes: Vec::new(),
        preview: PreviewArgs::default(),
        write: false,
    };
    let mut iter = Args::new(args);
    while let Some(arg) = iter.next() {
        let (flag, inline) = iter.split_flag(arg);
        let taken = parsed.preview.take(flag, inline, &mut iter);
        if taken.map_err(failed)? {
            continue;
        }
        match (flag, inline) {
            (Some("-h" | "--help"), None) => return Ok(Parsed::Help(USAGE)),
            (Some("--write"), None) => parsed.write = true,
            (Some("--rename"), _) => {
                let value = take_value("--rename", inline, &mut iter).map_err(failed)?;
                let names = value.to_str().and_then(|value| value.split_once('='));
                let names = names.filter(|(old, new)| is_name(old) && is_name(new) && old != new);
                let Some((old, new)) = names else {
                    return Err(failed("--rename needs OLD=NEW".to_string()));
                };
                let wish = Wish::Rename(new.to_string());
                parsed.wishes.push((old.to_string(), wish));
            }
            _ if iter.is_option(arg) => {
                // Its value may be private, so only the name is repeated.
                let name = flag.unwrap_or("this option");
                return Err(failed(format!("unknown option {name}")));
            }
            // `flag` is empty behind `--`, where everything is a file.
            _ => match flag.and_then(wish) {
                Some((label, Wish::Add(entry) | Wish::Take(entry))) if entry.is_empty() => {
                    return Err(failed(format!("{label} needs an entry behind the =")))
                }
                Some(wish) => parsed.wishes.push(wish),
                None => parsed.files.push(PathBuf::from(arg)),
            },
        }
    }
    if let Some(label) = given_twice(&parsed.wishes) {
        return Err(failed(format!("{label} is given twice")));
    }
    parsed.preview.check(parsed.write).map_err(failed)?;
    if parsed.files.is_empty() {
        return Err(failed("name at least one file".to_string()));
    }
    if parsed.wishes.is_empty() {
        return Err(failed(
            "name at least one label, as LABEL=VALUE".to_string(),
        ));
    }
    Ok(Parsed::Run(parsed))
}

/// A label that two wishes are about, unless each is about one entry.
pub fn given_twice(wishes: &Wishes) -> Option<&str> {
    let is_entry = |wish: &Wish| matches!(wish, Wish::Add(_) | Wish::Take(_));
    let mut all = wishes.iter().enumerate();
    let twice = all.find(|(n, (label, wish))| {
        let mut before = wishes[..*n].iter();
        before.any(|(other, earlier)| other == label && !(is_entry(earlier) && is_entry(wish)))
    });
    twice.map(|(_, (label, _))| label.as_str())
}

/// Whether a text can only be the name of a label, and not a path.
fn is_name(text: &str) -> bool {
    let is_sign = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    !text.is_empty() && !text.starts_with('-') && text.chars().all(is_sign)
}

/// The label and the wish in an argument, or nothing if it names a file.
pub fn wish(arg: &str) -> Option<(String, Wish)> {
    let (left, value) = arg.split_once('=')?;
    let value = value.to_string();
    let (label, wish) = if let Some(label) = left.strip_suffix('+') {
        (label, Wish::Add(value))
    } else if let Some(label) = left.strip_suffix('-') {
        (label, Wish::Take(value))
    } else if value.is_empty() {
        (left, Wish::Remove)
    } else {
        (left, Wish::Set(value))
    };
    is_name(label).then(|| (label.to_string(), wish))
}

/// One document with the change worked out.
struct Planned {
    seen: Seen,
    text: String,
    lines: Vec<LineChange>,
    notes: Vec<String>,
}

/// The text of a document with other labels.
pub struct Changed {
    pub text: String,
    pub lines: Vec<LineChange>,
    pub notes: Vec<String>,
}

/// Why a document cannot be changed: `file:line: cause`.
pub struct Fault {
    pub place: String,
    pub cause: String,
}

/// Changes or shows the documents, which lie in the collection of the first.
fn set(args: SetArgs) -> Result<Outcome, String> {
    if args.write || args.preview.save.is_some() {
        write::check_write_support(write::Platform::current(), write::WriteKind::EditExisting)
            .map_err(|stopped| stopped.message())?;
    }
    let (root, settings) = open_collection(&args.files[0], None).map_err(|e| e.to_string())?;
    refuse_unfinished(&root)?;
    let saved = args.preview.open()?;
    let mut now = Preview::new("set", &root);
    now.reads(CONFIG_FILE, settings.source());
    let mut looked_at: Vec<TreePath> = Vec::new();
    let mut planned: Vec<Planned> = Vec::new();
    let mut faults = Vec::new();
    for file in &args.files {
        let seen = write::look(&root, file).map_err(|stopped| stopped.message())?;
        // Two paths may lead to one document.
        if looked_at.contains(&seen.path) {
            continue;
        }
        looked_at.push(seen.path.clone());
        now.reads(&seen.name, &seen.content);
        match plan(seen, &args.wishes, &settings) {
            Ok(plan) => planned.push(plan),
            Err(fault) => faults.push(fault),
        }
    }
    if let Some(saved) = &saved {
        saved.check_read(&now)?;
    }
    let mut out = String::new();
    for plan in &planned {
        out += &preview(plan, &args.wishes);
    }
    planned.retain(|plan| !plan.lines.is_empty());
    let paths = wrong_paths(&root, &settings, &planned, &args.wishes)?;
    let is_right = |plan: &Planned| !paths.iter().any(|(path, _)| *path == plan.seen.path);
    let right = planned.iter().filter(|plan| is_right(plan)).count();
    faults.extend(paths.into_iter().map(|(_, fault)| fault));
    if !faults.is_empty() {
        return Ok(refused(out, right, &faults));
    }
    for plan in &planned {
        now.writes(&plan.seen.name, Some(plan.text.as_bytes()));
    }
    if let Some(saved) = &saved {
        saved.check(&now)?;
    }
    if let Some(file) = &args.preview.save {
        now.save(file).map_err(|stopped| stopped.message())?;
    }
    if planned.is_empty() {
        return Ok(Outcome::done(out, 0));
    }
    let count: usize = planned.iter().map(|plan| plan.lines.len()).sum();
    let count = format!(
        "{} in {}",
        many(count, "line"),
        many(planned.len(), "document")
    );
    if !args.write {
        out += &format!("Would change {count}, 0 other bytes.\n");
        out += &match &args.preview.save {
            None => "preview, nothing written yet. Run again with --write.\n".to_string(),
            Some(file) => format!(
                "preview saved, no document written yet. To write exactly this, run the same \
                 call with --preview {} --write in place of --save-preview.\n",
                file.display()
            ),
        };
        return Ok(Outcome::done(out, 0));
    }
    let changes: Vec<Replacement> = planned
        .into_iter()
        .map(|plan| Replacement {
            seen: plan.seen,
            content: plan.text.into_bytes(),
        })
        .collect();
    let Err(stopped) = write::replace(&changes) else {
        out += &format!("Changed {count}, 0 other bytes.\n");
        return Ok(Outcome::done(out, 0));
    };
    let mut outcome = Outcome::failed(&stopped.message());
    if !stopped.done.is_empty() {
        outcome.stderr += &format!("Changed: {}\n", stopped.done.join(", "));
        if !stopped.left.is_empty() {
            outcome.stderr += &format!("Not changed: {}\n", stopped.left.join(", "));
        }
    }
    Ok(outcome)
}

/// The faults that `lore check` would find in the paths of the labels after
/// this change and not before it, each with the exact path of its document.
fn wrong_paths(
    root: &Path,
    settings: &Config,
    planned: &[Planned],
    wishes: &Wishes,
) -> Result<Vec<(TreePath, Fault)>, String> {
    // A successor may also be named by its id.
    let names_another = |label: &String| {
        PATH_LABELS.contains(&&**label)
            || (settings.types.iter()).any(|rule| rule.successor.label == *label)
    };
    let gives_name = |(label, wish): &(String, Wish)| match wish {
        Wish::Set(_) | Wish::Add(_) => names_another(label),
        Wish::Rename(new) => names_another(new),
        Wish::Remove | Wish::Take(_) => false,
    };
    if planned.is_empty() || !wishes.iter().any(gives_name) {
        return Ok(Vec::new());
    }
    let all = read(root, settings).map_err(|e| e.to_string())?;
    let new: Vec<(TreePath, Fields)> = planned
        .iter()
        .map(|plan| {
            let fields = labels_of(&plan.text);
            let labels = Fields {
                fields,
                ..Fields::default()
            };
            (plan.seen.path.clone(), labels)
        })
        .collect();
    let faults = new_faults_in_labels(root, settings, &all.documents, &new).into_iter();
    let fault = |fault: Finding| {
        let name = fault.path.display().into_owned();
        let label = fault.facts.iter().find_map(|fact| match fact {
            Fact::Field(label) => Some(label.as_str()),
            _ => None,
        });
        // The line as the document stands now, if the label is there.
        let line = planned
            .iter()
            .find(|plan| plan.seen.path == fault.path)
            .and_then(|plan| std::str::from_utf8(&plan.seen.content).ok())
            .and_then(|text| find(&labels_of(text), label?).map(|field| field.line));
        let place = line.map_or(name.clone(), |line| format!("{name}:{line}"));
        let cause = fault.sentence(Paths::Revealed);
        (fault.path, Fault { place, cause })
    };
    Ok(faults.map(fault).collect())
}

fn many(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// One document that cannot be changed stops all of them.
fn refused(shown: String, others: usize, faults: &[Fault]) -> Outcome {
    let causes: Vec<String> = faults
        .iter()
        .map(
            |Fault { place, cause }| match cause.strip_prefix("has no ") {
                // The document is the subject of the sentence.
                Some(rest) => format!("{place} has no {rest}"),
                None => format!("{place}: {cause}"),
            },
        )
        .collect();
    let places: Vec<&str> = faults.iter().map(|fault| &*fault.place).collect();
    let summary = if others == 0 && faults.len() == 1 {
        "Nothing written.".to_string()
    } else {
        format!(
            "{} would change. {} cannot: {}. Nothing written.",
            many(others, "document"),
            faults.len(),
            places.join(", ")
        )
    };
    let mut outcome = Outcome::failed(&format!("{}\n{summary}", causes.join("\n")));
    outcome.stdout = shown;
    outcome
}

fn plan(seen: Seen, wishes: &Wishes, settings: &Config) -> Result<Planned, Fault> {
    let changed = change_document(&seen, wishes, settings)?;
    Ok(Planned {
        text: changed.text,
        lines: changed.lines,
        notes: changed.notes,
        seen,
    })
}

/// Works out the new labels of a document that Lore may change.
pub fn change_document(seen: &Seen, wishes: &Wishes, settings: &Config) -> Result<Changed, Fault> {
    let fault = |line: Option<usize>, cause: String| fault_in(&seen.name, line, cause);
    if settings.is_excluded(&seen.name) {
        let cause = "excluded in lore.yaml. Take it off exclude, or change it by hand.";
        return Err(fault(None, cause.to_string()));
    }
    if seen.content.len() as u64 > settings.max_file_bytes {
        let limit = settings.max_file_bytes;
        let cause = format!("larger than {limit} bytes. Raise max_file_bytes in lore.yaml.");
        return Err(fault(None, cause));
    }
    let Ok(text) = std::str::from_utf8(&seen.content) else {
        return Err(fault(None, "not UTF-8. Save it as UTF-8.".to_string()));
    };
    change_labels(&seen.path, text, wishes, settings)
}

fn fault_in(name: &str, line: Option<usize>, cause: String) -> Fault {
    let line = line.map_or(String::new(), |line| format!(":{line}"));
    Fault {
        place: format!("{name}{line}"),
        cause,
    }
}

/// Works out the new labels in `text`, a document that lies at `path` or will.
pub fn change_labels(
    path: &TreePath,
    text: &str,
    wishes: &Wishes,
    settings: &Config,
) -> Result<Changed, Fault> {
    let name = path.display();
    let fault = |line: Option<usize>, cause: String| fault_in(&name, line, cause);
    // A block that cannot be changed at all is the first thing to say.
    let refusal = |refused: lines::Refused| fault(refused.line, refused.message);
    lines::change(text, &[]).map_err(refusal)?;
    let labels = labels_of(text);
    let line_of = |label: &str| find(&labels, label).map(|field| field.line);
    // A new type in the same call decides about the other labels.
    let new_type = wishes.iter().find_map(|(label, wish)| match wish {
        Wish::Set(value) if label == "type" => Some(value.as_str()),
        _ => None,
    });
    let by_folder = settings.type_by_folder(&name);
    if let Some(owner) = by_folder.and_then(|rule| rule.owner) {
        let cause = format!("belongs to {owner}. Change it there.");
        return Err(fault(None, cause));
    }
    let old_type = find(&labels, "type").and_then(one_value);
    let old_type = old_type.or(by_folder.map(|rule| rule.name.as_str()));
    let judge = Judge {
        path: path.clone(),
        rule: type_rule(new_type.or(old_type), settings)
            .map_err(|cause| fault(line_of("type"), cause))?,
        settings,
    };
    // A record is not made by a label.
    if let (Some(owner), Some(_)) = (judge.rule.owner, new_type) {
        let what = with_article(&judge.rule.name);
        let cause = format!("{what} belongs to {owner}. Make or change it there.");
        return Err(fault(None, cause));
    }
    let mut changes = Vec::with_capacity(wishes.len());
    let mut notes = Vec::new();
    for (label, wish) in wishes {
        let old = find(&labels, label);
        let (is_plain, hints) = judge
            .allows(label, wish, old)
            .map_err(|cause| fault(line_of(label), cause))?;
        notes.extend(hints);
        if old.is_some() {
            notes.extend(indented(text, label));
        }
        let change = match wish.clone() {
            Wish::Set(value) if is_plain => Change::Set(Value::Plain(value)),
            Wish::Set(value) => Change::Set(Value::Text(value)),
            Wish::Remove => Change::Remove,
            Wish::Add(entry) => Change::AddItem(entry),
            Wish::Take(entry) => Change::RemoveItem(entry),
            Wish::Rename(new) => Change::Rename(new),
        };
        changes.push((label.clone(), change));
    }
    let edited = lines::change(text, &changes).map_err(refusal)?;
    if let Some((cause, next)) = too_large(settings, &edited.text) {
        return Err(fault(None, format!("{cause} {next}")));
    }
    let after = labels_of(&edited.text);
    for name in &judge.rule.required {
        let (old, new) = (find(&labels, name), find(&after, name));
        let is_lost = old.is_some() && new.is_none();
        if is_lost || (old.is_some_and(holds_value) && !new.is_some_and(holds_value)) {
            let what = with_article(&judge.rule.name);
            let cause = format!("{name} is needed for {what} and cannot be removed.");
            return Err(fault(line_of(name), cause));
        }
    }
    if new_type.is_some() {
        notes.extend(judge.other_folder());
        // The new type may need labels that the document does not have yet.
        let needed = judge.rule.required.iter();
        let missing: Vec<&str> = needed
            .filter(|name| !find(&after, name).is_some_and(holds_value))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            let (what, it) = (with_article(&judge.rule.name), ["it", "them"]);
            let it = it[usize::from(missing.len() > 1)];
            notes.push(format!(
                "{what} also needs {}; lore check stops without {it}. Give {it} as LABEL=VALUE.",
                missing.join(", ")
            ));
        }
    }
    Ok(Changed {
        text: edited.text,
        lines: edited.lines,
        notes,
    })
}

/// The labels of a document with their lines.
pub fn labels_of(text: &str) -> Vec<Field> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Split::Block { yaml, .. } = frontmatter::split(text) else {
        return Vec::new();
    };
    frontmatter::parse(yaml).map_or(Vec::new(), |parsed| parsed.fields)
}

pub fn find<'a>(labels: &'a [Field], name: &str) -> Option<&'a Field> {
    labels.iter().find(|field| field.key == name)
}

pub fn one_value(field: &Field) -> Option<&str> {
    match &field.value {
        FieldValue::Scalar(text) => Some(text.trim()).filter(|text| !text.is_empty()),
        _ => None,
    }
}

pub fn holds_value(field: &Field) -> bool {
    field.value == FieldValue::Complex || one_value(field).is_some()
}

pub fn with_article(name: &str) -> String {
    let is_vowel = name.starts_with(|c: char| "aeiouAEIOU".contains(c));
    format!("{} {name}", if is_vowel { "an" } else { "a" })
}

/// The type of a document, or why Lore cannot tell what it may carry.
fn type_rule<'a>(name: Option<&str>, settings: &'a Config) -> Result<&'a TypeRule, String> {
    let Some(name) = name else {
        return Err("type is missing. Give it in the same call, as type=NAME.".to_string());
    };
    if let Some(rule) = settings.type_rule(name.trim()) {
        return Ok(rule);
    }
    // The sentence of `lore check`, which asks for some type to begin with.
    let field = new_field("type", FieldValue::Scalar(name.to_string()), None);
    let any = settings.types.first();
    let findings = any.map(|any| check_value(&TreePath::from(""), any, &field, settings));
    let cause = findings.and_then(|f| f.first().map(said));
    Err(cause.unwrap_or_else(|| "type is not in lore.yaml.".to_string()))
}

/// The sentence of `lore check` about a new value. A path in it leads out of
/// the collection, to a place that is nobody's business here.
fn said(finding: &Finding) -> String {
    let mut finding = finding.clone();
    for part in &mut finding.message {
        if let Part::Path(path) = part {
            let kind = private_kind(path).unwrap_or(PrivacyCategory::Path);
            *part = Part::Text(format!("[hidden: {}]", kind.as_str()));
        }
    }
    finding.sentence(Paths::Revealed)
}

/// A label as it will be; its line is not known yet.
fn new_field(name: &str, value: FieldValue, items: Option<Vec<Item>>) -> Field {
    Field {
        key: name.to_string(),
        value,
        line: 1,
        unquoted: false,
        items,
    }
}

/// What the settings say about a document of one type.
struct Judge<'a> {
    path: TreePath,
    rule: &'a TypeRule,
    settings: &'a Config,
}

impl Judge<'_> {
    /// Whether the value is written without quotes, as a date or a number is,
    /// and what is worth a look. Fails if the label may not get this.
    fn allows(
        &self,
        label: &str,
        wish: &Wish,
        old: Option<&Field>,
    ) -> Result<(bool, Vec<String>), String> {
        let form = |name: &str| self.settings.label(name).map(|label| label.form);
        let field = match wish {
            // What is there may always go; a needed label is looked at later.
            Wish::Remove | Wish::Take(_) => return Ok((false, Vec::new())),
            Wish::Set(value) => new_field(label, FieldValue::Scalar(value.clone()), None),
            Wish::Add(entry) => {
                let item = Item {
                    text: entry.clone(),
                    unquoted: false,
                    line: 1,
                };
                new_field(label, FieldValue::Complex, Some(vec![item]))
            }
            Wish::Rename(new) => Field {
                key: new.clone(),
                ..old.map_or_else(|| new_field(new, FieldValue::Null, None), Field::clone)
            },
        };
        let name = field.key.as_str();
        if !self.settings.may_carry(self.rule, name) {
            let what = with_article(&self.rule.name).replacen('a', "A", 1);
            let own = self.rule.required.iter().chain(&self.rule.optional);
            let mut all: Vec<&str> = Vec::new();
            for one in own.chain(&self.settings.always_optional) {
                if !all.contains(&one.as_str()) {
                    all.push(one);
                }
            }
            return Err(format!(
                "{what} has no label \"{}\". Labels: {}.",
                hidden(name),
                all.join(", ")
            ));
        }
        if form(name) == Some(Form::ListOfWords) && matches!(wish, Wish::Set(_)) {
            return Err(format!(
                "{name} is a list. Use {name}+= or {name}-= for one entry."
            ));
        }
        let findings = check_value(&self.path, self.rule, &field, self.settings);
        if let Some(fault) = findings.iter().find(|f| f.level == Level::Fault) {
            return Err(said(fault));
        }
        let hints = findings.iter().map(said);
        let is_plain = matches!(form(name), Some(Form::Date | Form::Number));
        Ok((is_plain, hints.collect()))
    }

    /// Says so if the document lies outside the folders of its type.
    fn other_folder(&self) -> Option<String> {
        let own = self.rule.folder.as_ref()?;
        let path = self.path.display();
        let lies_in = |folder: &String| {
            let rest = path.strip_prefix(folder.trim_end_matches('/'));
            rest.is_some_and(|rest| rest.starts_with('/'))
        };
        let settings = self.settings;
        let mut right = self.rule.also_in.iter().chain(&settings.matters);
        if lies_in(own) || lies_in(&settings.inbox) || right.any(lies_in) {
            return None;
        }
        Some(format!("lies outside {own}/. Move it with lore move."))
    }
}

/// Says where the name of a label stands indented too, below another label.
fn indented(text: &str, label: &str) -> Option<String> {
    let mut lines = text.lines().enumerate().skip(1);
    let found = lines
        .by_ref()
        .take_while(|(_, line)| !matches!(line.trim_end(), "---" | "..."))
        .find(|(_, line)| {
            let bare = line.trim_start();
            let rest = bare.strip_prefix(label).unwrap_or_default();
            bare.len() < line.len() && rest.starts_with(':')
        });
    let (at, _) = found?;
    Some(format!(
        "the indented {label} in line {} is not a label",
        at + 1
    ))
}

/// The lines that change in the document `name`.
pub fn shown_lines(name: &str, lines: &[LineChange]) -> String {
    let mut out = String::new();
    for change in lines {
        let line = change.line;
        out += &match (&change.old, &change.new) {
            (Some(old), Some(new)) => {
                let (old, new) = (shown(old), shown(new));
                // The name of the label is said once if it stays.
                let same = old.split_once(": ").and_then(|(name, _)| {
                    let rest = new.strip_prefix(name)?;
                    rest.strip_prefix(": ")
                });
                format!("{name}:{line}: {old} -> {}\n", same.unwrap_or(&new))
            }
            (Some(old), None) => format!("{name}:{line}: {} -> (removed)\n", shown(old)),
            (None, new) => {
                let new = shown(new.as_deref().unwrap_or_default());
                format!("{name}: + {new} (new line {line})\n")
            }
        };
    }
    out
}

/// The lines that change in a document, or why none does.
fn preview(plan: &Planned, wishes: &Wishes) -> String {
    let name = &plan.seen.name;
    let mut out = shown_lines(name, &plan.lines);
    if plan.lines.is_empty() {
        let reasons = wishes.iter().map(|(label, wish)| match wish {
            Wish::Set(value) => format!("{label} is {} already", hidden(value)),
            Wish::Remove => format!("{label} is not there"),
            Wish::Add(entry) => format!("{label} has {} already", hidden(entry)),
            Wish::Take(entry) => format!("{label} has no {}", hidden(entry)),
            Wish::Rename(new) => format!("{new} is there already"),
        });
        let reasons: Vec<String> = reasons.collect();
        out += &format!("{name}: Nothing to change: {}.\n", reasons.join("; "));
    }
    for note in &plan.notes {
        out += &format!("{name}: {note}\n");
    }
    out
}

/// A line of the labels without its indentation, and without a private value.
fn shown(line: &str) -> String {
    let line = line.trim();
    let all = hidden(line);
    match line.split_once(": ") {
        Some((name, _)) if all != line && private_kind(name).is_none() => format!("{name}: {all}"),
        _ => all,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<SetArgs, String> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        match parse(&args) {
            Ok(Parsed::Run(args)) => Ok(args),
            Ok(Parsed::Help(_)) => Err("help".to_string()),
            Err(e) => Err(e.message),
        }
    }

    #[test]
    fn files_and_wishes_are_told_apart() {
        let args = parsed(&[
            "a.md",
            "ends=2028-03-31",
            "note=",
            "tags+=x",
            "tags-=y=z",
            "b/c=d.md",
            "--rename",
            "old=new",
            "--preview=p=1.json",
            "--write",
            "--",
            "e=f",
        ]);
        let wish = |label: &str, wish| (label.to_string(), wish);
        let expected = SetArgs {
            files: ["a.md", "b/c=d.md", "e=f"].map(PathBuf::from).to_vec(),
            wishes: vec![
                wish("ends", Wish::Set("2028-03-31".to_string())),
                wish("note", Wish::Remove),
                wish("tags", Wish::Add("x".to_string())),
                wish("tags", Wish::Take("y=z".to_string())),
                wish("old", Wish::Rename("new".to_string())),
            ],
            preview: PreviewArgs {
                save: None,
                given: Some(PathBuf::from("p=1.json")),
            },
            write: true,
        };
        assert_eq!(args, Ok(expected));
    }

    #[test]
    fn a_wrong_call_is_refused() {
        for (args, message) in [
            (&["a.md"][..], "name at least one label, as LABEL=VALUE"),
            (&["ends=1"], "name at least one file"),
            (&["a.md", "ends=1", "ends=2"], "ends is given twice"),
            (&["a.md", "tags=", "tags+=a"], "tags is given twice"),
            (&["a.md", "tags+="], "tags needs an entry behind the ="),
            (&["a.md", "--rename", "a"], "--rename needs OLD=NEW"),
            (&["a.md", "--rename=a=a"], "--rename needs OLD=NEW"),
            (&["a.md", "--rename"], "--rename needs a value"),
            (&["a.md", "--wrte"], "unknown option --wrte"),
            (&["a.md", "--write=yes"], "unknown option --write"),
            (&["a.md", "--preview="], "--preview needs a value"),
            (
                &["--preview", "a", "--preview=b"],
                "--preview is given twice",
            ),
            (
                &["a.md", "a=1", "--save-preview", "p", "--write"],
                "--save-preview does not go together with --write",
            ),
            (
                &["a.md", "a=1", "--save-preview=p", "--preview=p"],
                "--save-preview does not go together with --preview",
            ),
        ] {
            assert_eq!(parsed(args), Err(message.to_string()), "{args:?}");
        }
    }

    #[test]
    fn a_line_with_a_private_value_keeps_only_its_name() {
        // Put together here, so that no file of this repository holds a key.
        let key = ["ghp_", &"a1B2".repeat(9)].concat();
        for (line, expected) in [
            ("note: KEY # old", "note: [hidden: secret]"),
            ("  - KEY", "[hidden: secret]"),
            ("KEY: a", "[hidden: secret]"),
            ("  - b", "- b"),
        ] {
            assert_eq!(shown(&line.replace("KEY", &key)), expected);
        }
    }

    #[test]
    fn an_indented_name_is_no_label() {
        let text = "---\nstatus: a\nmeta:\n  status: b\n---\n  title: c\n";
        let note = "the indented status in line 4 is not a label";
        assert_eq!(indented(text, "status").as_deref(), Some(note));
        assert_eq!(indented(text, "meta"), None);
        assert_eq!(indented(text, "title"), None);
    }
}
