//! Works out a new document: its place, its name and its labels.

use std::path::Path;

use lore_core::config::{did_you_mean, NameForm, TypeRule};
use lore_core::frontmatter::{self, FieldValue, Split};
use lore_core::labels::has_name_form;
use lore_core::privacy::hidden;
use lore_core::{Config, Date};

use crate::init::{is_codeflow, CODEFLOW};
use crate::lines::{self, Change, Value};
use crate::write::{self, Stopped};

/// The longest name of a document, without its ending.
const LONGEST: usize = 80;

/// What the call asks for.
#[derive(Clone, Copy, Debug)]
pub struct Wanted<'a> {
    pub doc_type: &'a str,
    pub title: &'a str,
    pub date: Option<&'a str>,
    /// A name for the file in place of the one from the title.
    pub name: Option<&'a str>,
}

/// A document that is not written yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// Its path from the folder of the collection.
    pub path: String,
    pub text: String,
    /// The labels that the type needs and that are still empty.
    pub to_fill: Vec<String>,
    /// The folder that has to be made, with `/` at its end.
    pub new_folder: Option<String>,
    pub sections: Vec<String>,
    /// How the name came about, if it is not simply the title.
    pub notes: Vec<String>,
}

/// Records that CodeFlow makes and numbers itself, and how it names them.
const OF_CODEFLOW: [(&str, &str); 4] = [
    ("task", "Tasks are"),
    ("epic", "Epics are"),
    ("spec", "Specs are"),
    ("feedback", "Feedback is"),
];

/// Names that Windows keeps for devices, whatever ending follows.
fn is_reserved(stem: &str) -> bool {
    let is_numbered = |device: &str| {
        let number = stem.strip_prefix(device);
        number.is_some_and(|n| n.len() == 1 && n.chars().all(|c| ('1'..='9').contains(&c)))
    };
    matches!(stem, "con" | "prn" | "aux" | "nul") || is_numbered("com") || is_numbered("lpt")
}

/// Works out the document and changes nothing.
pub fn draft(root: &Path, settings: &Config, wanted: Wanted) -> Result<Draft, String> {
    let title = wanted.title.trim();
    let rule = rule_of(root, settings, wanted.doc_type)?;
    let (file, notes) = file_name(root, settings, rule, wanted, "--date")?;
    let path = in_folder(rule, &file);
    is_wanted(settings, &path)?;
    let folder = rule.folder.as_deref().unwrap_or_default();
    let has_folder = is_free(root, folder, &file, &path)?;
    let (text, to_fill) = text(rule, title, wanted.date, true)?;
    Ok(Draft {
        path,
        text,
        to_fill,
        new_folder: (!has_folder).then(|| format!("{folder}/")),
        sections: rule.sections.clone(),
        notes,
    })
}

/// The type `doc_type`, if Lore may make a document of it.
pub fn rule_of<'a>(
    root: &Path,
    settings: &'a Config,
    doc_type: &str,
) -> Result<&'a TypeRule, String> {
    let owner = settings.type_rule(doc_type).and_then(|rule| rule.owner);
    if owner.is_some() || is_codeflow(root) {
        if let Some((name, made)) = OF_CODEFLOW.iter().find(|(name, _)| *name == doc_type) {
            return Err(format!("{made} made by codeflow {name} new."));
        }
    }
    let Some(rule) = settings.type_rule(doc_type) else {
        let types: Vec<&str> = settings.types.iter().map(|t| t.name.as_str()).collect();
        let mut next = did_you_mean(doc_type, types.iter().copied());
        if next.is_empty() {
            next = format!(" Types: {}.", types.join(", "));
        }
        let named = hidden(doc_type);
        return Err(format!("Type \"{named}\" is not in lore.yaml.{next}"));
    };
    if let Some(owner) = owner {
        let what = with_article(&rule.name);
        return Err(format!("{what} belongs to {owner}. Make it there."));
    }
    Ok(rule)
}

/// The path of a file with the name `file` in the folder of the type.
pub fn in_folder(rule: &TypeRule, file: &str) -> String {
    match rule.folder.as_deref().unwrap_or_default() {
        "" => file.to_string(),
        folder => format!("{folder}/{file}"),
    }
}

/// Fails if the settings exclude the new file `path`.
pub fn is_wanted(settings: &Config, path: &str) -> Result<(), String> {
    match settings.is_excluded(path) {
        true => Err(format!(
            "{path} is excluded in lore.yaml. Give another name with --name."
        )),
        false => Ok(()),
    }
}

/// Writes the document, and its folder if that is missing.
pub fn write(root: &Path, draft: &Draft) -> Result<(), Stopped> {
    write::create(root, Path::new(&draft.path), draft.text.as_bytes()).map_err(|mut stopped| {
        if stopped.next == "Give another name." {
            stopped.next = "Give another name with --name.".to_string();
        }
        stopped
    })
}

/// The text in small letters, digits and hyphens.
fn stem_of(text: &str) -> String {
    let mut stem = String::new();
    for c in text.to_lowercase().chars() {
        // A letter may be stored with its sign behind it.
        let is_mark = ('\u{300}'..='\u{36f}').contains(&c);
        let is_letter = c.is_alphabetic() && !c.is_uppercase();
        let is_in_word = !stem.is_empty() && !stem.ends_with('-');
        if is_letter || c.is_ascii_digit() || (is_mark && is_in_word) {
            stem.push(c);
        } else if is_in_word {
            stem.push('-');
        }
    }
    stem.trim_end_matches('-').to_string()
}

/// The name of the file, and how it came about. `date_by` is how the call gives
/// the date.
pub fn file_name(
    root: &Path,
    settings: &Config,
    rule: &TypeRule,
    wanted: Wanted,
    date_by: &str,
) -> Result<(String, Vec<String>), String> {
    let title = wanted.title;
    if stem_of(title).is_empty() {
        return Err("A title needs at least one letter or digit.".to_string());
    }
    if let Some(date) = wanted.date.filter(|date| Date::parse_iso(date).is_none()) {
        return Err(format!(
            "date \"{}\" is not a date. Write a real day as YYYY-MM-DD.",
            hidden(date)
        ));
    }
    let mut notes = Vec::new();
    let given = wanted
        .name
        .map(|name| name.strip_suffix(".md").unwrap_or(name));
    if given.is_some_and(|name| name.contains(['/', '\\'])) {
        return Err("--name takes the name of a file, without a folder.".to_string());
    }
    let source = given.unwrap_or(title);
    let mut stem = stem_of(source);
    if stem.is_empty() {
        return Err("A name needs at least one letter or digit.".to_string());
    }
    let what = with_article(&rule.name);
    let front = match rule.file_name {
        Some(NameForm::Day) => 10,
        Some(NameForm::Month) => 7,
        Some(NameForm::Plain) | None => 0,
        Some(NameForm::Id) => {
            let is_of_codeflow = settings.set.as_deref() == Some(CODEFLOW) || is_codeflow(root);
            if is_of_codeflow && rule.name == "decision" {
                let call = "codeflow adr new \"Decision title\"";
                return Err(format!(
                    "Decisions are made in the CodeFlow project, with: {call}"
                ));
            }
            return Err(format!(
                "{what} gets its name from an id, such as ADR-0007, and Lore gives no ids. Make \
                 the file by hand."
            ));
        }
    };
    if front > 0 {
        let Some(date) = wanted.date else {
            return Err(format!("{what} needs {date_by}."));
        };
        let date = &date[..front];
        let is_there = stem
            .strip_prefix(date)
            .is_some_and(|rest| rest.starts_with('-'));
        if !is_there {
            stem = format!("{date}-{stem}");
        }
    }
    let is_cut = stem.chars().count() > LONGEST;
    if is_cut {
        stem = cut(&stem, front);
    }
    if is_reserved(&stem) {
        return Err(format!(
            "\"{stem}\" is a reserved name on Windows. Give another name."
        ));
    }
    if let Some(form) = rule.file_name.filter(|form| !has_name_form(&stem, *form)) {
        let cause = match form {
            NameForm::Plain => format!("The name of {} has no date in front", in_text(&what)),
            _ => format!("{stem}.md has two dates in front"),
        };
        return Err(format!("{cause}. Give another name with --name."));
    }
    let file = format!("{stem}.md");
    let fits = |c: char| c.is_alphanumeric() || c == ' ' || c == '-';
    if !source.chars().all(fits) {
        let kind = if given.is_some() { "Name" } else { "Title" };
        notes.push(format!("{kind} \"{}\" -> {file}", hidden(source)));
    }
    if is_cut {
        notes.push(format!("Name cut to {LONGEST} signs: {file}"));
    }
    Ok((file, notes))
}

/// The name cut at a word, or inside a word that is too long by itself. The
/// date in the first `front` bytes stays.
fn cut(stem: &str, front: usize) -> String {
    let end = stem
        .char_indices()
        .nth(LONGEST)
        .map_or(stem.len(), |(i, _)| i);
    let kept = &stem[..end];
    if stem[end..].starts_with('-') {
        return kept.to_string();
    }
    let at_word = kept.rfind('-').filter(|&i| i > front);
    kept[..at_word.unwrap_or(end)]
        .trim_end_matches('-')
        .to_string()
}

/// Checks that nothing has the name yet, in any spelling, and says whether
/// the folder is there.
pub(crate) fn is_free(root: &Path, folder: &str, file: &str, path: &str) -> Result<bool, String> {
    let mut place = root.to_path_buf();
    for name in Path::new(folder) {
        if let Some((other, _)) = write::other_spelling(&place, name) {
            return Err(format!(
                "{folder}/ exists as {other}. Give the folder the name it has in lore.yaml."
            ));
        }
        place.push(name);
        if place.symlink_metadata().is_err() {
            return Ok(false);
        }
        if !place.is_dir() {
            return Err(format!("{folder} is not a folder."));
        }
    }
    let real_root = root.canonicalize();
    let is_inside = |real: &Path| real_root.as_ref().is_ok_and(|root| real.starts_with(root));
    if !place.canonicalize().is_ok_and(|real| is_inside(&real)) {
        return Err(format!("{folder}/ leads out of the collection."));
    }
    let next = "Give another name with --name.";
    if let Some((other, differ)) = write::other_spelling(&place, file.as_ref()) {
        let folder = &path[..path.len() - file.len()];
        return Err(format!("{folder}{other} exists {differ}. {next}"));
    }
    if place.join(file).symlink_metadata().is_ok() {
        return Err(format!("{path} exists. {next}"));
    }
    Ok(true)
}

/// The document, and the labels that the type needs and that it does not hold.
/// These stand in it without a value if `with_empty` says so.
pub fn text(
    rule: &TypeRule,
    title: &str,
    date: Option<&str>,
    with_empty: bool,
) -> Result<(String, Vec<String>), String> {
    let own_fault = || "Lore's own result did not pass its check. Please report this.".to_string();
    let set = |label: &str, value| (label.to_string(), Change::Set(value));
    let mut changes = vec![
        set("type", Value::Text(rule.name.clone())),
        set("title", Value::Text(title.to_string())),
    ];
    changes.extend(date.map(|date| set("date", Value::Plain(date.to_string()))));
    let edited = lines::change("---\ntype: x\n---\n", &changes)
        .map_err(|_| "A title is one line without control characters.".to_string())?;
    let mut text = edited
        .text
        .strip_suffix("---\n")
        .ok_or_else(own_fault)?
        .to_string();
    let has_value = |label: &str| label == "type" || label == "title" || label == "date";
    let to_fill: Vec<String> = rule
        .required
        .iter()
        .filter(|label| !has_value(label) || (*label == "date" && date.is_none()))
        .cloned()
        .collect();
    for label in to_fill.iter().filter(|_| with_empty) {
        text += &format!("{label}:\n");
    }
    text += &format!("---\n\n# {}\n", as_heading(title));
    for section in &rule.sections {
        text += &format!("\n## {section}\n");
    }
    // The labels are read again before anybody relies on them.
    let Split::Block { yaml, .. } = frontmatter::split(&text) else {
        return Err(own_fault());
    };
    let labels = frontmatter::parse(yaml).map_err(|_| own_fault())?;
    let holds = |label: &str, value: &str| {
        labels.get(label) == Some(&FieldValue::Scalar(value.to_string()))
    };
    let is_right = holds("type", &rule.name)
        && holds("title", title)
        && date.is_none_or(|date| holds("date", date))
        && labels.duplicates.is_empty();
    is_right.then_some((text, to_fill)).ok_or_else(own_fault)
}

/// The title so that Markdown shows it as it is, and reads no link in it.
fn as_heading(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars() {
        if "\\`*_[]<>&#".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `A bill` or `An insurance`.
fn with_article(word: &str) -> String {
    match word.chars().next() {
        Some(c) if "aeiou".contains(c.to_ascii_lowercase()) => format!("An {word}"),
        _ => format!("A {word}"),
    }
}

fn in_text(what: &str) -> String {
    what.replacen('A', "a", 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_5_a_name_keeps_letters_digits_and_hyphens() {
        for (title, stem) in [
            (
                "Replace the battery: station 2/3",
                "replace-the-battery-station-2-3",
            ),
            ("Gebühr für Öl", "gebühr-für-öl"),
            ("Gebu\u{308}hr", "gebu\u{308}hr"),
            ("  --  A_b..c!  ", "a-b-c"),
            ("ÉTÉ 2026", "été-2026"),
            ("電池の交換", "電池の交換"),
            ("\u{308}?!", ""),
        ] {
            assert_eq!(stem_of(title), stem, "{title}");
        }
    }

    #[test]
    fn new_7_a_long_name_is_cut_at_a_word() {
        let long = "word-".repeat(20);
        let long = long.trim_end_matches('-');
        // 80 signs end behind the sixteenth hyphen.
        assert_eq!(cut(long, 0), "word-".repeat(16).trim_end_matches('-'));
        assert_eq!(cut(&"x".repeat(100), 0), "x".repeat(80));
        let dated = format!("2026-12-08-{}", "ü".repeat(100));
        let kept = cut(&dated, 10);
        assert_eq!(kept.chars().count(), 80);
        assert!(kept.starts_with("2026-12-08-ü"));
        let exact = format!("{}-more", "x".repeat(80));
        assert_eq!(cut(&exact, 0), "x".repeat(80));
    }

    #[test]
    fn new_12_the_names_of_devices() {
        for stem in ["con", "aux", "nul", "prn", "com1", "lpt9"] {
            assert!(is_reserved(stem), "{stem}");
        }
        for stem in ["contract", "com", "com10", "com0", "2026-12-08-con"] {
            assert!(!is_reserved(stem), "{stem}");
        }
    }

    #[test]
    fn a_title_in_the_text_is_read_as_it_is() {
        assert_eq!(
            as_heading("Plan [x](gone.md) #2"),
            "Plan \\[x\\](gone.md) \\#2"
        );
    }
}
