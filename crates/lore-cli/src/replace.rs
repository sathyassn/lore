//! `lore replace`: a new document takes the place of an old one, which stays
//! and names its successor.

use std::collections::HashSet;
use std::path::Path;

use lore_core::config::{SuccessorForm, TypeRule};
use lore_core::documents::{read, Document};
use lore_core::find::successors_of;
use lore_core::frontmatter::Fields;
use lore_core::links::new_faults_in_labels;
use lore_core::privacy::hidden;
use lore_core::{Config, Paths, TreePath, CONFIG_FILE};
use lore_edit::new;
use lore_edit::preview::Preview;
use lore_edit::put::{left_by, links_to_replaced, name_of, plan, Wish as Filed};
use lore_edit::write::{self, look, Replacement, Seen};

use crate::args::{answer, ParseError, Parsed};
use crate::command::{Command, Outcome};
use crate::put::{carry, file_as, has_a_note, is_document, nothing_moved, parse, Filing};
use crate::set::{
    change_document, find, holds_value, labels_of, one_value, shown_lines, with_article, Wish,
    Wishes,
};

pub const COMMAND: Option<Command> = Some(Command {
    name: "replace",
    usage: || USAGE.to_string(),
    run: |args| {
        let parsed = parse(args, USAGE).and_then(|parsed| match parsed {
            Parsed::Run(args) if args.files.len() < 2 => Err(ParseError::with_usage(
                "name the old document and the new one, as OLD NEW",
                USAGE,
            )),
            parsed => Ok(parsed),
        });
        answer(parsed, replace)
    },
});

const USAGE: &str = "\
usage: lore replace OLD NEW... --name NAME [--type TYPE] [LABEL=VALUE]...
                    [--folder DIR] [--save-preview FILE | --preview FILE] [--write]
       lore replace OLD NEW.md [--type TYPE] [--folder DIR]
                    [--save-preview FILE | --preview FILE] [--write]

Lets a new document take the place of an old one. The old one stays, names its
successor and, if its type has a status, gets the word for one that no longer
holds. A new paper is filed as lore put does it; several files make one paper. A
Markdown document must be filed already. Without --write it only shows what it
would do.

  --name NAME          the name of the new paper, without an ending
  --type TYPE          the type of the new one, if it is not that of the old one
  LABEL=VALUE          a label of the new paper, as in lore put. None but the type
                       comes from the old one
  LABEL+=ENTRY         one entry of a list, such as tags+=car
  --folder DIR         look for the collection from DIR upwards (default: the
                       current folder)
  --save-preview FILE  also save what was read and what would be written, as
                       names and checksums, in a new file
  --preview FILE       stop before the first write if anything differs from the
                       saved preview; the rest of the call stays the same
  --write              make the replacement

Behind -- every argument is a file, also one with a = in its name.

Links to the old document stay as they are; lore check lists them. If the run
stops in the middle, the same call finishes it.

exit status: 0 done or shown, 2 refused or not finished";

fn replace(args: Filing) -> Result<Outcome, String> {
    if args.write || args.preview.save.is_some() {
        write::check_write_support(write::Platform::current(), write::WriteKind::MoveOrRemove)
            .map_err(|stopped| stopped.message())?;
    }
    let (root, settings) = args.collection()?;
    let names = args.names(&root)?;
    let is_rest = left_by(&root, "replace", &names)?.is_some();
    let (old, news) = args.files.split_first().ok_or("name the old document")?;
    let old_name = name_of(&root, old)?;
    for new in news {
        if name_of(&root, new)? == old_name {
            return Err(
                "A document cannot replace itself. Nothing written. Name another file as NEW."
                    .to_string(),
            );
        }
    }
    let seen = look(&root, old).map_err(|stopped| stopped.message())?;
    let rule = type_of(&seen, &settings)?;
    let old = Old {
        seen: &seen,
        rule,
        is_rest,
    };
    if news.iter().any(|new| is_document(new)) {
        return by_document(&args, &root, &settings, &old);
    }
    has_a_note(news, &settings)?;
    if args.name.is_none() {
        return Err("Give the new one a name with --name.".to_string());
    }
    let new_rule = match &args.doc_type {
        Some(name) => new::rule_of(&root, &settings, name).map_err(nothing_moved)?,
        None => rule,
    };
    // Before all else, because the way on is to replace another document.
    old.has_no_other_successor(None)?;
    let mut filed = file_as(&args, news, &root, &settings, new_rule)?;
    if args.doc_type.is_none() {
        let line = format!("The type {} comes from {}.", rule.name, seen.name);
        filed.notes.insert(0, line);
    }
    let value = match rule.successor.form {
        SuccessorForm::Path => way(&seen.name, &filed.path),
        SuccessorForm::Id => {
            let what = with_article(&rule.name);
            return Err(format!(
                "{} is {what}, and its successor is named by an id. Nothing written. File the \
                 new one first, then name it here.",
                seen.name
            ));
        }
    };
    old.has_no_other_successor(Some(&value))?;
    let changed = old.changed(&value, &settings)?;
    let shown = shown_lines(&seen.name, &changed.lines);
    filed.notes.extend(changed.notes.iter().cloned());
    filed
        .notes
        .extend(links_to_replaced(&root, &settings, &seen.name));
    let wish = Filed {
        command: "replace",
        names: &names,
        papers: filed.papers.clone(),
        note: Some((filed.path.clone(), filed.text.clone())),
        old: (!changed.lines.is_empty()).then(|| Replacement {
            seen: seen.clone(),
            content: changed.text.into_bytes(),
        }),
        write: args.write,
    };
    let saved = args.preview.open()?;
    let plan = plan(&root, &settings, wish, saved.as_ref())?;
    carry(&args, &plan, &filed, &shown)
}

/// The type of the old document, by its label or by its folder.
fn type_of<'a>(seen: &Seen, settings: &'a Config) -> Result<&'a TypeRule, String> {
    let text = String::from_utf8_lossy(&seen.content);
    let labels = labels_of(&text);
    let by_folder = settings.type_by_folder(&seen.name);
    let named = find(&labels, "type").and_then(one_value);
    let rule = named.map_or(by_folder, |name| settings.type_rule(name));
    if let Some(rule) = rule {
        return Ok(rule);
    }
    // The sentence of lore set says more, also about labels nobody can read.
    match change_document(seen, &Vec::new(), settings) {
        Err(fault) => Err(format!("{}: {} Nothing written.", fault.place, fault.cause)),
        Ok(_) => Err(format!("{} has no type. Nothing written.", seen.name)),
    }
}

/// The document that is replaced.
struct Old<'a> {
    seen: &'a Seen,
    rule: &'a TypeRule,
    /// Whether this call finishes an earlier one, which may have written the
    /// name of the successor.
    is_rest: bool,
}

impl Old<'_> {
    /// Refuses a document that names a successor. After a stop it may be the
    /// one of this call, `value`, if that is known yet.
    fn has_no_other_successor(&self, value: Option<&str>) -> Result<(), String> {
        let text = String::from_utf8_lossy(&self.seen.content);
        let labels = labels_of(&text);
        let Some(field) = find(&labels, &self.rule.successor.label) else {
            return Ok(());
        };
        if !holds_value(field) {
            return Ok(());
        }
        let named = one_value(field).unwrap_or("several documents");
        let is_own = value.is_none_or(|value| named == value);
        match self.is_rest && is_own {
            true => Ok(()),
            false => Err(format!(
                "{} was replaced by {}. Replace that one.",
                self.seen.name,
                hidden(named)
            )),
        }
    }

    /// The document with the name of its successor and the word for one that no
    /// longer holds.
    fn changed(&self, value: &str, settings: &Config) -> Result<crate::set::Changed, String> {
        let successor = &self.rule.successor;
        let set = |label: &str, value: &str| (label.to_string(), Wish::Set(value.to_string()));
        let mut wishes = Wishes::new();
        if settings.may_carry(self.rule, "status") {
            wishes.push(set("status", &successor.closing_word));
        }
        wishes.push(set(&successor.label, value));
        change_document(self.seen, &wishes, settings)
            .map_err(|fault| format!("{}: {} Nothing written.", fault.place, fault.cause))
    }
}

/// The path from the folder of the document `from` to the file `to`, both given
/// from the collection.
fn way(from: &str, to: &str) -> String {
    let mut from: Vec<&str> = from.split('/').collect();
    from.pop();
    let to: Vec<&str> = to.split('/').collect();
    let same = from.iter().zip(&to[..to.len() - 1]);
    let same = same.take_while(|(a, b)| a == b).count();
    let up = from[same..].iter().map(|_| "..");
    up.chain(to[same..].iter().copied())
        .collect::<Vec<_>>()
        .join("/")
}

/// The new one is a document that is filed already, so only the old one changes.
fn by_document(
    args: &Filing,
    root: &Path,
    settings: &Config,
    old: &Old,
) -> Result<Outcome, String> {
    let [_, given] = &args.files[..] else {
        return Err(
            "A Markdown document replaces another one by itself. Nothing written. Name one new \
             file."
                .to_string(),
        );
    };
    let name = name_of(root, given)?;
    let shown = lore_core::privacy::show_native_path(Paths::Revealed, Path::new(&name));
    let inbox = format!("{}/", settings.inbox.trim_end_matches('/'));
    if Path::new(&name).is_absolute() || name.starts_with(&inbox) {
        return Err(format!(
            "{shown} is not filed yet. Nothing written. File it first with lore put, then name \
             its new place here."
        ));
    }
    if args.name.is_some() || !args.wishes.is_empty() {
        return Err(format!(
            "{shown} is filed already and keeps its name and its labels. Nothing written. Leave \
             --name and the labels out."
        ));
    }
    if settings.is_excluded(&name) {
        return Err(format!(
            "{shown} is excluded in lore.yaml. Nothing written. Take it off exclude."
        ));
    }
    let new = look(root, given).map_err(|stopped| stopped.message())?;
    let old_name = &old.seen.name;
    if new.name == *old_name {
        return Err(
            "A document cannot replace itself. Nothing written. Name another file as NEW."
                .to_string(),
        );
    }
    let new_rule = type_of(&new, settings)?;
    if let Some(other) = args.doc_type.as_ref().filter(|t| **t != new_rule.name) {
        return Err(format!(
            "{shown} is {}, and the call says {}. Nothing written. Leave --type out, or pass \
             --type {}.",
            with_article(&new_rule.name),
            hidden(other),
            new_rule.name
        ));
    }
    old.has_no_other_successor(None)?;
    if new_rule.name != old.rule.name && args.doc_type.is_none() {
        return Err(format!(
            "{old_name} is {}. The new one would be {}. Give --type to allow it.",
            with_article(&old.rule.name),
            with_article(&new_rule.name)
        ));
    }
    let value = match old.rule.successor.form {
        SuccessorForm::Path => way(old_name, &new.name),
        SuccessorForm::Id => {
            let text = String::from_utf8_lossy(&new.content);
            let labels = labels_of(&text);
            let id = find(&labels, "id").and_then(one_value).map(str::to_string);
            id.ok_or_else(|| format!("{shown} has no id. Nothing written. Give it one first."))?
        }
    };
    let saved = args.preview.open()?;
    let mut now = Preview::new("replace", root);
    now.reads(CONFIG_FILE, settings.source());
    now.reads(old_name, &old.seen.content);
    now.reads(&new.name, &new.content);
    if let Some(saved) = &saved {
        saved.check_read(&now)?;
    }
    let changed = old.changed(&value, settings)?;
    leads_to_no_fault(root, settings, old, &new.name, &changed.text)?;
    now.writes(old_name, Some(changed.text.as_bytes()));
    if let Some(saved) = &saved {
        saved.check(&now)?;
    }
    if let Some(file) = &args.preview.save {
        now.save(file).map_err(|stopped| stopped.message())?;
    }
    let mut out = shown_lines(old_name, &changed.lines);
    for note in &changed.notes {
        out += &format!("{old_name}: {note}\n");
    }
    for note in links_to_replaced(root, settings, old_name) {
        out += &format!("{note}\n");
    }
    if !args.write {
        return Ok(Outcome::done(out + &args.preview.what_next(), 0));
    }
    let change = Replacement {
        seen: old.seen.clone(),
        content: changed.text.into_bytes(),
    };
    match write::replace(&[change]) {
        Ok(()) => Ok(Outcome::done(out, 0)),
        // It is one file, which the message names.
        Err(stopped) => Ok(Outcome::failed(&stopped.message())),
    }
}

/// Refuses a replacement that `lore check` would complain about, and any that
/// leads back to the old document: `lore find` would leave out both.
fn leads_to_no_fault(
    root: &Path,
    settings: &Config,
    old: &Old,
    new: &str,
    text: &str,
) -> Result<(), String> {
    let all = read(root, settings).map_err(|e| e.to_string())?.documents;
    if let Some(chain) = way_back(&all, settings, new, &old.seen.name) {
        return Err(format!(
            "This replacement would create a cycle ({}). Nothing written. Check the successor \
             labels, or name another document.",
            shown_chain(&chain).join(" -> ")
        ));
    }
    let labels = Fields {
        fields: labels_of(text),
        ..Fields::default()
    };
    let path = old.seen.path.clone();
    let faults = new_faults_in_labels(root, settings, &all, &[(path, labels)]);
    let Some(fault) = faults.first() else {
        return Ok(());
    };
    let sentence = fault.sentence(Paths::Revealed);
    Err(format!("{}: {sentence} Nothing written.", old.seen.name))
}

/// The documents from `new` to `old`, if each one names the next as a successor.
fn way_back(all: &[Document], settings: &Config, new: &str, old: &str) -> Option<Vec<String>> {
    let (new, old) = (TreePath::from(new), TreePath::from(old));
    let mut chains = vec![vec![all.iter().find(|document| document.path == new)?]];
    let mut seen = HashSet::from([&new]);
    let mut n = 0;
    while let Some(chain) = chains.get(n).cloned() {
        n += 1;
        for next in successors_of(all, settings, chain.last()?) {
            let longer = [&chain[..], &[next]].concat();
            if next.path == old {
                let names = longer.iter().map(|document| document.path.display());
                return Some(names.map(|name| name.into_owned()).collect());
            }
            if seen.insert(&next.path) {
                chains.push(longer);
            }
        }
    }
    None
}

/// The names of these documents, with their folders if two have the same name.
fn shown_chain(chain: &[String]) -> Vec<&str> {
    let names = chain.iter().map(String::as_str);
    let files = names
        .clone()
        .map(|name| name.rsplit('/').next().unwrap_or(name));
    let different: HashSet<&str> = files.clone().collect();
    match different.len() == chain.len() {
        true => files.collect(),
        false => names.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_successor_is_named_by_its_way_from_the_old_document() {
        for (from, to, expected) in [
            ("insurance/car.md", "insurance/new.md", "new.md"),
            (
                "insurance/car.md",
                "contracts/new.md",
                "../contracts/new.md",
            ),
            ("a.md", "b/c.md", "b/c.md"),
            ("a/b/c.md", "d.md", "../../d.md"),
            ("a/b/c.md", "a/d.md", "../d.md"),
            ("a/c.md", "a/a/d.md", "a/d.md"),
        ] {
            assert_eq!(way(from, to), expected, "{from} to {to}");
        }
    }
}
