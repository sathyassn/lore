//! How settings build on a base that `extends` names: a ready set, or another
//! settings file of the collection.
//!
//! The trees of all layers are joined before they are read, and every key
//! keeps the layer it comes from. The nearer layer wins for each key. Types,
//! labels, tags, checks and the keys of `privacy` are joined by their names,
//! and one type or label again by its keys. A list is replaced as a whole,
//! apart from those that leave something out, which add up.

use std::fmt;

use crate::config::{
    did_you_mean, fault, read_tree, show_name, ConfigError, Entry, Node, Place, Tree,
    ALWAYS_REQUIRED,
};
use crate::glob::Show;

pub const BUILT: bool = true;

/// A set, the settings of a program such as CodeFlow, and `lore.yaml`.
const MOST_LAYERS: usize = 3;

/// A ready set: its name and its `lore.yaml`.
#[derive(Debug, PartialEq, Eq)]
pub struct Set {
    pub name: &'static str,
    pub settings: &'static str,
}

pub const SETS: [Set; 4] = [
    Set {
        name: "technical-project",
        settings: include_str!("../../../sets/technical-project/lore.yaml"),
    },
    Set {
        name: "personal-project",
        settings: include_str!("../../../sets/personal-project/lore.yaml"),
    },
    Set {
        name: "personal-affairs",
        settings: include_str!("../../../sets/personal-affairs/lore.yaml"),
    },
    Set {
        name: "codeflow",
        settings: include_str!("../../../sets/codeflow/lore.yaml"),
    },
];

pub fn set(name: &str) -> Option<&'static Set> {
    SETS.iter().find(|set| set.name == name)
}

/// A layer below the settings file of the collection.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// A ready set, by its name.
    Set(String),
    /// A file, as seen from the folder of the settings file.
    File(String),
}

impl Layer {
    /// The name in an error, where a file may have to be hidden.
    pub(crate) fn shown(&self, show: Show) -> String {
        match self {
            Layer::Set(_) => self.to_string(),
            Layer::File(path) => show_name(path, show),
        }
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Layer::Set(name) => write!(f, "the set {name}"),
            Layer::File(path) => f.write_str(path),
        }
    }
}

/// One entry of a list that all layers add to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    /// The key of the list, such as `exclude` or `allow_paths`.
    pub list: &'static str,
    pub value: String,
    /// The kind of private data that an entry of `allow` names.
    pub kind: Option<String>,
    /// The layer below that gives it, if it is not the settings file itself.
    pub from: Option<Layer>,
}

/// What lies below the settings file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    /// The nearest one first.
    pub layers: Vec<Layer>,
    pub added: Vec<Added>,
}

impl Base {
    pub(crate) fn new(joined: &Node, layers: Vec<Layer>) -> Base {
        let top = entries(joined);
        let mut added = Vec::new();
        for list in ADDED_AT_TOP {
            collect(top, list, &layers, &mut added);
        }
        if let Some(privacy) = top.iter().find(|entry| entry.key == "privacy") {
            for list in ADDED_IN_PRIVACY {
                collect(entries(&privacy.node), list, &layers, &mut added);
            }
        }
        Base { layers, added }
    }

    /// The layer that `place` lies in, if it is not the settings file itself.
    pub(crate) fn layer_of(&self, place: Place) -> Option<&Layer> {
        layer_at(&self.layers, place)
    }
}

/// The lists of which every layer keeps its entries.
pub const ADDED_AT_TOP: [&str; 3] = ["exclude", "exclude_checks", "without_labels"];
pub const ADDED_IN_PRIVACY: [&str; 4] =
    ["allow", "allow_emails", "allow_private_ips", "allow_paths"];

pub(crate) fn layer_at(layers: &[Layer], place: Place) -> Option<&Layer> {
    layers.get(place.layer.checked_sub(1)?)
}

fn entries(node: &Node) -> &[Entry] {
    match &node.value {
        Tree::Map(entries) => entries,
        _ => &[],
    }
}

fn collect(map: &[Entry], list: &'static str, layers: &[Layer], added: &mut Vec<Added>) {
    let entry = map.iter().find(|entry| entry.key == list);
    let Some(Tree::List(items)) = entry.map(|entry| &entry.node.value) else {
        return;
    };
    for item in items {
        let text = |node: &Node| match &node.value {
            Tree::Text(text) => Some(text.clone()),
            _ => None,
        };
        let key = |name: &str| {
            let entry = entries(item).iter().find(|entry| entry.key == name);
            entry.and_then(|entry| text(&entry.node))
        };
        added.push(Added {
            list,
            value: text(item).or_else(|| key("file")).unwrap_or_default(),
            kind: key("kind"),
            from: layer_at(layers, item.line).cloned(),
        });
    }
}

/// Reads the text of a file below the settings file, given its path and how
/// an error shows it. The error says what is wrong with the file.
pub(crate) type ReadFile<'a> = &'a dyn Fn(&str, &str) -> Result<String, String>;

/// Joins `own`, the tree of the settings file, with everything below it.
/// `layers` gets each layer that was found, also if this fails, so that the
/// error can name the one it is about.
pub(crate) fn join(
    own: Node,
    layers: &mut Vec<Layer>,
    show: Show,
    read_file: ReadFile,
) -> Result<Node, ConfigError> {
    let mut trees = vec![own];
    while let Some(entry) = trees.last().and_then(|tree| {
        let mut keys = entries(tree).iter();
        keys.find(|entry| entry.key == "extends")
    }) {
        let line = entry.line;
        let layer = match &entry.node.value {
            Tree::Text(name) if !name.trim().is_empty() => named(name.trim(), line, show)?,
            _ => return fault(line, "extends needs one value."),
        };
        if layers.contains(&layer) {
            return fault(
                line,
                format!(
                    "extends leads in a circle back to {}. Remove one extends.",
                    layer.shown(show)
                ),
            );
        }
        if trees.len() == MOST_LAYERS {
            return fault(
                line,
                format!(
                    "this would be layer {}, and there may be {MOST_LAYERS}. Remove one extends.",
                    MOST_LAYERS + 1
                ),
            );
        }
        let text = match &layer {
            Layer::Set(name) => set(name).map(|set| set.settings.to_string()),
            Layer::File(path) => match read_file(path, &layer.shown(show)) {
                Ok(text) => Some(text),
                Err(why) => return fault(line, format!("extends: {why}")),
            },
        };
        let depth = trees.len();
        layers.push(layer);
        trees.push(read_tree(&text.unwrap_or_default(), depth)?);
    }
    if !layers.is_empty() {
        for tree in &trees {
            can_be_joined(tree)?;
        }
    }
    let mut joined = trees.pop().expect("there is always the first tree");
    while let Some(over) = trees.pop() {
        joined = settings(joined, over, show)?;
    }
    Ok(joined)
}

/// Refuses a value that is no list or no map where entries of the layers are
/// put together. Joined, it would take away what a lower layer gives, and a
/// nearer layer could then hide the mistake.
fn can_be_joined(tree: &Node) -> Result<(), ConfigError> {
    let needs_list = |entry: &Entry| match entry.node.value {
        Tree::List(_) => Ok(()),
        _ => fault(
            entry.line,
            format!("{} needs a list, for example [one, two].", entry.key),
        ),
    };
    for entry in entries(tree) {
        let key = entry.key.as_str();
        match (&entry.node.value, key) {
            _ if ADDED_AT_TOP.contains(&key) => needs_list(entry)?,
            (Tree::List(_), "tag_list") => {}
            (Tree::Map(keys), "privacy") => {
                let mut added = keys.iter().filter(|e| ADDED_IN_PRIVACY.contains(&&*e.key));
                added.try_for_each(needs_list)?;
            }
            (Tree::Map(_), _) => {}
            (_, "privacy" | "tag_list" | "checks") => {
                let message = format!("{key} needs keys of its own below it, each as name: value.");
                return fault(entry.line, message);
            }
            _ => {}
        }
    }
    Ok(())
}

/// The layer that `extends: name` means.
fn named(name: &str, line: Place, show: Show) -> Result<Layer, ConfigError> {
    let begins_with_drive =
        matches!(name.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic());
    if name.contains(['/', '\\'])
        || begins_with_drive
        || name.ends_with(".yaml")
        || name.ends_with(".yml")
    {
        // A slash at either end leaves an empty part.
        let is_outside = begins_with_drive
            || name
                .split('/')
                .any(|part| matches!(part, "" | "." | "..") || part.contains('\\'));
        if is_outside {
            return fault(
                line,
                format!(
                    "extends: \"{}\" is not a file of the collection. Write it as seen from \
                     the settings file, for example .codeflow/lore.yaml.",
                    show_name(name, show)
                ),
            );
        }
        return Ok(Layer::File(name.to_string()));
    }
    if set(name).is_some() {
        return Ok(Layer::Set(name.to_string()));
    }
    let names = SETS.map(|set| set.name);
    fault(
        line,
        format!(
            "extends: there is no set \"{}\".{} The sets: {}. A file is named with its ending, \
             for example .codeflow/lore.yaml.",
            show_name(name, show),
            did_you_mean(name, names.into_iter()),
            names.join(", ")
        ),
    )
}

/// The settings `over` laid on the settings `base`.
fn settings(base: Node, over: Node, show: Show) -> Result<Node, ConfigError> {
    let line = over.line;
    let (mut below, above) = match (base.value, over.value) {
        (Tree::Map(below), Tree::Map(above)) => (below, above),
        (Tree::Nothing, above) => (Vec::new(), above_or_none(above, line)?),
        (below, Tree::Nothing) => {
            return Ok(Node {
                line: base.line,
                value: below,
            })
        }
        // What is not a map at all is for the reader to refuse.
        (Tree::Map(_), value) => return Ok(Node { line, value }),
        (value, _) => {
            return Ok(Node {
                line: base.line,
                value,
            })
        }
    };
    below.retain(|entry| entry.key != "extends");
    if let Some(labels) = above.iter().find(|entry| entry.key == "labels") {
        for label in entries(&labels.node) {
            if matches!(label.node.value, Tree::Nothing) {
                refuse_needed(label)?;
                forget(&mut below, &label.key);
            }
        }
    }
    for entry in above {
        match entry.key.as_str() {
            "labels" => join_named(&mut below, entry, "label", show, |_| false)?,
            "types" => join_named(&mut below, entry, "type", show, |key| {
                matches!(key, "allowed" | "successor")
            })?,
            "tag_list" => {
                let entry = with_names(entry);
                if let Some(old) = below.iter_mut().find(|old| old.key == "tag_list") {
                    let tags = std::mem::replace(&mut old.node.value, Tree::Nothing);
                    old.node.value = names_of(tags);
                }
                put(&mut below, entry, |old, new| join_keys(old, new, |_| false));
            }
            "checks" => put(&mut below, entry, |old, new| {
                join_keys(old, new, |_| false);
            }),
            "privacy" => put(&mut below, entry, |old, new| {
                join_keys(old, new, |key| ADDED_IN_PRIVACY.contains(&key));
            }),
            key if ADDED_AT_TOP.contains(&key) => put(&mut below, entry, add),
            _ => put(&mut below, entry, |old, new| *old = new),
        }
    }
    Ok(Node {
        line,
        value: Tree::Map(below),
    })
}

fn above_or_none(above: Tree, line: Place) -> Result<Vec<Entry>, ConfigError> {
    match above {
        Tree::Map(entries) => Ok(entries),
        Tree::Nothing => Ok(Vec::new()),
        _ => fault(line, "the settings are written as name: value."),
    }
}

/// Refuses to take away a label that every document needs.
fn refuse_needed(label: &Entry) -> Result<(), ConfigError> {
    if ALWAYS_REQUIRED.contains(&label.key.as_str()) {
        let message = format!(
            "every document needs the label {}. It cannot be taken away.",
            label.key
        );
        return fault(label.line, message);
    }
    Ok(())
}

/// Takes the label `name` out of every list below that names it.
fn forget(below: &mut [Entry], name: &str) {
    let is_other = |item: &Node| !matches!(&item.value, Tree::Text(text) if text == name);
    for entry in below {
        match (entry.key.as_str(), &mut entry.node.value) {
            ("always_optional", Tree::List(names)) => names.retain(is_other),
            ("types", Tree::Map(types)) => {
                for rule in types {
                    let Tree::Map(keys) = &mut rule.node.value else {
                        continue;
                    };
                    for key in keys {
                        match (key.key.as_str(), &mut key.node.value) {
                            ("required" | "optional" | "due_labels", Tree::List(names)) => {
                                names.retain(is_other);
                            }
                            ("allowed", Tree::Map(labels)) => {
                                labels.retain(|label| label.key != name);
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Puts `new` into the map `below`: through `join` if the key is there.
fn put(below: &mut Vec<Entry>, new: Entry, join: impl FnOnce(&mut Node, Node)) {
    match below.iter_mut().find(|old| old.key == new.key) {
        Some(old) => {
            old.line = new.line;
            join(&mut old.node, new.node);
        }
        None => below.push(new),
    }
}

/// Joins two maps by their keys. For a key where `goes_deeper` holds, its two
/// values are joined too: maps by their keys, and lists one after the other.
fn join_keys(old: &mut Node, new: Node, goes_deeper: fn(&str) -> bool) {
    let (Tree::Map(below), Tree::Map(_)) = (&mut old.value, &new.value) else {
        *old = new;
        return;
    };
    let Tree::Map(above) = new.value else { return };
    for entry in above {
        let deeper = goes_deeper(&entry.key);
        put(below, entry, |old, new| match &new.value {
            Tree::Map(_) if deeper => join_keys(old, new, |_| false),
            Tree::List(_) if deeper => add(old, new),
            _ => *old = new,
        });
    }
}

/// Adds the entries of the list `new` behind those of `old`.
fn add(old: &mut Node, new: Node) {
    match (&mut old.value, new.value) {
        (Tree::List(below), Tree::List(above)) => below.extend(above),
        (_, value) => {
            *old = Node {
                line: new.line,
                value,
            }
        }
    }
}

/// Joins the labels or types of `new`, each called a `what`, with those below.
/// One without a value is taken away.
fn join_named(
    below: &mut Vec<Entry>,
    new: Entry,
    what: &str,
    show: Show,
    goes_deeper: fn(&str) -> bool,
) -> Result<(), ConfigError> {
    let line = new.line;
    let above = match new.node.value {
        Tree::Map(above) => above,
        // Not a map, so the reader refuses it.
        value => {
            let node = Node {
                line: new.node.line,
                value,
            };
            put(below, Entry { node, ..new }, |old, new| *old = new);
            return Ok(());
        }
    };
    let position = match below.iter().position(|entry| entry.key == new.key) {
        Some(position) => position,
        None => {
            below.push(Entry {
                key: new.key,
                line,
                node: Node {
                    line,
                    value: Tree::Map(Vec::new()),
                },
            });
            below.len() - 1
        }
    };
    // An error about the whole names the nearest layer that has a part in it.
    below[position].line = line;
    let Tree::Map(known) = &mut below[position].node.value else {
        return Ok(());
    };
    for item in above {
        if !matches!(item.node.value, Tree::Nothing) {
            put(known, item, |old, new| join_keys(old, new, goes_deeper));
            continue;
        }
        let count = known.len();
        known.retain(|old| old.key != item.key);
        if known.len() == count {
            let near = did_you_mean(&item.key, known.iter().map(|old| old.key.as_str()));
            let message = format!(
                "\"{}\" without a value takes away a {what}, but no layer below has this \
                 {what}.{near}",
                show_name(&item.key, show)
            );
            return fault(item.line, message);
        }
    }
    Ok(())
}

/// `entry` with a list of words written as a map without meanings.
fn with_names(mut entry: Entry) -> Entry {
    entry.node.value = names_of(entry.node.value);
    entry
}

fn names_of(tree: Tree) -> Tree {
    let is_name = |item: &Node| matches!(&item.value, Tree::Text(text) if !text.trim().is_empty());
    let Tree::List(items) = tree else {
        return tree;
    };
    if !items.iter().all(is_name) {
        return Tree::List(items);
    }
    let entries = items.into_iter().filter_map(|item| match item.value {
        Tree::Text(key) => Some(Entry {
            key,
            line: item.line,
            node: Node {
                line: item.line,
                value: Tree::Nothing,
            },
        }),
        _ => None,
    });
    Tree::Map(entries.collect())
}
