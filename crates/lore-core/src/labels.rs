//! The checks of one document's labels, its age, its folder and its name.

use std::collections::BTreeMap;

use crate::config::{did_you_mean, Config, Form, NameForm, TypeRule, ALWAYS_REQUIRED};
use crate::date::Date;
use crate::frontmatter::{Field, FieldValue, Fields};
use crate::layers::Layer;
use crate::links::{is_drive_path, is_unc_path};
use crate::privacy::may_be_private;
use crate::report::{Check, Fact, Finding, TreePath};

const LAST_REVIEWED: &str = "last_reviewed";

/// Whether the label holds anything.
pub(crate) fn has_value(field: Option<&Field>) -> bool {
    match field.map(|field| &field.value) {
        None | Some(FieldValue::Null | FieldValue::Empty) => false,
        Some(FieldValue::Scalar(text)) => !text.trim().is_empty(),
        Some(FieldValue::Complex) => true,
    }
}

/// Checks the labels of a document that has a `type`, or gets it from its
/// folder, and by its type also its age, its folder and its name.
pub(crate) fn check_labels(
    path: &TreePath,
    labels: &Fields,
    settings: &Config,
    as_of: Date,
    findings: &mut Vec<Finding>,
) {
    let mut document = Labelled {
        path,
        labels,
        settings,
        findings,
    };
    let field = document.field("type").filter(|f| has_value(Some(f)));
    let rule = match field {
        Some(field) => document.known_type(field),
        None => settings.type_by_folder(&path.display()),
    };
    let Some(rule) = rule else {
        return;
    };
    let fits_folder = field.is_none_or(|field| document.fits_folder(field));
    document.missing(rule);
    for field in &labels.fields {
        if field.key != "type" && has_value(Some(field)) {
            document.value(rule, field);
        }
    }
    document.closing_word(rule);
    document.age(rule, as_of);
    if fits_folder {
        document.folder(rule);
    }
    document.file_name(rule);
}

/// Checks only that the label `type` of a record says what its folder says.
pub(crate) fn check_type(
    path: &TreePath,
    labels: &Fields,
    settings: &Config,
    findings: &mut Vec<Finding>,
) {
    let mut document = Labelled {
        path,
        labels,
        settings,
        findings,
    };
    if let Some(field) = document.field("type").filter(|f| has_value(Some(f))) {
        document.fits_folder(field);
    }
}

/// What `lore check` would say about one label of a document of the type
/// `rule` at `path`, also before the label is written there: whether the type
/// has it, its form, the allowed words, the tags, and for `type` whether
/// `lore.yaml` has that type. A fault forbids the value; a hint does not. A
/// label without a value gives nothing.
pub fn check_value(
    path: &TreePath,
    rule: &TypeRule,
    field: &Field,
    settings: &Config,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    if has_value(Some(field)) {
        let mut document = Labelled {
            path,
            labels: &Fields::default(),
            settings,
            findings: &mut findings,
        };
        if field.key == "type" {
            if document.known_type(field).is_some() {
                document.fits_folder(field);
            }
        } else {
            document.value(rule, field);
        }
    }
    findings
}

/// `a` or `an`, whichever fits before `word`.
fn article(word: &str) -> &'static str {
    match word.chars().next() {
        Some(c) if "aeiou".contains(c.to_ascii_lowercase()) => "an",
        _ => "a",
    }
}

/// [`article`] as the first word of a sentence.
pub(crate) fn article_first(word: &str) -> &'static str {
    match article(word) {
        "an" => "An",
        _ => "A",
    }
}

/// The value in quotes behind a blank, or nothing if it may be private. A
/// message must be clear without it.
pub(crate) fn quoted(value: &str) -> String {
    const LONGEST: usize = 80;
    let value = value.trim();
    // A date with slashes is no path.
    let is_date = value.chars().all(|c| c.is_ascii_digit() || c == '/');
    if !is_date && may_be_private(value) {
        return String::new();
    }
    // A line break or another control sign would tear the report apart.
    let mut shown: String = value.chars().filter(|c| !c.is_control()).collect();
    if let Some((cut, _)) = shown.char_indices().nth(LONGEST) {
        shown.truncate(cut);
        shown.push_str("...");
    }
    format!(" \"{shown}\"")
}

/// The one value of a label that holds no list.
fn one_value(field: &Field) -> Option<&str> {
    match &field.value {
        FieldValue::Scalar(text) => Some(text.trim()),
        _ => None,
    }
}

struct Labelled<'a> {
    path: &'a TreePath,
    labels: &'a Fields,
    settings: &'a Config,
    findings: &'a mut Vec<Finding>,
}

impl<'a> Labelled<'a> {
    fn field(&self, name: &str) -> Option<&'a Field> {
        self.labels.fields.iter().find(|field| field.key == name)
    }

    fn fault(&mut self, field: &Field, code: &'static str, message: String) {
        self.fault_of(field, code, message, None);
    }

    /// A fault against a rule that the layer `from` gives.
    fn fault_of(
        &mut self,
        field: &Field,
        code: &'static str,
        message: String,
        from: Option<&Layer>,
    ) {
        self.findings.push(
            Finding::new(Check::Labels, code, self.path.clone())
                .at(field.line)
                .with(Fact::Field(field.key.clone()))
                .say(message)
                .ruled_by(from),
        );
    }

    fn hint(&mut self, field: &Field, code: &'static str, message: String) {
        self.hint_of(field, code, message, None);
    }

    /// A hint about a rule that the layer `from` gives.
    fn hint_of(
        &mut self,
        field: &Field,
        code: &'static str,
        message: String,
        from: Option<&Layer>,
    ) {
        self.findings.push(
            Finding::hint(Check::Labels, code, self.path.clone())
                .at(field.line)
                .with(Fact::Field(field.key.clone()))
                .say(message)
                .ruled_by(from),
        );
    }

    /// The type that the label `type` names. Without one, says why.
    fn known_type(&mut self, field: &Field) -> Option<&'a TypeRule> {
        let settings = self.settings;
        let Some(name) = one_value(field) else {
            self.fault(field, "wrong-form", "type needs one word.".to_string());
            return None;
        };
        let rule = settings.type_rule(name);
        if rule.is_none() {
            let near = did_you_mean(name, settings.types.iter().map(|t| t.name.as_str()));
            let message = format!("type{} is not in lore.yaml.{near}", quoted(name));
            self.fault(field, "unknown-type", message);
        }
        rule
    }

    /// Whether the label `type` says the same as a folder that gives a type.
    /// If not, says so.
    fn fits_folder(&mut self, field: &Field) -> bool {
        let settings = self.settings;
        let shown = self.path.display();
        let Some(rule) = settings.type_by_folder(&shown) else {
            return true;
        };
        let written = one_value(field);
        if written == Some(rule.name.as_str()) || settings.is_without_labels(&shown) {
            return true;
        }
        let message = format!(
            "type{} does not fit the folder, which gives the type {}. Correct the type, or move \
             the file.",
            quoted(written.unwrap_or_default()),
            rule.name
        );
        let from = settings.layer_of_rule(rule, "folder");
        self.fault_of(field, "type-not-of-folder", message, from);
        false
    }

    fn missing(&mut self, rule: &TypeRule) {
        // Without the label, the folder has given the type.
        let has_type = has_value(self.field("type"));
        let needed = rule.required.iter().filter(|n| has_type || *n != "type");
        let needed: Vec<&str> = needed.map(String::as_str).collect();
        for &name in &needed {
            if has_value(self.field(name)) {
                continue;
            }
            let article = article_first(&rule.name);
            // Lore itself asks for the first three.
            let from = (!ALWAYS_REQUIRED.contains(&name))
                .then(|| self.settings.layer_of_rule(rule, "required"));
            self.findings.push(
                Finding::new(Check::Labels, "missing-label", self.path.clone())
                    .at(1)
                    .with(Fact::Field(name.to_string()))
                    .say(format!(
                        "{name} is missing. {article} {} needs: {}",
                        rule.name,
                        needed.join(", ")
                    ))
                    .ruled_by(from.flatten()),
            );
        }
    }

    fn value(&mut self, rule: &TypeRule, field: &Field) {
        let key = field.key.as_str();
        let Some(label) = self.settings.label(key) else {
            let near = did_you_mean(key, self.settings.labels.iter().map(|l| l.name.as_str()));
            let next = if near.is_empty() {
                " Add it under labels, or remove it."
            } else {
                near.as_str()
            };
            let message = format!("the label{} is not in lore.yaml.{next}", quoted(key));
            self.hint(field, "unknown-label", message);
            return;
        };
        if !self.settings.may_carry(rule, key) {
            let message = format!(
                "{} {} has no label {key}. Remove it, or add it to optional in lore.yaml.",
                article(&rule.name),
                rule.name
            );
            let from = self.settings.layer_of_rule(rule, "optional");
            self.hint_of(field, "label-not-of-type", message, from);
        }
        let from = self.settings.layer_of_label(label, "form");
        match label.form {
            Form::Text => {
                if one_value(field).is_none() {
                    let message = format!("{key} needs one value.");
                    self.fault_of(field, "wrong-form", message, from);
                }
            }
            Form::Date => match one_value(field) {
                Some(text) if Date::parse_iso(text).is_some() => {}
                value => {
                    let message = format!(
                        "{key}{} is not a date. Write a real day as YYYY-MM-DD.",
                        value.map(quoted).unwrap_or_default()
                    );
                    self.fault_of(field, "not-a-date", message, from);
                }
            },
            Form::Number => match one_value(field) {
                Some(text) if is_number(text) => {}
                value => {
                    let next = value.and_then(as_number).map_or_else(
                        || "Write only the number, such as 1234.50.".to_string(),
                        |number| format!("Write {number}."),
                    );
                    let message = format!(
                        "{key}{} is not a number. {next}",
                        value.map(quoted).unwrap_or_default()
                    );
                    self.fault_of(field, "not-a-number", message, from);
                }
            },
            Form::Word => match one_value(field) {
                Some(word) => self.word(rule, field, word, field.line),
                None => {
                    let message = format!("{key} needs one word.");
                    self.fault_of(field, "wrong-form", message, from);
                }
            },
            Form::ListOfWords => match &field.items {
                Some(items) => {
                    for item in items {
                        self.word(rule, field, item.text.trim(), item.line);
                    }
                }
                None => {
                    let message = format!("{key} is not a list of words. Write it as [one, two].");
                    self.fault_of(field, "wrong-form", message, from);
                }
            },
            Form::ListOfIds => match &field.items {
                Some(items) => {
                    for item in items {
                        self.id_item(field, item.text.trim(), item.line);
                    }
                }
                None => {
                    let message =
                        format!("{key} is not a list of ids. Write it as [ADR-0001, ADR-0002].");
                    self.fault_of(field, "wrong-form", message, from);
                }
            },
            Form::Path => self.paths(field),
        }
    }

    /// Checks one identifier of a list, which stands on `line`.
    fn id_item(&mut self, field: &Field, item: &str, line: usize) {
        let key = field.key.as_str();
        let at_line = Field {
            line,
            ..field.clone()
        };
        let is_id = item.chars().any(char::is_alphanumeric)
            && item.chars().all(|c| c.is_alphanumeric() || c == '-');
        if !is_id {
            let message = format!(
                "{key}{} is not an id. Use only letters, digits and hyphens.",
                quoted(item)
            );
            let label = self.settings.label(key);
            let from = label.and_then(|label| self.settings.layer_of_label(label, "form"));
            self.fault_of(&at_line, "wrong-form", message, from);
        }
    }

    /// Checks one word of a label, which stands on `line`.
    fn word(&mut self, rule: &TypeRule, field: &Field, word: &str, line: usize) {
        let key = field.key.as_str();
        let at_line = Field {
            line,
            ..field.clone()
        };
        let is_tag = key == "tags" && !self.settings.tag_list.is_empty();
        let is_allowed = |(name, words): &(String, Vec<String>)| {
            name != key || words.iter().any(|allowed| allowed == word)
        };
        // The words of the type go before the list of all tags.
        if is_tag && rule.allowed.iter().all(is_allowed) {
            self.tag(&at_line, word);
            return;
        }
        if let Some(allowed) = self.settings.allowed_words(rule, key) {
            if !allowed.contains(&word) {
                let message = format!(
                    "{key}{} is not allowed for {} {}. Allowed: {}.{}",
                    quoted(word),
                    article(&rule.name),
                    rule.name,
                    allowed.join(", "),
                    did_you_mean(word, allowed.iter().copied())
                );
                // The words stand at the type, or else at the label.
                let from = if rule.allowed.iter().any(|(name, _)| name == key) {
                    let place = format!("allowed.{key}");
                    self.settings.layer_of_rule(rule, &place)
                } else {
                    let label = self.settings.label(key);
                    label.and_then(|label| self.settings.layer_of_label(label, "words"))
                };
                self.fault_of(&at_line, "wrong-word", message, from);
            }
            return;
        }
        let is_word = word.chars().any(char::is_alphabetic)
            && word
                .chars()
                .all(|c| c.is_alphabetic() || is_mark(c) || c == '-');
        if !is_word {
            let message = format!(
                "{key}{} is not a word. Use only letters and hyphens.",
                quoted(word)
            );
            let label = self.settings.label(key);
            let from = label.and_then(|label| self.settings.layer_of_label(label, "form"));
            self.fault_of(&at_line, "wrong-form", message, from);
        }
    }

    fn tag(&mut self, field: &Field, tag: &str) {
        let list = &self.settings.tag_list;
        if list.iter().any(|known| known.text == tag) {
            return;
        }
        let mut near = did_you_mean(tag, list.iter().map(|known| known.text.as_str()));
        if near.is_empty() {
            // Somebody may have written a word that only explains a tag.
            let wanted = tag.to_lowercase();
            let mut explained = list.iter().filter(|known| {
                known
                    .meaning
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|word| word == wanted)
            });
            if let (Some(only), None) = (explained.next(), explained.next()) {
                near = format!(" Did you mean \"{}\"?", only.text);
            }
        }
        if near.is_empty() {
            near = " Add it to tag_list in lore.yaml, or use one that is there.".to_string();
        }
        let message = format!("tag{} is not in the list.{near}", quoted(tag));
        self.hint(field, "unknown-tag", message);
    }

    /// Reports each path of a label that leads out of the collection. Whether
    /// the others exist is for the check of links.
    fn paths(&mut self, field: &Field) {
        let paths: Vec<(&str, usize)> = match (&field.value, &field.items) {
            (FieldValue::Scalar(text), _) => vec![(text.trim(), field.line)],
            (_, Some(items)) => items.iter().map(|i| (i.text.trim(), i.line)).collect(),
            _ => {
                let message = format!("{} needs the path of a file.", field.key);
                self.fault(field, "wrong-form", message);
                return;
            }
        };
        for (path, line) in paths {
            if leaves(self.path, path) {
                self.findings.push(
                    Finding::new(Check::Labels, "path-leaves", self.path.clone())
                        .at(line)
                        .with(Fact::Field(field.key.clone()))
                        .with(Fact::Target(path.to_string()))
                        .say(format!("{} ", field.key))
                        .say_path(path)
                        .say(" lies outside the collection. Name a file inside it."),
                );
            }
        }
    }

    /// A replaced document no longer holds, so its status should say so.
    fn closing_word(&mut self, rule: &TypeRule) {
        let successor = &rule.successor;
        let replaced = self.field(&successor.label);
        let status = self.field("status").and_then(one_value);
        let (Some(field), Some(status)) = (replaced.filter(|f| has_value(Some(f))), status) else {
            return;
        };
        if status.is_empty()
            || status == successor.closing_word
            || !self.settings.may_carry(rule, "status")
        {
            return;
        }
        let message = format!(
            "{} is set, but status is{}. Write status: {}",
            successor.label,
            match quoted(status) {
                shown if shown.is_empty() => " another word".to_string(),
                shown => shown,
            },
            successor.closing_word
        );
        let from = self.settings.layer_of_rule(rule, "successor");
        self.hint_of(field, "status-still-open", message, from);
    }

    fn age(&mut self, rule: &TypeRule, as_of: Date) {
        let status = self.field("status").and_then(one_value);
        let is_closed = status == Some(rule.successor.closing_word.as_str());
        let Some(field) = self.field(LAST_REVIEWED) else {
            return;
        };
        let Some(reviewed) = one_value(field).and_then(Date::parse_iso) else {
            return;
        };
        let age = as_of.days_since_epoch() - reviewed.days_since_epoch();
        let finding = if age < 0 {
            Finding::new(Check::Freshness, "future-date", self.path.clone()).say(format!(
                "last_reviewed \"{reviewed}\" lies in the future. Write the day of the last \
                 review."
            ))
        } else {
            // A closed document needs no review.
            let longest = rule.max_age_days.filter(|_| !is_closed);
            let Some(longest) = longest.filter(|days| age > i64::from(*days)) else {
                return;
            };
            Finding::hint(Check::Freshness, "stale", self.path.clone())
                .with(Fact::MaxAgeDays(longest))
                .say(format!(
                    "last reviewed {age} days ago, {} {} at most {longest}. Review it, then set \
                     last_reviewed.",
                    article(&rule.name),
                    rule.name
                ))
                .ruled_by(self.settings.layer_of_rule(rule, "max_age_days"))
        };
        self.findings.push(
            finding
                .at(field.line)
                .with(Fact::DocType(rule.name.clone()))
                .with(Fact::LastReviewed(reviewed.to_string()))
                .with(Fact::AgeDays(age)),
        );
    }

    fn folder(&mut self, rule: &TypeRule) {
        let Some(own) = &rule.folder else { return };
        let shown = self.path.display();
        let folder = shown.rsplit_once('/').map_or("", |(folder, _)| folder);
        let is_right = rule
            .also_in
            .iter()
            .chain(&self.settings.matters)
            .chain([own, &self.settings.inbox])
            .any(|right| {
                folder
                    .strip_prefix(right.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            });
        if is_right {
            return;
        }
        let finding = Finding::hint(Check::Files, "wrong-folder", self.path.clone())
            .with(Fact::DocType(rule.name.clone()));
        let finding = if folder.is_empty() {
            finding.say("lies at the top of the collection")
        } else {
            finding.say("lies in ").say_path(format!("{folder}/"))
        };
        self.findings.push(
            finding
                .say(format!(
                    ", but {} {} belongs in ",
                    article(&rule.name),
                    rule.name
                ))
                .say_path(format!("{own}/"))
                .say(". Move it, or name its folder under matters in lore.yaml.")
                .ruled_by(self.settings.layer_of_rule(rule, "folder")),
        );
    }

    fn file_name(&mut self, rule: &TypeRule) {
        let Some(form) = rule.file_name else { return };
        let shown = self.path.display();
        let name = shown.rsplit_once('/').map_or(&*shown, |(_, name)| name);
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let id = self.field("id").and_then(one_value);
        let by_number = id.is_some_and(|id| has_id_number(stem, id));
        if has_name_form(stem, form) || matches!(form, NameForm::Id) && by_number {
            return;
        }
        let (begins, rest) = match form {
            NameForm::Day => (
                "begin with the day, YYYY-MM-DD-, and go on in",
                "The part behind the day must not be empty, and must",
            ),
            NameForm::Month => (
                "begin with the month, YYYY-MM-, without a day, and go on in",
                "The part behind the month must not be empty, and must",
            ),
            NameForm::Plain => ("have no date in front and only", "The name must"),
            NameForm::Id => (
                "begin with the id, such as ADR-0007, and may go on with - and",
                "A part behind the id must not be empty, and must",
            ),
        };
        self.findings.push(
            Finding::hint(Check::Files, "wrong-name", self.path.clone())
                .with(Fact::DocType(rule.name.clone()))
                .say(format!(
                    "{} {}'s name must {begins} small letters, digits and hyphens. {rest} \
                     not begin or end with a hyphen. Rename it with lore move.",
                    article(&rule.name),
                    rule.name
                ))
                .ruled_by(self.settings.layer_of_rule(rule, "file_name")),
        );
    }
}

fn is_number(text: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let text = text.strip_prefix('-').unwrap_or(text);
    match text.split_once('.') {
        Some((whole, rest)) => digits(whole) && digits(rest),
        None => digits(text),
    }
}

/// The number that `text` means in another way of writing, such as `74,30` or
/// `1.234,56`. `None` if it could mean two numbers.
fn as_number(text: &str) -> Option<String> {
    let comma = text.rfind(',')?;
    let point = text.rfind('.');
    let plain = if point.is_some_and(|point| point > comma) {
        text.replace(',', "")
    } else {
        // 1,234 is a thousand to some and little more than one to others.
        if point.is_none() && text.len() - comma == 4 {
            return None;
        }
        text.replace('.', "").replace(',', ".")
    };
    is_number(&plain).then_some(plain)
}

/// Whether the target `written` in the document `from` leads out of the
/// collection. One with a slash in front begins at the collection.
fn leaves(from: &TreePath, written: &str) -> bool {
    if is_drive_path(written) || is_unc_path(written) {
        return true;
    }
    let folders = from.as_bytes().iter().filter(|&&b| b == b'/').count();
    let mut depth = if written.starts_with('/') { 0 } else { folders };
    for part in written.split('/') {
        match part {
            "" | "." => {}
            ".." if depth == 0 => return true,
            ".." => depth -= 1,
            _ => depth += 1,
        }
    }
    false
}

/// Whether the name of a file, without its ending, has the form.
pub fn has_name_form(stem: &str, form: NameForm) -> bool {
    let is_plain = |text: &str| {
        !text.is_empty()
            && !text.starts_with('-')
            && !text.ends_with('-')
            && text.chars().all(|c| {
                (c.is_alphabetic() && !c.is_uppercase())
                    || is_mark(c)
                    || c.is_ascii_digit()
                    || c == '-'
            })
    };
    let after_day = stem.get(..10).filter(|day| Date::parse_iso(day).is_some());
    let after_day = after_day.and_then(|_| stem[10..].strip_prefix('-'));
    let after_month = stem
        .get(..7)
        .filter(|month| Date::parse_iso(&format!("{month}-01")).is_some())
        .and_then(|_| stem[7..].strip_prefix('-'));
    match form {
        NameForm::Day => after_day.is_some_and(is_plain),
        NameForm::Month => after_day.is_none() && after_month.is_some_and(is_plain),
        NameForm::Plain => after_month.is_none() && is_plain(stem),
        NameForm::Id => {
            let mut parts = stem.splitn(3, '-');
            let letters = parts.next().unwrap_or_default();
            let number = parts.next().unwrap_or_default();
            !letters.is_empty()
                && letters.bytes().all(|b| b.is_ascii_uppercase())
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
                && parts.next().is_none_or(is_plain)
        }
    }
}

/// Whether `stem` begins with the number of the id `id` instead of the whole
/// id, as in `0007-readings` for `ADR-0007`. Some projects name their records
/// so. The rest of the name follows the rule of the id form.
fn has_id_number(stem: &str, id: &str) -> bool {
    let Some((letters, number)) = id.split_once('-') else {
        return false;
    };
    let is_id = !letters.is_empty()
        && letters.bytes().all(|b| b.is_ascii_uppercase())
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit());
    is_id && has_name_form(&format!("{letters}-{stem}"), NameForm::Id) && {
        let rest = stem.strip_prefix(number);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    }
}

/// A sign that stands on the letter before it, as in names a Mac has stored.
fn is_mark(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

/// Letters with a sign in one character, each with its letter and the sign.
const COMPOSED: &[(&str, char)] = &[
    ("àaèeìiòoùuǹnỳyẁw", '\u{300}'),
    ("áaéeíióoúuýyćcńnśsźzĺlŕrẃw", '\u{301}'),
    ("âaêeîiôoûuĉcĝgĥhĵjŝsŵwŷy", '\u{302}'),
    ("ãañnõoĩiũuẽe", '\u{303}'),
    ("āaēeīiōoūu", '\u{304}'),
    ("ăaĕeğgĭiŏoŭu", '\u{306}'),
    ("ċcėeġgżz", '\u{307}'),
    ("äaëeïiöoüuÿy", '\u{308}'),
    ("åaůu", '\u{30a}'),
    ("őoűu", '\u{30b}'),
    ("čcďděeňnřršsťtžzǎaǐiǒoǔu", '\u{30c}'),
    ("çcşsţtģgķkļlņnŗr", '\u{327}'),
    ("ąaęeįiųu", '\u{328}'),
];

/// Whether two file names are the same, whichever way a letter with a sign,
/// such as `ü`, is stored in each. Capitals count; for a disk that takes `Car`
/// and `car` for one name, compare both in small letters.
pub fn same_name(a: &str, b: &str) -> bool {
    a == b || decomposed(a) == decomposed(b)
}

/// The name with every sign apart from its letter.
fn decomposed(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    'next: for c in name.chars() {
        // The table holds small letters.
        let small = c.to_lowercase().next().unwrap_or(c);
        for (pairs, mark) in COMPOSED {
            let mut signs = pairs.chars();
            while let (Some(whole), Some(letter)) = (signs.next(), signs.next()) {
                if small == whole {
                    if small == c {
                        out.push(letter);
                    } else {
                        out.extend(letter.to_uppercase());
                    }
                    out.push(*mark);
                    continue 'next;
                }
            }
        }
        out.push(c);
    }
    out
}

/// Reports files and folders of one folder whose names a Mac takes for one.
pub(crate) fn check_names<'a>(
    paths: impl Iterator<Item = &'a TreePath>,
    findings: &mut Vec<Finding>,
) {
    let mut seen: BTreeMap<(&str, String), &str> = BTreeMap::new();
    let mut paths: Vec<&str> = paths.filter_map(TreePath::as_str).collect();
    paths.sort_unstable();
    for path in paths {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let same = decomposed(&name.to_lowercase());
        let Some(first) = seen.insert((folder, same), path) else {
            continue;
        };
        let differ = if first.to_lowercase() == path.to_lowercase() {
            "in capitals"
        } else {
            "in how a letter such as ü is stored"
        };
        findings.push(
            Finding::hint(Check::Files, "same-name", path)
                .with(Fact::Target(first.to_string()))
                .say("and ")
                .say_path(first)
                .say(format!(" differ only {differ}. Rename one.")),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontmatter;
    use crate::report::{Level, Part};

    const SETTINGS: &str = "\
labels:
  status: {form: word, words: {draft: a, stable: b, deprecated: c}}
  kind: {form: word}
  amount: {form: number}
  ends: {form: date}
  last_reviewed: {form: date}
  tags: {form: list of words}
  replaced_by: {form: path}
  resource: {form: path}
always_optional: [tags, replaced_by, resource]
tag_list:
  battery: The battery, in German Akku.
  storage: Where readings are kept.
matters: [buying-a-flat]
types:
  guide:
    folder: guides
    also_in: [runbooks]
    file_name: plain
    required: [status]
    optional: [last_reviewed]
    max_age_days: 30
  insurance:
    required: [kind]
    optional: [amount, ends]
    allowed: {kind: [car, home]}
  bill:
    file_name: day
    optional: [amount]
";

    /// `fault` or `hint`, `line`, message of every finding.
    fn found(path: &str, labels: &str) -> Vec<String> {
        found_with(SETTINGS, path, labels)
    }

    fn found_with(settings: &str, path: &str, labels: &str) -> Vec<String> {
        let settings = Config::parse(settings).unwrap();
        let labels = frontmatter::parse(labels).unwrap();
        let mut findings = Vec::new();
        let as_of = Date::parse_iso("2026-06-30").unwrap();
        check_labels(&path.into(), &labels, &settings, as_of, &mut findings);
        findings.sort();
        findings.iter().map(shown).collect()
    }

    fn shown(finding: &Finding) -> String {
        let message: String = finding
            .message
            .iter()
            .map(|part| match part {
                Part::Text(text) | Part::Path(text) | Part::Call(text) => text.as_str(),
            })
            .collect();
        let level = match finding.level {
            Level::Fault => "stops",
            Level::Hint => "listed",
        };
        match finding.line {
            Some(line) => format!("{level} {line}: {message}"),
            None => format!("{level} {message}"),
        }
    }

    const GUIDE: &str = "type: guide\ntitle: A\ndate: 2026-06-01\nstatus: stable\n";
    const INSURANCE: &str = "type: insurance\ntitle: A\ndate: 2026-06-01\nkind: car\n";

    #[test]
    fn check_1_complete_labels_give_nothing() {
        assert!(found("guides/a.md", GUIDE).is_empty());
        let quoted = "type: \"guide\"\ntitle: A\ndate: '2026-06-01'\nstatus: stable\ntags: []\n";
        assert!(found("guides/a.md", quoted).is_empty());
    }

    #[test]
    fn check_2_a_missing_label_names_what_the_type_needs() {
        assert_eq!(
            found("guides/a.md", "type: guide\ntitle: A\ndate: 2026-06-01\n"),
            ["stops 1: status is missing. A guide needs: type, title, date, status"]
        );
        assert_eq!(
            found("a.md", "type: insurance\ntitle: ' '\ndate:\nkind: car\n"),
            [
                "stops 1: date is missing. An insurance needs: type, title, date, kind",
                "stops 1: title is missing. An insurance needs: type, title, date, kind",
            ]
        );
    }

    #[test]
    fn check_3_an_unknown_tag_is_listed_with_the_nearest() {
        let labels = format!("{GUIDE}tags: [akku, storge, garden]\n");
        assert_eq!(
            found("guides/a.md", &labels),
            [
                "listed 6: tag \"akku\" is not in the list. Did you mean \"battery\"?",
                "listed 6: tag \"garden\" is not in the list. Add it to tag_list in lore.yaml, \
                 or use one that is there.",
                "listed 6: tag \"storge\" is not in the list. Did you mean \"storage\"?",
            ]
        );
    }

    #[test]
    fn the_tags_of_a_type_go_before_the_list_of_all() {
        let own = "    optional: [amount, ends]\n    allowed: {tags: [storage, home], ";
        let settings = SETTINGS.replace("    optional: [amount, ends]\n    allowed: {", own);
        let with = |tags: &str| {
            let labels = format!("{INSURANCE}tags: [{tags}]\n");
            found_with(&settings, "a.md", &labels)
        };
        assert!(with("storage").is_empty());
        assert_eq!(
            with("battery"),
            ["stops 6: tags \"battery\" is not allowed for an insurance. Allowed: storage, home."]
        );
        // What the type allows is still to stand in the list of all.
        assert_eq!(
            with("home"),
            [
                "listed 6: tag \"home\" is not in the list. Add it to tag_list in lore.yaml, or \
                 use one that is there."
            ]
        );
    }

    #[test]
    fn check_38_an_unknown_type_stops_and_an_unknown_label_is_listed() {
        assert_eq!(
            found("a.md", "type: memo\ntitle: A\n"),
            ["stops 2: type \"memo\" is not in lore.yaml."]
        );
        assert_eq!(
            found("a.md", "type: guid\n"),
            ["stops 2: type \"guid\" is not in lore.yaml. Did you mean \"guide\"?"]
        );
        let labels = format!("{GUIDE}titel: B\namount: 1\n");
        assert_eq!(
            found("guides/a.md", &labels),
            [
                "listed 6: the label \"titel\" is not in lore.yaml. Did you mean \"title\"?",
                "listed 7: a guide has no label amount. Remove it, or add it to optional in \
                 lore.yaml.",
            ]
        );
    }

    #[test]
    fn check_39_and_g16_a_wrong_form_or_word_stops() {
        let one = |line: &str| found("a.md", &format!("{INSURANCE}{line}\n"));
        assert_eq!(
            one("amount: 74,30"),
            ["stops 6: amount \"74,30\" is not a number. Write 74.30."]
        );
        assert_eq!(
            one("amount: 1.234,56"),
            ["stops 6: amount \"1.234,56\" is not a number. Write 1234.56."]
        );
        assert_eq!(
            one("amount: 1,234"),
            [
                "stops 6: amount \"1,234\" is not a number. Write only the number, such as \
                 1234.50."
            ]
        );
        assert!(one("amount: -74.30").is_empty());
        assert_eq!(
            one("ends: 2027-02-30"),
            ["stops 6: ends \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD."]
        );
        assert_eq!(
            one("ends: [2027-02-28]"),
            ["stops 6: ends is not a date. Write a real day as YYYY-MM-DD."]
        );
        assert_eq!(
            found("a.md", &INSURANCE.replace("car", "motor")),
            ["stops 5: kind \"motor\" is not allowed for an insurance. Allowed: car, home."]
        );
        assert_eq!(
            one("tags: battery"),
            ["stops 6: tags is not a list of words. Write it as [one, two]."]
        );
    }

    #[test]
    fn a_value_that_may_be_private_is_not_shown() {
        let labels = format!("{INSURANCE}ends: jo.test@corp.test\n");
        assert_eq!(
            found("a.md", &labels),
            ["stops 6: ends is not a date. Write a real day as YYYY-MM-DD."]
        );
        let labels = format!("{INSURANCE}ends: 28/02/2027\n");
        assert_eq!(
            found("a.md", &labels),
            ["stops 6: ends \"28/02/2027\" is not a date. Write a real day as YYYY-MM-DD."]
        );
    }

    #[test]
    fn g17_a_path_out_of_the_collection_stops() {
        let labels = format!("{GUIDE}resource: [a.pdf, ../../b.pdf]\nreplaced_by: /../c.md\n");
        assert_eq!(
            found("guides/a.md", &labels.replace("stable", "deprecated")),
            [
                "stops 6: resource ../../b.pdf lies outside the collection. Name a file inside \
                 it.",
                "stops 7: replaced_by /../c.md lies outside the collection. Name a file inside \
                 it.",
            ]
        );
    }

    #[test]
    fn point_12_a_replaced_document_needs_the_closing_word() {
        let labels = format!("{GUIDE}replaced_by: b.md\n");
        assert_eq!(
            found("guides/a.md", &labels),
            [
                "listed 6: replaced_by is set, but status is \"stable\". Write status: \
                 deprecated"
            ]
        );
        assert!(found("guides/a.md", &labels.replace("stable", "deprecated")).is_empty());
        // A type without a status has nothing to close.
        assert!(found("a.md", &format!("{INSURANCE}replaced_by: b.md\n")).is_empty());
    }

    #[test]
    fn check_42_age_folder_and_name_are_listed() {
        let reviewed = |day: &str| found("guides/a.md", &format!("{GUIDE}last_reviewed: {day}\n"));
        assert!(reviewed("2026-05-31").is_empty());
        assert_eq!(
            reviewed("2026-05-30"),
            [
                "listed 6: last reviewed 31 days ago, a guide at most 30. Review it, then set \
                 last_reviewed."
            ]
        );
        assert_eq!(
            reviewed("2026-07-01"),
            [
                "stops 6: last_reviewed \"2026-07-01\" lies in the future. Write the day of the \
                 last review."
            ]
        );
        // A closed document needs no review, but no date lies in the future.
        let closed = |day: &str| {
            let labels = GUIDE.replace("stable", "deprecated");
            found("guides/a.md", &format!("{labels}last_reviewed: {day}\n"))
        };
        assert!(closed("2020-05-30").is_empty());
        assert_eq!(closed("2026-07-01"), reviewed("2026-07-01"));
        for right in [
            "guides",
            "guides/a",
            "runbooks",
            "buying-a-flat",
            "inbox/new",
        ] {
            assert!(found(&format!("{right}/a.md"), GUIDE).is_empty(), "{right}");
        }
        assert_eq!(
            found("guides-old/a.md", GUIDE),
            [
                "listed lies in guides-old/, but a guide belongs in guides/. Move it, or name \
                 its folder under matters in lore.yaml."
            ]
        );
        assert_eq!(found("a.md", GUIDE).len(), 1);
        assert_eq!(
            found("electricity.md", "type: bill\ntitle: A\ndate: 2026-06-01\n"),
            [
                "listed a bill's name must begin with the day, YYYY-MM-DD-, and go on in small \
                 letters, digits and hyphens. The part behind the day must not be empty, and must \
                 not begin or end with a hyphen. Rename it with lore move."
            ]
        );
    }

    /// Whoever follows the printed rule has a name that is not refused.
    #[test]
    fn check_42_the_rule_for_a_name_says_all_that_is_refused() {
        let bill = "type: bill\ntitle: A\ndate: 2026-06-01\n";
        for name in ["2026-12-08-water-", "2026-12-08--water", "2026-12-08-"] {
            let found = found(&format!("{name}.md"), bill);
            let rule = "must not be empty, and must not begin or end with a hyphen";
            assert!(found[0].contains(rule), "{name}: {found:?}");
        }
        for (form, name, rule) in [
            (
                "month",
                "2026-12-08-water",
                "begin with the month, YYYY-MM-, without a day, and go on in",
            ),
            (
                "month",
                "2026-12-",
                "The part behind the month must not be empty, and must not begin or end",
            ),
            ("plain", "water-", "The name must not begin or end"),
            (
                "id",
                "ADR-0007-",
                "A part behind the id must not be empty, and must not begin or end",
            ),
        ] {
            let settings = format!("types: {{bill: {{file_name: {form}}}}}\n");
            let found = found_with(&settings, &format!("{name}.md"), bill);
            assert!(found[0].contains(rule), "{name}: {found:?}");
        }
    }

    #[test]
    fn point_60_names_have_the_form_of_their_type() {
        for (stem, form, fits) in [
            ("2026-12-08-electricity", NameForm::Day, true),
            ("2026-02-30-electricity", NameForm::Day, false),
            ("2026-12-08", NameForm::Day, false),
            ("2026-12-08-Electricity", NameForm::Day, false),
            ("2026-11-bank", NameForm::Month, true),
            ("2026-13-bank", NameForm::Month, false),
            ("2026-11-17-bank", NameForm::Month, false),
            ("car-until-2026", NameForm::Plain, true),
            ("gebühr", NameForm::Plain, true),
            ("gebu\u{308}hr", NameForm::Plain, true),
            ("2026-11-bank", NameForm::Plain, false),
            ("my guide", NameForm::Plain, false),
            ("Guide", NameForm::Plain, false),
            ("ééééé", NameForm::Day, false),
            ("ADR-0007-store-the-readings", NameForm::Id, true),
            ("TSK-012", NameForm::Id, true),
            ("TSK-012-", NameForm::Id, false),
            ("TSK-012-Battery", NameForm::Id, false),
            ("adr-0007-readings", NameForm::Id, false),
            ("ADR-readings", NameForm::Id, false),
            ("0007-readings", NameForm::Id, false),
            ("ADR-0007-readings", NameForm::Plain, false),
        ] {
            assert_eq!(has_name_form(stem, form), fits, "{stem} {form:?}");
        }
    }

    /// A record may be named by the number of its id alone, as in
    /// `0007-readings.md` for `ADR-0007`.
    #[test]
    fn a_record_may_be_named_by_the_number_of_its_id() {
        let settings = "\
labels:
  id: {form: text}
types:
  decision:
    file_name: id
    optional: [id]
";
        let named = |path: &str, id: &str| {
            let mut labels = "type: decision\ntitle: A\ndate: 2026-06-01\n".to_string();
            if !id.is_empty() {
                labels.push_str(&format!("id: {id}\n"));
            }
            found_with(settings, path, &labels)
        };
        for (path, id) in [
            ("decisions/0007-readings.md", "ADR-0007"),
            ("decisions/0007.md", "ADR-0007"),
            ("decisions/ADR-0007-readings.md", "ADR-0007"),
        ] {
            assert!(named(path, id).is_empty(), "{path} {id}");
        }
        for (path, id) in [
            ("decisions/0008-readings.md", "ADR-0007"),
            ("decisions/00071-readings.md", "ADR-0007"),
            ("decisions/0007-Readings.md", "ADR-0007"),
            ("decisions/0007-readings.md", ""),
            ("decisions/0007-readings.md", "0007"),
        ] {
            let found = named(path, id);
            assert_eq!(found.len(), 1, "{path} {id}: {found:?}");
            assert!(
                found[0].starts_with("listed a decision's name must begin with the id"),
                "{path} {id}: {found:?}"
            );
        }
    }

    /// What [`check_value`] says about a value not written yet, for the label
    /// `key` of the type `doc_type`.
    fn new_value(doc_type: &str, key: &str, values: &[&str]) -> Vec<String> {
        let settings = Config::parse(SETTINGS).unwrap();
        let is_list = key == "tags";
        let item = |text: &&str| frontmatter::Item {
            text: text.to_string(),
            unquoted: true,
            line: 7,
        };
        let field = Field {
            key: key.to_string(),
            value: if is_list {
                FieldValue::Complex
            } else {
                FieldValue::Scalar(values[0].to_string())
            },
            line: 7,
            unquoted: !is_list,
            items: is_list.then(|| values.iter().map(item).collect()),
        };
        let rule = settings.type_rule(doc_type).unwrap();
        check_value(&"a.md".into(), rule, &field, &settings)
            .iter()
            .map(shown)
            .collect()
    }

    #[test]
    fn set_4_and_set_5_a_wrong_new_value_stops() {
        assert_eq!(
            new_value("insurance", "kind", &["motor"]),
            ["stops 7: kind \"motor\" is not allowed for an insurance. Allowed: car, home."]
        );
        assert!(new_value("insurance", "kind", &["home"]).is_empty());
        // Without words of the type those of the label count.
        assert_eq!(
            new_value("guide", "status", &["stabel"]),
            [
                "stops 7: status \"stabel\" is not allowed for a guide. Allowed: draft, stable, \
                 deprecated. Did you mean \"stable\"?"
            ]
        );
        assert_eq!(
            new_value("insurance", "ends", &["2027-02-30"]),
            ["stops 7: ends \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD."]
        );
        assert_eq!(
            new_value("bill", "amount", &["74,30"]),
            ["stops 7: amount \"74,30\" is not a number. Write 74.30."]
        );
        assert_eq!(
            new_value("guide", "resource", &["../a.pdf"]),
            ["stops 7: resource ../a.pdf lies outside the collection. Name a file inside it."]
        );
        assert_eq!(
            new_value("guide", "type", &["guid"]),
            ["stops 7: type \"guid\" is not in lore.yaml. Did you mean \"guide\"?"]
        );
        assert!(new_value("guide", "type", &["bill"]).is_empty());
    }

    #[test]
    fn set_19_every_text_fits_a_label_of_the_form_text() {
        for text in ["2026", "yes", "null", "2026-06-01"] {
            assert!(new_value("guide", "title", &[text]).is_empty(), "{text}");
        }
        assert!(new_value("bill", "amount", &["2026"]).is_empty());
        assert!(new_value("insurance", "ends", &["2026-06-01"]).is_empty());
    }

    #[test]
    fn a_new_value_may_give_only_a_hint_or_nothing() {
        assert_eq!(
            new_value("guide", "tags", &["battery", "akku"]),
            ["listed 7: tag \"akku\" is not in the list. Did you mean \"battery\"?"]
        );
        assert_eq!(new_value("guide", "amount", &["5"]).len(), 1);
        // An empty value removes the label, which is for the caller to judge.
        assert!(new_value("insurance", "ends", &[" "]).is_empty());
    }

    #[test]
    fn g34_a_name_is_the_same_however_an_umlaut_is_stored() {
        for (a, b, same) in [
            ("Geb\u{fc}hr.md", "Gebu\u{308}hr.md", true),
            ("\u{dc}bersicht.md", "U\u{308}bersicht.md", true),
            ("car.md", "car.md", true),
            ("geb\u{fc}hr.md", "gebuhr.md", false),
            ("\u{dc}bersicht.md", "u\u{308}bersicht.md", false),
            ("Car.md", "car.md", false),
        ] {
            assert_eq!(same_name(a, b), same, "{a} {b}");
        }
    }

    #[test]
    fn g15_and_g34_names_that_a_mac_takes_for_one_are_listed() {
        // A Mac cannot hold such pairs, so the names stand here alone.
        let paths: Vec<TreePath> = [
            "insurance/Car.md",
            "insurance/car.md",
            "bills/geb\u{fc}hr.md",
            "bills/gebu\u{308}hr.md",
            "other/car.md",
            "bills",
            "Bills",
        ]
        .map(TreePath::from)
        .to_vec();
        let mut findings = Vec::new();
        check_names(paths.iter(), &mut findings);
        let seen: Vec<String> = findings
            .iter()
            .map(|f| format!("{} {}", f.path.display(), shown(f)))
            .collect();
        assert_eq!(
            seen,
            [
                "bills listed and Bills differ only in capitals. Rename one.",
                "bills/geb\u{fc}hr.md listed and bills/gebu\u{308}hr.md differ only in how a \
                 letter such as ü is stored. Rename one.",
                "insurance/car.md listed and insurance/Car.md differ only in capitals. Rename \
                 one.",
            ]
        );
    }

    #[test]
    fn g36_and_g37_backslashes_and_drive_letters_in_labels() {
        let deprecated_guide = GUIDE.replace("status: stable", "status: deprecated");
        let labels = format!(
            "{deprecated_guide}\
             resource: ['bills\\car.pdf', 'C:/docs/car.pdf', 'C:\\docs\\car.pdf', 'C:car.pdf']\n\
             replaced_by: '\\\\server\\share\\next.md'\n"
        );
        // Drive letters and UNC shares leave the collection on every system;
        // a relative name with a backslash is checked against real files by
        // `links` so existing Unix files stay reachable.
        assert_eq!(
            found("guides/a.md", &labels),
            [
                "stops 6: resource C:/docs/car.pdf lies outside the collection. Name a file \
                 inside it.",
                "stops 6: resource C:\\docs\\car.pdf lies outside the collection. Name a file \
                 inside it.",
                "stops 6: resource C:car.pdf lies outside the collection. Name a file inside it.",
                "stops 7: replaced_by \\\\server\\share\\next.md lies outside the collection. \
                 Name a file inside it.",
            ]
        );
        assert_eq!(
            new_value("guide", "resource", &["C:/docs/car.pdf"]),
            ["stops 7: resource C:/docs/car.pdf lies outside the collection. Name a file inside \
              it."]
        );
    }
}
