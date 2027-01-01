//! Where a link leads: Markdown links, wikilinks and the paths they name.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::addresses::{self, Mapped, Place};
use crate::config::{Address, Config, SuccessorForm, TypeRule, CONFIG_FILE, OLD_CONFIG_FILE};
use crate::documents::{id_of, Cause, Doc, Document};
use crate::find::leads_back_to;
use crate::folder::cause;
use crate::frontmatter::{FieldValue, Fields};
use crate::markdown::{composed, slugify, slugify_with, Body, Link, LinkKind};
use crate::privacy::is_markdown_path;
use crate::report::{Check, Fact, Finding, Level, Report, TreePath};
use crate::unfinished::UNFINISHED;
use crate::{walk, InputError};

/// Which documents link to each other, by their place in the list.
pub(crate) struct Between {
    /// Whether another document links to it.
    pub inbound: Vec<bool>,
    /// Other documents that mention this document's path in inline code spans
    /// (does not count as a link; named on orphan reports).
    pub cited_in_code: Vec<BTreeSet<TreePath>>,
    /// The documents it links to. Empty unless an index is made.
    pub links_out: Vec<BTreeSet<TreePath>>,
    /// The documents that link to it. Empty unless an index is made.
    pub links_in: Vec<BTreeSet<TreePath>>,
    /// Whether a document's successor chain leads back to itself.
    pub in_circle: Vec<bool>,
}

/// Checks the links of all documents and adds a finding for each broken one.
pub(crate) fn check_links(
    config: &Config,
    docs: &[Doc],
    doc_index: &HashMap<&[u8], usize>,
    resolver: &mut Resolver,
    candidate_paths: &[&[u8]],
    collect_index: bool,
    findings: &mut Vec<Finding>,
) -> Between {
    let root = resolver.root;
    let repository = repository_of(root);
    let names = Names::new(
        resolver.known.difference(&resolver.folders).copied(),
        candidate_paths,
    );
    let mut inbound = vec![false; docs.len()];
    let mut cited_in_code: Vec<BTreeSet<TreePath>> = vec![BTreeSet::new(); docs.len()];
    let mut links_out: Vec<BTreeSet<TreePath>> = if collect_index {
        vec![BTreeSet::new(); docs.len()]
    } else {
        Vec::new()
    };
    let mut links_in: Vec<BTreeSet<TreePath>> = if collect_index {
        vec![BTreeSet::new(); docs.len()]
    } else {
        Vec::new()
    };
    for link in resolver.symlinks {
        // A name that is not valid UTF-8 is not looked up.
        let Some(path) = link.as_str().filter(|path| !config.is_excluded(path)) else {
            continue;
        };
        if real_location(&root.join(path)).is_some_and(|real| !real.starts_with(root)) {
            findings.push(
                Finding::hint(Check::Links, "symlink-leaves-collection", link.clone())
                    .say("a link that leaves the collection. Not read."),
            );
        }
    }
    let (successors, in_circle) = check_labels(docs, doc_index, resolver, repository, findings);
    // How many links lead to each replaced document.
    let mut to_replaced = vec![0; docs.len()];
    // The place of the first `[[Name#^mark]]`, and how many there are.
    let mut first_mark = None;
    let mut marks = 0;
    let top_folders = resolver.top_folders();
    // Website addresses that no setting maps, by their first part: the place of
    // the first one, and how many there are.
    let mut unmapped: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    // The same by host for addresses with a user name in front of the host.
    let mut with_user: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut heading_names = HeadingNames::default();
    let heading_rule = |path: &TreePath| {
        let path = path.as_str()?;
        addresses::heading_rule(&config.addresses, path)
    };
    for (index, doc) in docs.iter().enumerate() {
        let dir = parent(doc.path.as_bytes());
        let native_dir = doc.full.parent().unwrap_or(root);
        let Some(body) = &doc.body else { continue };
        for name in &body.undefined {
            findings.push(
                finding("undefined-reference", doc, name.line, &name.name)
                    .say("nothing defines [")
                    .say_path(&name.name)
                    .say("]. Add a line that defines it, or write the address behind the text."),
            );
        }
        let mut resolved_links: Vec<(&Link, Option<usize>)> = Vec::new();
        let mut row_targets: HashMap<usize, HashSet<usize>> = HashMap::new();
        for link in body.links.iter().chain(&body.html_links) {
            let target_doc = match link.kind {
                LinkKind::Markdown => {
                    let mapped = addresses::map(&config.addresses, &link.target);
                    let resolved = match &mapped {
                        Some(Mapped::To(place)) => resolver.mapped(place, &link.target),
                        Some(Mapped::Leaves) => Resolved::Escapes,
                        Some(Mapped::WithUser(host)) => {
                            let place = (index, link.line, 0);
                            with_user.entry(host.clone()).or_insert(place).2 += 1;
                            Resolved::Skip
                        }
                        None => resolver.markdown(dir, native_dir, repository, &link.target),
                    };
                    let place = match &mapped {
                        Some(Mapped::To(place)) => Some(place),
                        _ => None,
                    };
                    match resolved {
                        Resolved::Skip | Resolved::Outside => None,
                        Resolved::Anchor(fragment) => {
                            let rule = heading_rule(doc.path);
                            let space = space_in(config, rule);
                            if !heading_names.has_anchor(index, body, &fragment, space) {
                                findings.push(no_heading(doc, link, doc.path, rule));
                            }
                            None
                        }
                        Resolved::Unchecked => {
                            findings.push(outside_not_checked(doc, link));
                            None
                        }
                        Resolved::Escapes | Resolved::EscapesByLink => {
                            findings.push(if mapped.is_some() {
                                mapped_outside(doc, link)
                            } else {
                                link_finding("link-escapes-root", doc, link)
                            });
                            None
                        }
                        Resolved::Backslash => {
                            findings.push(link_finding("backslash-in-path", doc, link));
                            None
                        }
                        Resolved::Broken => {
                            let first = first_of_address(&link.target, &top_folders);
                            match (place, first) {
                                (Some(place), _) => {
                                    findings.push(mapped_not_found(doc, link, place));
                                }
                                (None, None) => {
                                    findings.push(link_finding("broken-link", doc, link));
                                }
                                (None, Some(first)) => {
                                    // An encoded slash may be why no entry fits.
                                    if has_encoded_slash(&link.target)
                                        || !addresses::is_partly_set(&config.addresses, &first)
                                    {
                                        unmapped.entry(first).or_insert((index, link.line, 0)).2 +=
                                            1;
                                    }
                                }
                            }
                            None
                        }
                        Resolved::File { path, fragment } => {
                            if split_address(link.target.trim()).0.contains('\\')
                                || path.contains(&b'\\')
                            {
                                findings.push(link_backslash_hint(doc, link));
                            }
                            let target = doc_index.get(path.as_slice()).copied();
                            if let (Some(t), Some(fragment)) = (target, fragment) {
                                let rule = place
                                    .map(|place| place.setting)
                                    .or_else(|| heading_rule(docs[t].path));
                                if let Some(target_body) = &docs[t].body {
                                    let space = space_in(config, rule);
                                    if !heading_names.has_anchor(t, target_body, &fragment, space) {
                                        findings.push(no_heading(doc, link, docs[t].path, rule));
                                    }
                                }
                            }
                            target
                        }
                    }
                }
                LinkKind::Wiki => {
                    let (name, heading) = wiki_parts(&link.target);
                    let target = if name.is_empty() {
                        Some(index)
                    } else if is_drive_path(name) || is_unc_path(name) {
                        findings.push(link_finding("link-escapes-root", doc, link));
                        None
                    } else {
                        match names.find(name).as_slice() {
                            [] => {
                                if name.contains('\\') {
                                    findings.push(link_finding("backslash-in-path", doc, link));
                                } else {
                                    findings.push(unresolved(doc, link));
                                }
                                None
                            }
                            [one] => {
                                if name.contains('\\') || one.contains(&b'\\') {
                                    findings.push(link_backslash_hint(doc, link));
                                }
                                doc_index.get(one).copied()
                            }
                            many => {
                                if name.contains('\\') {
                                    findings.push(link_backslash_hint(doc, link));
                                }
                                findings.push(ambiguous(doc, link, many));
                                None
                            }
                        }
                    };
                    if let (Some(t), Some(heading)) = (target, heading) {
                        if let Some(target_body) = &docs[t].body {
                            let rule = heading_rule(docs[t].path);
                            let space = space_in(config, rule);
                            if !heading_names.has_heading(t, target_body, heading, space) {
                                findings.push(no_heading(doc, link, docs[t].path, rule));
                            }
                        }
                    }
                    if target.is_some() && is_block_mark(&link.target) {
                        marks += 1;
                        first_mark.get_or_insert((index, link.line));
                    }
                    target
                }
            };
            if let Some(t) = target_doc {
                if t != index {
                    for &row in &link.link_table_rows {
                        row_targets.entry(row).or_default().insert(t);
                    }
                }
            }
            resolved_links.push((link, target_doc));
        }
        for (link, target_doc) in resolved_links {
            let Some(t) = target_doc else { continue };
            if t == index {
                continue;
            }
            inbound[t] = true;
            let row_links_successor = !link.has_non_table_use
                && !link.table_rows.is_empty()
                && link.table_rows.iter().all(|row| {
                    row_targets.get(row).is_some_and(|targets| {
                        successors[t]
                            .iter()
                            .any(|next| next.doc.is_some_and(|s| targets.contains(&s)))
                    })
                });
            if !in_circle[t]
                && !successors[t].is_empty()
                && successors[t].iter().all(|next| next.doc != Some(index))
                && !row_links_successor
            {
                to_replaced[t] += 1;
            }
            if collect_index {
                links_out[index].insert(docs[t].path.clone());
                links_in[t].insert(doc.path.clone());
            }
        }
        for span in &body.code_spans {
            if let Some(t) = resolve_code_span(dir, span, doc_index) {
                if t != index {
                    cited_in_code[t].insert(doc.path.clone());
                }
            }
        }
    }
    for ((doc, list), (&cyclic, links)) in docs
        .iter()
        .zip(&successors)
        .zip(in_circle.iter().zip(to_replaced))
    {
        if let Some(successor) = list.first().filter(|_| !cyclic && links > 0) {
            findings.push(links_to_replaced(doc, successor, links));
        }
    }
    if let Some((index, line)) = first_mark {
        findings.push(marks_not_checked(&docs[index], line, marks));
    }
    for (first, (index, line, links)) in unmapped {
        findings.push(addresses_not_checked(&docs[index], line, &first, links));
    }
    for (host, (index, line, links)) in with_user {
        findings.push(users_not_checked(&docs[index], line, &host, links));
    }
    Between {
        inbound,
        cited_in_code,
        links_out,
        links_in,
        in_circle,
    }
}

/// The faults that `lore check` would find in the paths of the labels in the
/// collection at `root`, and does not find now, if each of the documents `new`
/// had these labels. All are faults of the documents `new`: where such a one
/// clashes with another document, it is the one to blame.
pub fn new_faults_in_labels(
    root: &Path,
    config: &Config,
    documents: &[Document],
    new: &[(TreePath, Fields)],
) -> Vec<Finding> {
    let is_new = |path: &TreePath| new.iter().any(|(new, _)| new == path);
    // Of two notes for one file the later one is at fault.
    let (last, first): (Vec<&Document>, Vec<&Document>) = documents
        .iter()
        .partition(|document| is_new(&document.path));
    let documents = [first, last].concat();
    let tree = walk::walk(root);
    let folders: HashSet<&[u8]> = tree.dirs.iter().map(TreePath::as_bytes).collect();
    let files = tree.files.iter().map(|file| file.path.as_bytes());
    let mut resolver = Resolver {
        root,
        cache: HashMap::new(),
        known: files.chain(folders.iter().copied()).collect(),
        outputs: HashSet::new(),
        folders: folders.clone(),
        symlinks: &tree.symlinks,
    };
    let repository = repository_of(root);
    let full: HashMap<&TreePath, &Path> = tree
        .files
        .iter()
        .map(|file| (&file.path, &*file.full))
        .collect();
    let mut faults = |new: &[(TreePath, Fields)]| {
        let docs: Vec<Doc> = documents
            .iter()
            .filter_map(|document| {
                let changed = new.iter().find(|(path, _)| *path == document.path);
                let labels = changed.map_or(&document.labels, |(_, labels)| labels);
                Some(Doc::with_labels(
                    &document.path,
                    full.get(&document.path)?,
                    labels.clone(),
                    config,
                ))
            })
            .collect();
        let index = docs.iter().enumerate();
        let index = index.map(|(n, doc)| (doc.path.as_bytes(), n)).collect();
        let mut findings = Vec::new();
        check_labels(&docs, &index, &mut resolver, repository, &mut findings);
        findings
    };
    let old = faults(&[]);
    let mut all = faults(new);
    let is_same = |a: &Finding, b: &Finding| (&a.path, &a.message) == (&b.path, &b.message);
    all.retain(|fault| {
        fault.level == Level::Fault
            && is_new(&fault.path)
            && !old.iter().any(|old| is_same(old, fault))
    });
    all
}

/// Resolves a Markdown path from an inline code span against `doc_index`,
/// checking exact collection-relative paths first and then paths relative to
/// the citing document's parent folder `dir`.
fn resolve_code_span(dir: &[u8], span: &str, doc_index: &HashMap<&[u8], usize>) -> Option<usize> {
    let trimmed = span.strip_prefix('/').unwrap_or(span);
    if let Some(&target) = doc_index.get(trimmed.as_bytes()) {
        return Some(target);
    }
    if span.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&[u8]> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split(|&b| b == b'/')
            .filter(|p| !p.is_empty())
            .collect()
    };
    for part in span.as_bytes().split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return None;
    }
    let joined = parts.join(&b'/');
    doc_index.get(joined.as_slice()).copied()
}

/// The folder of the repository that `root` lies in.
fn repository_of(root: &Path) -> Option<&Path> {
    root.ancestors().find(|dir| dir.join(".git").exists())
}

/// What replaces a document, as one of its labels names it.
struct Successor {
    /// Its place in the list of documents, if it is one.
    doc: Option<usize>,
    path: String,
    /// The label, what it says, and its line.
    label: String,
    written: String,
    line: usize,
}

/// Checks the files that the labels of all documents name, and returns what
/// replaces each document and whether its successor chain leads back to it.
fn check_labels(
    docs: &[Doc],
    doc_index: &HashMap<&[u8], usize>,
    resolver: &mut Resolver,
    repository: Option<&Path>,
    findings: &mut Vec<Finding>,
) -> (Vec<Vec<Successor>>, Vec<bool>) {
    let root = resolver.root;
    let mut successors: Vec<Vec<Successor>> = Vec::with_capacity(docs.len());
    // The first note that names each file.
    let mut notes: HashMap<Vec<u8>, usize> = HashMap::new();
    let ids = ids_of(docs);
    for (index, doc) in docs.iter().enumerate() {
        let dir = parent(doc.path.as_bytes());
        let native_dir = doc.full.parent().unwrap_or(root);
        let by_id = doc.rule.filter(|r| r.successor.form == SuccessorForm::Id);
        let successor_label = doc.rule.map_or(REPLACED_BY, |r| r.successor.label.as_str());
        let mut doc_successors = Vec::new();
        if let Some(rule) = by_id {
            let label = rule.successor.label.as_str();
            for (id, line) in values_of(&doc.labels, label) {
                let found = ids.get(&(rule.name.as_str(), id)).map(Vec::as_slice);
                match found.unwrap_or_default() {
                    [one] => {
                        doc_successors.push(Successor {
                            doc: Some(*one),
                            path: docs[*one].path.display().into_owned(),
                            label: label.to_string(),
                            written: id.to_string(),
                            line,
                        });
                    }
                    // The labels of a record are for its own program to check.
                    _ if doc.is_record => {}
                    many => findings.push(not_one_id(doc, rule, id, line, many, docs)),
                }
            }
        }
        let mut named_files: Vec<(&str, &str, usize)> = if doc.is_record {
            Vec::new()
        } else {
            files_in_labels(&doc.labels)
                .into_iter()
                .map(|named| (named.label, named.path, named.line))
                .collect()
        };
        if !doc.is_record && by_id.is_none() && !PATH_LABELS.contains(&successor_label) {
            for (path, line) in values_of(&doc.labels, successor_label) {
                if !path.starts_with("//") && !has_scheme(path) {
                    named_files.push((successor_label, path, line));
                }
            }
        }
        for (label, path_text, line) in named_files {
            // An id is never looked up as a path.
            if by_id.and_then(label_with_id) == Some(label) {
                continue;
            }
            let is_successor = by_id.is_none() && label == successor_label;
            let resolved = if is_successor {
                resolver.successor_label(dir, native_dir, repository, path_text)
            } else {
                resolver.label(dir, native_dir, repository, path_text)
            };
            let path = match resolved {
                Resolved::File { path, .. } => {
                    if path_text.contains('\\') || path.contains(&b'\\') {
                        findings.push(label_backslash_hint(doc, label, path_text, line));
                    }
                    path
                }
                Resolved::EscapesByLink => {
                    findings.push(label_outside(doc, label, path_text, line));
                    continue;
                }
                Resolved::Backslash => {
                    findings.push(label_backslash(doc, label, path_text, line));
                    continue;
                }
                // The check of labels reports a path that leaves as written.
                Resolved::Outside | Resolved::Unchecked | Resolved::Escapes => continue,
                Resolved::Broken | Resolved::Skip | Resolved::Anchor(_) => {
                    findings.push(label_not_found(doc, label, path_text, line));
                    continue;
                }
            };
            if is_successor {
                let doc = doc_index.get(path.as_slice()).copied();
                let path = TreePath::from_bytes(path).display().into_owned();
                doc_successors.push(Successor {
                    doc,
                    written: path.clone(),
                    path,
                    label: label.to_string(),
                    line,
                });
            } else if label == RESOURCE {
                let first = *notes.entry(path).or_insert(index);
                if first != index {
                    findings.push(described_twice(
                        doc,
                        label,
                        path_text,
                        line,
                        docs[first].path,
                    ));
                }
            }
        }
        successors.push(doc_successors);
    }
    let edges: Vec<Vec<usize>> = successors
        .iter()
        .map(|list| list.iter().filter_map(|s| s.doc).collect())
        .collect();
    let mut in_circle = vec![false; docs.len()];
    for (index, doc) in docs.iter().enumerate() {
        for successor in &successors[index] {
            if successor
                .doc
                .is_some_and(|next| leads_back_to(index, next, &edges))
            {
                in_circle[index] = true;
                if !doc.is_record {
                    findings.push(replacement_circle(doc, successor));
                }
            }
        }
    }
    (successors, in_circle)
}

pub(crate) const ABOUT: &str = "about";
pub(crate) const REPLACED_BY: &str = "replaced_by";
pub(crate) const RESOURCE: &str = "resource";

/// The label that names the successor by an id, which is never a path, if the
/// type does so.
pub(crate) fn label_with_id(rule: &TypeRule) -> Option<&str> {
    let successor = &rule.successor;
    (successor.form == SuccessorForm::Id).then_some(successor.label.as_str())
}

/// The labels that name files of the collection.
pub const PATH_LABELS: [&str; 3] = [ABOUT, REPLACED_BY, RESOURCE];

/// The documents of each type and id, for the types whose successors are named
/// by their id.
pub(crate) fn ids_of<'a>(docs: &'a [Doc]) -> HashMap<(&'a str, &'a str), Vec<usize>> {
    let mut ids: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (index, doc) in docs.iter().enumerate() {
        let by_id = doc.rule.filter(|r| r.successor.form == SuccessorForm::Id);
        if let (Some(rule), Some(id)) = (by_id, id_of(&doc.labels)) {
            ids.entry((rule.name.as_str(), id)).or_default().push(index);
        }
    }
    ids
}

/// The fault that `id` belongs to no document of the type `rule`, or to `many`.
fn not_one_id(
    doc: &Doc,
    rule: &TypeRule,
    id: &str,
    line: usize,
    many: &[usize],
    docs: &[Doc],
) -> Finding {
    let label = rule.successor.label.as_str();
    let code = if many.is_empty() {
        UNKNOWN_ID
    } else {
        "ambiguous-id"
    };
    let out = finding(code, doc, line, id)
        .with(Fact::Field(label.to_string()))
        .say(format!("{label} "))
        .say_path(id);
    if many.is_empty() {
        return out.say(format!(
            " is the id of no {}. Correct the id, or remove the label.",
            rule.name
        ));
    }
    let mut out = out.with(Fact::Matches(many.len())).say(" is the id of ");
    for (n, &index) in many.iter().enumerate() {
        if n > 0 {
            out = out.say(" and ");
        }
        out = out.say_path(docs[index].path.display());
    }
    out.say(". Give each document its own id.")
}

const UNKNOWN_ID: &str = "unknown-id";

/// A file that a label names.
pub(crate) struct InLabel<'a> {
    pub label: &'static str,
    pub path: &'a str,
    pub line: usize,
}

/// The files that the labels of a document name. A web address is none.
pub(crate) fn files_in_labels(labels: &Fields) -> Vec<InLabel<'_>> {
    let mut found = Vec::new();
    for label in PATH_LABELS {
        for (path, line) in values_of(labels, label) {
            if !path.starts_with("//") && !has_scheme(path) {
                found.push(InLabel { label, path, line });
            }
        }
    }
    found
}

/// The values of the label `name` that are not empty, each with its line.
fn values_of<'a>(labels: &'a Fields, name: &str) -> Vec<(&'a str, usize)> {
    let field = labels.fields.iter().find(|field| field.key == name);
    let values: Vec<(&str, usize)> = match field.map(|field| (field, &field.value, &field.items)) {
        Some((field, FieldValue::Scalar(text), _)) => vec![(text.trim(), field.line)],
        Some((_, _, Some(items))) => items.iter().map(|i| (i.text.trim(), i.line)).collect(),
        _ => Vec::new(),
    };
    let given = values.into_iter().filter(|(text, _)| !text.is_empty());
    given.collect()
}

/// A fault about the address `target` in `line`, without its message.
fn finding(code: &'static str, doc: &Doc, line: usize, target: &str) -> Finding {
    Finding::new(Check::Links, code, doc.path.clone())
        .at(line)
        .with(Fact::Target(target.to_string()))
}

fn link_finding(code: &'static str, doc: &Doc, link: &Link) -> Finding {
    let message = match code {
        "link-escapes-root" => {
            " leaves the collection, and its repository has no such file. Correct the address."
        }
        "backslash-in-path" => " uses a backslash. Write paths with /.",
        "wikilink-unresolved" => " is the name of no page or file. Correct the name.",
        _ => " not found. Correct the address, or remove the link.",
    };
    finding(code, doc, link.line, &link.target)
        .say_path(&link.target)
        .say(message)
}

fn link_backslash_hint(doc: &Doc, link: &Link) -> Finding {
    Finding::hint(Check::Links, "backslash-in-path", doc.path.clone())
        .at(link.line)
        .with(Fact::Target(link.target.clone()))
        .say_path(&link.target)
        .say(" holds a backslash and does not work on Windows.")
}

fn label_backslash(doc: &Doc, label: &str, path: &str, line: usize) -> Finding {
    finding("backslash-in-path", doc, line, path)
        .with(Fact::Field(label.to_string()))
        .say(format!("{label} "))
        .say_path(path)
        .say(" uses a backslash. Write paths with /.")
}

fn label_backslash_hint(doc: &Doc, label: &str, path: &str, line: usize) -> Finding {
    Finding::hint(Check::Links, "backslash-in-path", doc.path.clone())
        .at(line)
        .with(Fact::Field(label.to_string()))
        .with(Fact::Target(path.to_string()))
        .say(format!("{label} "))
        .say_path(path)
        .say(" holds a backslash and does not work on Windows.")
}

/// The finding for a `[[Name]]` that no file has. If an address in round
/// brackets follows, a blank between the two is the cause.
fn unresolved(doc: &Doc, link: &Link) -> Finding {
    match &link.after_blank {
        Some(address) => {
            let written = format!("[[{}]] ({address})", link.target);
            finding("space-breaks-link", doc, link.line, &written)
                .say_path(format!("[[{}]]", link.target))
                .say(" is not a page, and the space breaks the link to ")
                .say_path(address)
                .say(". Remove the space.")
        }
        None => link_finding("wikilink-unresolved", doc, link),
    }
}

/// The finding for a `[[Name]]` that `files` fit equally well.
fn ambiguous(doc: &Doc, link: &Link, files: &[&[u8]]) -> Finding {
    let mut out = finding("wikilink-ambiguous", doc, link.line, &link.target)
        .with(Fact::Matches(files.len()))
        .say_path(format!("[[{}]]", link.target))
        .say(" fits ");
    for (index, file) in files.iter().enumerate() {
        if index > 0 {
            out = out.say(" and ");
        }
        out = out.say_path(String::from_utf8_lossy(file));
    }
    out.say(". Write the exact name, with its folder if needed.")
}

fn label_not_found(doc: &Doc, label: &str, path: &str, line: usize) -> Finding {
    finding("broken-link", doc, line, path)
        .with(Fact::Field(label.to_string()))
        .say(format!("{label} "))
        .say_path(path)
        .say(" not found. Correct the path, or remove the label.")
}

fn label_outside(doc: &Doc, label: &str, path: &str, line: usize) -> Finding {
    finding("link-escapes-root", doc, line, path)
        .with(Fact::Field(label.to_string()))
        .say(format!("{label} "))
        .say_path(path)
        .say(" leaves the collection through a symbolic link. Correct the path.")
}

fn described_twice(doc: &Doc, label: &str, path: &str, line: usize, first: &TreePath) -> Finding {
    finding("file-with-two-notes", doc, line, path)
        .with(Fact::Field(label.to_string()))
        .say(format!("{label} "))
        .say_path(path)
        .say(" is already described by ")
        .say_path(first.display())
        .say(". Keep one note for the file.")
}

fn replacement_circle(doc: &Doc, successor: &Successor) -> Finding {
    finding(
        "replacement-circle",
        doc,
        successor.line,
        &successor.written,
    )
    .with(Fact::Field(successor.label.clone()))
    .say(format!("{} ", successor.label))
    .say_path(&successor.written)
    .say(" leads back to this document. Remove the label from the one that counts.")
}

/// The hint for a replaced document that `links` links still lead to.
fn links_to_replaced(doc: &Doc, successor: &Successor, links: usize) -> Finding {
    let lead = if links == 1 {
        "1 link leads"
    } else {
        &format!("{links} links lead")
    };
    Finding::hint(Check::Links, "links-to-replaced", doc.path.clone())
        .with(Fact::Matches(links))
        .say(format!("{lead} to this document, which is replaced by "))
        .say_path(&successor.path)
        .say(".")
}

/// The hint for all `[[Name#^mark]]` of the collection, at the first one.
fn marks_not_checked(doc: &Doc, line: usize, marks: usize) -> Finding {
    let were = if marks == 1 {
        "1 block mark (^) was"
    } else {
        &format!("{marks} block marks (^) were")
    };
    Finding::hint(Check::Links, "block-marks-not-checked", doc.path.clone())
        .at(line)
        .with(Fact::Matches(marks))
        .say(format!(
            "{were} not checked in the collection. This is the first."
        ))
}

/// The hint for a link out of a collection that lies in no repository.
fn outside_not_checked(doc: &Doc, link: &Link) -> Finding {
    Finding::hint(Check::Links, "outside-not-checked", doc.path.clone())
        .at(link.line)
        .with(Fact::Target(link.target.clone()))
        .say_path(&link.target)
        .say(" lies outside and was not checked.")
}

/// The fault for a link to a heading that the document at `path` does not
/// have. `rule` is the setting that maps the address, or that says how the site
/// of the document writes its headings.
fn no_heading(doc: &Doc, link: &Link, path: &TreePath, rule: Option<&Address>) -> Finding {
    let mut out = finding("broken-anchor", doc, link.line, &link.target)
        .say_path(&link.target)
        .say(" leads to no heading or name of this form");
    // An address that a setting maps does not show which file it means.
    if rule.is_some() {
        out = out.say(" in ").say_path(path.display());
    }
    if let Some((rule, space)) = rule.and_then(|rule| Some((rule, rule.heading_space?))) {
        out = out
            .say(" (rule of ")
            .say_path(&rule.begins)
            .say(format!(": {space} for a space)"));
    }
    out.say(". Write the heading as it is.")
}

/// The fault for an address that a setting maps to a file that is missing.
fn mapped_not_found(doc: &Doc, link: &Link, place: &Place) -> Finding {
    let mut out = finding("broken-link", doc, link.line, &link.target)
        .say_path(&link.target)
        .say(" not found (looked for ")
        .say_path(&place.shown);
    if place.one_of_several {
        out = out.say(", setting ").say_path(&place.setting.begins);
    }
    out.say("). Correct the address, or remove the link.")
}

fn mapped_outside(doc: &Doc, link: &Link) -> Finding {
    finding("link-escapes-root", doc, link.line, &link.target)
        .say_path(&link.target)
        .say(" leaves the collection. Correct the address.")
}

/// The hint for all addresses that begin with the part `first`, which is no
/// folder of the collection, at the first one.
fn addresses_not_checked(doc: &Doc, line: usize, first: &str, links: usize) -> Finding {
    let begins = format!("/{first}/");
    let (lead, rest) = if links == 1 {
        ("1 link begins".to_string(), " and was not checked. Map it")
    } else {
        (
            format!("{links} links begin"),
            " and were not checked. Map them",
        )
    };
    Finding::hint(Check::Links, "addresses-not-checked", doc.path.clone())
        .at(line)
        .with(Fact::Target(begins.clone()))
        .with(Fact::Matches(links))
        .say(format!("{lead} with "))
        .say_path(begins)
        .say(format!("{rest} in lore.yaml: addresses."))
}

/// The hint for all addresses with a user name in front of `host`, whose other
/// addresses the settings map, at the first one. It must not show the name.
fn users_not_checked(doc: &Doc, line: usize, host: &str, links: usize) -> Finding {
    let begins = format!("{host}/");
    let (lead, rest) = if links == 1 {
        ("1 link begins".to_string(), "was")
    } else {
        (format!("{links} links begin"), "were")
    };
    Finding::hint(Check::Links, "addresses-not-checked", doc.path.clone())
        .at(line)
        .with(Fact::Target(begins.clone()))
        .with(Fact::Matches(links))
        .say(format!("{lead} with "))
        .say_path(begins)
        .say(format!(
            " and {rest} not checked, because a user name stands in front of the host. Remove it."
        ))
}

/// The first part of `target` if it is the address of a website and names no
/// file: it begins with a slash, does not end in `.md`, and the collection has
/// no such folder at its top.
fn first_of_address(target: &str, top_folders: &HashSet<String>) -> Option<String> {
    let path = target.trim().strip_prefix('/')?;
    let mut parts = path_parts(path);
    parts.retain(|part| !matches!(part.as_str(), "" | "."));
    let (first, last) = (parts.first()?, parts.last()?);
    // A single name with an ending, as `/dial.png`, is a file at the top.
    let is_file = is_markdown_path(&TreePath::from(last.as_str()))
        || top_folders.contains(&alike(first))
        || parts.len() == 1 && first.contains('.');
    (!is_file).then(|| first.replace('/', "%2F"))
}

/// What a space becomes in the headings of a site with the setting `rule`.
pub(crate) fn space_in(config: &Config, rule: Option<&Address>) -> char {
    rule.and_then(|rule| rule.heading_space)
        .unwrap_or(config.heading_space)
}

/// The names that addresses give to the headings of each page, made once for
/// each page and each sign for a space, with the number of headings that share
/// a name.
#[derive(Default)]
pub(crate) struct HeadingNames {
    of_page: HashMap<(usize, char), HashMap<String, usize>>,
}

impl HeadingNames {
    /// How many headings of `body`, the page with the number `page`, have the
    /// name `slug`.
    fn count(&mut self, page: usize, body: &Body, slug: &str, space: char) -> usize {
        let names = self.of_page.entry((page, space)).or_insert_with(|| {
            let mut names = HashMap::new();
            for heading in &body.headings {
                *names.entry(slugify_with(&heading.text, space)).or_insert(0) += 1;
            }
            names
        });
        names.get(slug).copied().unwrap_or(0)
    }

    /// Whether the page has the target `fragment`, written as in an address of
    /// a site that turns a space into `space`.
    pub(crate) fn has_anchor(
        &mut self,
        page: usize,
        body: &Body,
        fragment: &str,
        space: char,
    ) -> bool {
        let fragment = composed(fragment);
        if body.names.contains(&fragment) {
            return true;
        }
        if space == '-' {
            return body.anchors.contains(&fragment);
        }
        // Sites count a repeated heading from 1 or from 2 on, so both will do.
        self.count(page, body, &fragment, space) > 0
            || fragment.rsplit_once(space).is_some_and(|(slug, number)| {
                let repeats = self.count(page, body, slug, space);
                let number = number.parse::<usize>().unwrap_or(0);
                repeats > 1 && (1..=repeats).contains(&number)
            })
    }

    /// Whether the page has the heading `written`, in its own wording or in the
    /// form of an address.
    pub(crate) fn has_heading(
        &mut self,
        page: usize,
        body: &Body,
        written: &str,
        space: char,
    ) -> bool {
        let slug = slugify(written);
        self.has_anchor(page, body, written, space)
            || body.anchors.contains(&slug)
            || self.count(page, body, &slug, '-') > 0
    }
}

/// The name in `[[Name#Heading]]`, and the heading if one is to be checked. Of
/// `[[Name#Part#Section]]` it is the last one. A mark as `#^a1b2` is none.
pub(crate) fn wiki_parts(target: &str) -> (&str, Option<&str>) {
    let name = target.split('#').next().unwrap_or("").trim();
    let heading = target
        .split_once('#')
        .and_then(|(_, rest)| rest.rsplit('#').next())
        .map(str::trim)
        .filter(|heading| !heading.is_empty() && !heading.starts_with('^'));
    (name, heading)
}

/// Whether `target` leads to a block mark, as `[[Name#^a1b2]]` does. A `^`
/// elsewhere is part of a name.
fn is_block_mark(target: &str) -> bool {
    let last = target.rsplit_once('#').map(|(_, last)| last.trim());
    last.is_some_and(|last| last.starts_with('^'))
}

/// What the last part of a name in `[[..]]` is compared with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Named {
    /// The whole name of a file with its ending.
    Whole,
    /// The name of a Markdown file without its ending.
    Page,
    /// The name of another file without its ending.
    Other,
}

struct Name<'a> {
    path: &'a str,
    named: Named,
    excluded: bool,
}

/// The files that `[[Name]]` may mean, by the last part of the name.
pub(crate) struct Names<'a> {
    by_last_part: HashMap<String, Vec<Name<'a>>>,
}

impl<'a> Names<'a> {
    /// `files` are all files of the tree, and `candidates` those that the
    /// settings do not exclude, sorted. A file name that is not valid UTF-8
    /// matches no text.
    pub fn new(files: impl Iterator<Item = &'a [u8]>, candidates: &[&[u8]]) -> Names<'a> {
        let mut by_last_part: HashMap<String, Vec<Name>> = HashMap::new();
        for bytes in files {
            let Ok(path) = std::str::from_utf8(bytes) else {
                continue;
            };
            let excluded = candidates.binary_search(&bytes).is_err();
            let mut add = |text: &str, named| {
                by_last_part.entry(alike(text)).or_default().push(Name {
                    path,
                    named,
                    excluded,
                });
            };
            let whole = path.rsplit('/').next().unwrap_or(path);
            let page = &path[..strip_extension_of_path(bytes).len()];
            let page = page.rsplit('/').next().unwrap_or(page);
            if page == whole {
                add(whole, Named::Other);
                continue;
            }
            add(whole, Named::Whole);
            let ending = whole[page.len()..].to_ascii_lowercase();
            let markdown = ending == ".md" || ending == ".markdown";
            add(page, if markdown { Named::Page } else { Named::Other });
        }
        Names { by_last_part }
    }

    /// The files that `name` fits. A file that the settings exclude counts
    /// only if no other fits, a Markdown file before others, and the exact
    /// spelling before one that differs in capitals.
    pub fn find(&self, name: &str) -> Vec<&'a [u8]> {
        let name = name.trim_start_matches('/');
        let last = name.rsplit('/').next().unwrap_or(name);
        let Some(all) = self.by_last_part.get(&alike(last)) else {
            return Vec::new();
        };
        let name_alike = alike(name);
        for excluded in [false, true] {
            for named in [Named::Whole, Named::Page, Named::Other] {
                let mut fits: Vec<(&str, &str)> = all
                    .iter()
                    .filter(|n| n.excluded == excluded && n.named == named)
                    .map(|n| {
                        let bare = strip_extension_of_path(n.path.as_bytes()).len();
                        let end = if named == Named::Whole {
                            n.path.len()
                        } else {
                            bare
                        };
                        (n.path, &n.path[..end])
                    })
                    .filter(|(_, compared)| ends_with_name(&alike(compared), &name_alike))
                    .collect();
                if fits.iter().any(|(_, c)| ends_with_name(c, name)) {
                    fits.retain(|(_, c)| ends_with_name(c, name));
                }
                if !fits.is_empty() {
                    fits.sort_unstable();
                    return fits.into_iter().map(|(path, _)| path.as_bytes()).collect();
                }
            }
        }
        Vec::new()
    }
}

/// Whether the last parts of `path` are `name`.
fn ends_with_name(path: &str, name: &str) -> bool {
    path.strip_suffix(name)
        .is_some_and(|before| before.is_empty() || before.ends_with('/'))
}

/// `text` without regard to capitals and to how an accent is stored.
pub(crate) fn alike(text: &str) -> String {
    composed(text).to_lowercase()
}

pub(crate) enum Resolved {
    /// A URL, an empty target or another target lore does not check.
    Skip,
    /// `#fragment` in the same document.
    Anchor(String),
    /// A file or folder inside the tree, by its exact relative path bytes.
    File {
        path: Vec<u8>,
        fragment: Option<String>,
    },
    /// A file or folder outside the tree that exists in its repository.
    Outside,
    /// Outside a tree that lies in no repository, so nothing says how far to look.
    Unchecked,
    Escapes,
    /// Inside as written, but a symbolic link on the way leads out.
    EscapesByLink,
    /// Uses a backslash instead of `/`.
    Backslash,
    Broken,
}

pub(crate) struct Resolver<'a> {
    pub root: &'a Path,
    /// Where each path leads, by its exact text: two equal `PathBuf`s may
    /// differ in a closing slash, which only a folder may have.
    pub cache: HashMap<OsString, Option<PathBuf>>,
    /// Every walked file and folder, and the outputs. A resolved path must be
    /// one of these exactly, so a link whose letter case differs from the file
    /// name is broken on every file system, as it is on a case-sensitive one.
    pub known: HashSet<&'a [u8]>,
    /// The files `lore index` is about to write, which may not exist yet.
    pub outputs: HashSet<&'a [u8]>,
    /// The walked folders alone, a subset of what [`Resolver::is_folder`] finds.
    pub folders: HashSet<&'a [u8]>,
    /// The symbolic links that the walk met and did not follow.
    pub symlinks: &'a [TreePath],
}

impl Resolver<'_> {
    /// Whether the folder at the tree path `rel` exists, walked or skipped
    /// (as `.git` is), under exactly this name and not through a link.
    fn is_folder(&self, rel: &[u8]) -> bool {
        if self.folders.contains(rel) {
            return true;
        }
        let Ok(rel) = std::str::from_utf8(rel) else {
            return false;
        };
        let full = self.root.join(rel);
        full.is_dir() && fs::canonicalize(&full).is_ok_and(|real| real == full)
    }

    /// Resolves a Markdown link target written in a document in the folder
    /// `dir` (exact relative bytes), which is `native_dir` on disk. A target
    /// outside the tree is looked for in the folder `repository`.
    pub fn markdown(
        &mut self,
        dir: &[u8],
        native_dir: &Path,
        repository: Option<&Path>,
        raw: &str,
    ) -> Resolved {
        let target = raw.trim();
        if target.is_empty() || target.starts_with("//") || has_scheme(target) {
            return Resolved::Skip;
        }
        // An address as on a website. No name of a file holds a slash.
        if target.starts_with('/') && has_encoded_slash(target) {
            return Resolved::Broken;
        }
        let (path_text, fragment) = split_address(target);
        if path_text.is_empty() {
            return match fragment {
                Some(f) => Resolved::Anchor(f),
                None => Resolved::Skip,
            };
        }
        self.locate(dir, native_dir, repository, &path_text, fragment)
    }

    /// The names of the folders at the top, also those behind a symbolic link,
    /// without regard to capitals.
    fn top_folders(&self) -> HashSet<String> {
        let links = self.symlinks.iter().filter(|link| {
            let path = link.as_str().map(|path| self.root.join(path));
            path.is_some_and(|path| path.is_dir())
        });
        let folders = self.folders.iter().copied();
        folders
            .chain(links.map(TreePath::as_bytes))
            .filter(|path| !path.contains(&b'/'))
            .filter_map(|path| std::str::from_utf8(path).ok())
            .map(alike)
            .collect()
    }

    /// Resolves the address `raw`, which a setting maps to `place`.
    pub fn mapped(&mut self, place: &Place, raw: &str) -> Resolved {
        let root = self.root;
        let fragment = split_address(raw.trim()).1;
        let files = place.files.iter().map(|file| (file, false));
        for (path, may_be_folder) in files.chain(place.folder.iter().map(|f| (f, true))) {
            let path = format!("/{path}");
            match self.locate(b"", root, None, &path, fragment.clone()) {
                Resolved::File { path, .. }
                    if !may_be_folder && self.folders.contains(path.as_slice()) => {}
                Resolved::Broken => {}
                found => return found,
            }
        }
        Resolved::Broken
    }

    /// Where the file that a label names lies, as [`Resolver::markdown`] does
    /// for a link. The path stands there as it is: `#` and `%` are part of the
    /// name, and a folder is no such file.
    pub fn label(
        &mut self,
        dir: &[u8],
        native_dir: &Path,
        repository: Option<&Path>,
        path_text: &str,
    ) -> Resolved {
        match self.locate(dir, native_dir, repository, path_text, None) {
            Resolved::File { path, .. } if self.folders.contains(path.as_slice()) => {
                Resolved::Broken
            }
            other => other,
        }
    }

    /// Where the successor file that a label names lies: the whole name first
    /// (so `#` in a file name works), then the part before `#` as a heading.
    pub fn successor_label(
        &mut self,
        dir: &[u8],
        native_dir: &Path,
        repository: Option<&Path>,
        path_text: &str,
    ) -> Resolved {
        let first = self.label(dir, native_dir, repository, path_text);
        if !matches!(first, Resolved::Broken | Resolved::Backslash) {
            return first;
        }
        let Some((before, _)) = path_text.split_once('#') else {
            return first;
        };
        if before.is_empty() || before.ends_with('/') {
            return first;
        }
        self.label(dir, native_dir, repository, before)
    }

    /// Finds the file or folder at `path_text`, which is not empty.
    fn locate(
        &mut self,
        dir: &[u8],
        native_dir: &Path,
        repository: Option<&Path>,
        path_text: &str,
        fragment: Option<String>,
    ) -> Resolved {
        if is_drive_path(path_text) || is_unc_path(path_text) {
            return Resolved::Escapes;
        }
        #[cfg(windows)]
        if path_text.contains('\\') {
            return Resolved::Backslash;
        }
        // A target that leaves the root as written is outside, wherever a
        // symbolic link might happen to lead.
        let absolute = path_text.starts_with('/');
        let closed = path_text.ends_with('/') || path_text.ends_with("/.");
        let mut parts: Vec<&[u8]> = if absolute || dir.is_empty() {
            Vec::new()
        } else {
            dir.split(|&b| b == b'/').collect()
        };
        let mut missing_folder = false;
        for part in path_text.as_bytes().split(|&b| b == b'/') {
            match part {
                b"" | b"." => {}
                b".." => {
                    // With symbolic links the file system decides below.
                    missing_folder |=
                        self.symlinks.is_empty() && !self.is_folder(&parts.join(&b'/'));
                    if parts.pop().is_none() {
                        if absolute {
                            return Resolved::Escapes;
                        }
                        // Behind a symbolic link the path may still stay
                        // inside on the disk.
                        if !self.leaves(native_dir, path_text) {
                            break;
                        }
                        return match repository {
                            Some(repository) => outside(native_dir, repository, path_text, closed),
                            None => Resolved::Unchecked,
                        };
                    }
                }
                other => parts.push(other),
            }
        }

        // With no symbolic link in the tree, the path as written is the
        // physical path, and the walk already lists every file and folder.
        let written = parts.join(&b'/');
        if self.symlinks.is_empty() {
            // Only a folder may have a closing slash.
            let kind_fits = !closed || self.folders.contains(written.as_slice());
            let exists = self.known.contains(written.as_slice()) && kind_fits;
            return if !missing_folder && exists {
                Resolved::File {
                    path: written,
                    fragment,
                }
            } else if path_text.contains('\\') {
                Resolved::Backslash
            } else {
                Resolved::Broken
            };
        }

        // Otherwise resolve through symbolic links as the file system does.
        let (start, inside) = if absolute {
            (self.root, path_text.trim_start_matches('/'))
        } else {
            (native_dir, path_text)
        };
        let resolved = self
            .cache
            .entry(start.join(inside).into_os_string())
            .or_insert_with_key(|p| {
                if !stays_inside(self.root, Path::new(p)) {
                    // The empty path lies nowhere in the collection.
                    return Some(PathBuf::new());
                }
                if let Some(real) = real_location(Path::new(p)) {
                    // On a case-insensitive file system the resolved path
                    // carries the on-disk case. A link that differs from it
                    // only in case breaks elsewhere.
                    let as_written = real
                        .strip_prefix(self.root)
                        .is_ok_and(|rel| tree_bytes(rel) == written);
                    let is_real = as_written || along(start, inside, |_| true).is_some();
                    return is_real.then_some(real);
                }
                // Only an output may be missing, and it is no folder.
                let (real, needs_folder) = planned_location(Path::new(p), &mut 40)?;
                let rel = tree_bytes(real.strip_prefix(self.root).ok()?);
                (!needs_folder && self.outputs.contains(rel.as_slice())).then_some(real)
            })
            .clone();
        match resolved {
            None => {
                if path_text.contains('\\') {
                    Resolved::Backslash
                } else {
                    Resolved::Broken
                }
            }
            Some(real) => match real.strip_prefix(self.root) {
                Ok(rel) => {
                    let path = tree_bytes(rel);
                    if self.known.contains(path.as_slice()) {
                        Resolved::File { path, fragment }
                    } else if path_text.contains('\\') {
                        Resolved::Backslash
                    } else {
                        Resolved::Broken
                    }
                }
                Err(_) => Resolved::EscapesByLink,
            },
        }
    }

    /// Whether a part of `path_text`, seen from the folder `native_dir`, leads
    /// out of the tree on the disk. The path as written does.
    fn leaves(&self, native_dir: &Path, path_text: &str) -> bool {
        let mut at = native_dir.to_path_buf();
        let mut links = 40;
        let mut stays = |part: Component| {
            let from = std::mem::take(&mut at);
            let next = follow_inside(self.root, from, part.as_ref(), &mut links);
            at = next.unwrap_or_default();
            at.starts_with(self.root)
        };
        self.symlinks.is_empty() || !Path::new(path_text).components().all(&mut stays)
    }
}

/// Whether `path_text`, which leaves the tree, names something that exists in
/// the folder `repository`. Nothing there is opened. Above the repository its
/// folder may have any name, so a way back in works on this computer only.
fn outside(native_dir: &Path, repository: &Path, path_text: &str, closed: bool) -> Resolved {
    match along(native_dir, path_text, |at| at.starts_with(repository)) {
        Some(real) if !closed || real.is_dir() => Resolved::Outside,
        _ => Resolved::Escapes,
    }
}

/// Goes along `path_text` from the folder `from`, one part after the other as
/// the file system does: behind a symbolic link `..` goes up from the folder
/// that the link leads to. Nothing if a part is not there, or only in other
/// capitals, or if `may_be_at` says no to a place on the way.
fn along(from: &Path, path_text: &str, may_be_at: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut at = from.to_path_buf();
    for part in path_text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                at.is_dir().then_some(())?;
                at.pop();
            }
            name => {
                let next = at.join(name);
                let real = real_location(&next)?;
                if next.symlink_metadata().ok()?.is_symlink() {
                    is_spelled_so(&at, name).then_some(())?;
                } else if real != next && real.file_name().is_some_and(|on| other_case(on, name)) {
                    return None;
                }
                at = real;
            }
        }
        may_be_at(&at).then_some(())?;
    }
    Some(at)
}

/// Whether `there` and `name` differ in their capitals and in nothing else.
fn other_case(there: &OsStr, name: &str) -> bool {
    there != name && same_ignoring_case(there.as_encoded_bytes(), name.as_bytes())
}

/// Whether the entry `name` of `folder` does not only stand there in other
/// capitals.
fn is_spelled_so(folder: &Path, name: &str) -> bool {
    let names = || fs::read_dir(folder).into_iter().flatten().flatten();
    names().any(|entry| entry.file_name() == name)
        || !names().any(|entry| other_case(&entry.file_name(), name))
}

/// Keeps in the `report` on the collection at `root` only what concerns the
/// files and folders `names`, seen from the absolute path `folder`. A name with
/// nothing there counts as deleted: every document with a link that is broken
/// and led there is kept too. Names outside the collection matter only if they
/// are deleted. The settings file of the collection keeps everything.
pub fn keep_named(
    report: &mut Report,
    root: &Path,
    config: &Config,
    folder: &Path,
    names: &[PathBuf],
) -> Result<(), InputError> {
    let root = &fs::canonicalize(root).map_err(|e| {
        InputError(format!(
            "cannot open {}: {}",
            crate::privacy::show_native_path(crate::Paths::Revealed, root),
            cause(e.kind())
        ))
    })?;
    let mut kept: BTreeSet<TreePath> = BTreeSet::new();
    let mut gone = Vec::new();
    for name in names {
        let place = place_of(folder, name);
        let kind = match place.symlink_metadata() {
            Ok(meta) => meta.file_type(),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                gone.push(place);
                continue;
            }
            Err(e) => {
                let shown = crate::privacy::show_native_path(crate::Paths::Revealed, name);
                return Err(InputError(format!(
                    "cannot open {shown}: {}",
                    cause(e.kind())
                )));
            }
        };
        let real = match fs::canonicalize(&place) {
            Ok(real) if !kind.is_symlink() => real,
            _ => place.clone(),
        };
        // Where capitals do not matter, the old name of a file still opens it.
        if composed(&real.to_string_lossy()) != composed(&place.to_string_lossy()) {
            gone.push(place);
        }
        let Ok(inside) = real.strip_prefix(root) else {
            continue;
        };
        let inside = TreePath::from_bytes(tree_bytes(inside));
        // The settings decide about every document: the whole report counts.
        let settings = [CONFIG_FILE, OLD_CONFIG_FILE];
        if kind.is_file()
            && settings
                .iter()
                .any(|name| inside.as_bytes() == name.as_bytes())
        {
            return Ok(());
        }
        if kind.is_dir() {
            let tree = walk::walk(root);
            let files = tree.files.into_iter().map(|file| file.path);
            let all = files.chain(tree.dirs).chain(tree.symlinks);
            kept.extend(all.filter(|path| lies_in(path, &inside)));
        }
        kept.insert(inside);
    }
    if !gone.is_empty() {
        for finding in &report.findings {
            if leads_to_one_of(finding, root, config, &gone) {
                kept.insert(finding.path.clone());
            }
        }
    }
    // An unfinished run concerns every document.
    kept.insert(TreePath::from(UNFINISHED));
    report.findings.retain(|f| kept.contains(&f.path));
    report.not_labelled.retain(|path| kept.contains(path));
    report.not_read.retain(|unread| {
        kept.contains(&unread.path)
            || unread.cause == Cause::Folder && kept.iter().any(|path| lies_in(path, &unread.path))
    });
    report.documents.retain(|path| kept.contains(path));
    report.records.retain(|path| kept.contains(path));
    Ok(())
}

/// Whether `path` is `folder` or lies in it. The top is empty or `.`.
fn lies_in(path: &TreePath, folder: &TreePath) -> bool {
    match folder.as_bytes() {
        b"" | b"." => true,
        folder => path
            .as_bytes()
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest[0] == b'/'),
    }
}

/// Where `name`, seen from the absolute path `folder`, lies. Symbolic links in
/// the folders above it are followed, as far as these folders exist.
fn place_of(folder: &Path, name: &Path) -> PathBuf {
    let mut written = PathBuf::new();
    for part in folder.join(name).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                written.pop();
            }
            other => written.push(other),
        }
    }
    for above in written.ancestors().skip(1) {
        if let (Ok(real), Ok(rest)) = (fs::canonicalize(above), written.strip_prefix(above)) {
            return real.join(rest);
        }
    }
    written
}

/// Whether `finding` is about a link that leads nowhere, and one of the deleted
/// files `gone` is what it led to, or lay in the folder that it led to.
fn leads_to_one_of(finding: &Finding, root: &Path, config: &Config, gone: &[PathBuf]) -> bool {
    let target = finding.facts.iter().find_map(|fact| match fact {
        Fact::Target(target) => Some(target.as_str()),
        _ => None,
    });
    let (Check::Links, Some(target)) = (finding.check, target) else {
        return false;
    };
    let written = match finding.code {
        "broken-link" | "link-escapes-root" => {
            let in_label = finding.facts.iter().any(|f| matches!(f, Fact::Field(_)));
            if in_label {
                target.to_string()
            } else if let Some(mapped) = addresses::map(&config.addresses, target) {
                let Mapped::To(place) = mapped else {
                    return false;
                };
                let mut files = place.files.iter().chain(&place.folder);
                return files.any(|file| led_to_one_of(place_of(root, Path::new(file)), gone));
            } else {
                split_address(target).0
            }
        }
        "wikilink-unresolved" | "wikilink-ambiguous" | "space-breaks-link" => {
            // Of a link broken by a space the target is `[[Name]] (address)`.
            let name = target.strip_prefix("[[").unwrap_or(target);
            let name = wiki_parts(name.split("]]").next().unwrap_or(name)).0;
            return gone.iter().any(|gone| {
                let inside = gone.strip_prefix(root).ok().and_then(Path::to_str);
                inside.is_some_and(|path| is_named(path, name))
            });
        }
        UNKNOWN_ID => {
            // The name of a deleted file may begin with its id.
            return gone.iter().any(|gone| {
                let name = gone.file_name().unwrap_or_default().to_string_lossy();
                name.strip_prefix(target)
                    .is_some_and(|rest| rest.starts_with(['-', '.']))
            });
        }
        _ => return false,
    };
    let folder = match finding.path.as_str() {
        Some(path) if !written.starts_with('/') => root.join(path),
        _ => root.join("top"),
    };
    let folder = folder.parent().unwrap_or(root);
    let led_to = place_of(folder, Path::new(written.trim_start_matches('/')));
    led_to_one_of(led_to, gone)
}

/// Whether the place `led_to`, where nothing can be opened, was one of the
/// deleted files `gone`, or a folder that held one.
fn led_to_one_of(led_to: PathBuf, gone: &[PathBuf]) -> bool {
    // A symbolic link may still be there and lead to the deleted file.
    let behind_links = planned_location(&led_to, &mut 40).map(|(path, _)| path);
    [Some(led_to), behind_links]
        .into_iter()
        .flatten()
        .any(|led_to| {
            let led_to = PathBuf::from(composed(&led_to.to_string_lossy()));
            gone.iter().any(|gone| {
                let gone = PathBuf::from(composed(&gone.to_string_lossy()));
                led_to.starts_with(&gone)
                    || gone.starts_with(&led_to) && led_to.symlink_metadata().is_err()
            })
        })
}

/// Whether `[[name]]` fits the file at `path`, without regard to capitals.
fn is_named(path: &str, name: &str) -> bool {
    let name = alike(name.trim_start_matches('/'));
    let bare = &path[..strip_extension_of_path(path.as_bytes()).len()];
    !name.is_empty()
        && [path, bare]
            .iter()
            .any(|p| ends_with_name(&alike(p), &name))
}

/// The path in the address of a link, and what stands behind its `#`.
pub(crate) fn split_address(target: &str) -> (String, Option<String>) {
    let (before, fragment) = match target.split_once('#') {
        Some((before, fragment)) => (before, Some(percent_decode(fragment))),
        None => (target, None),
    };
    let path = percent_decode(before.split('?').next().unwrap_or(""));
    (path, fragment.filter(|f| !f.is_empty()))
}

/// The parts of the path in the address of a link. A slash that is written as
/// `%2F` is a sign inside a part and no border between two.
pub(crate) fn path_parts(target: &str) -> Vec<String> {
    let path = target.split(['?', '#']).next().unwrap_or("");
    path.split('/').map(percent_decode).collect()
}

fn has_encoded_slash(target: &str) -> bool {
    path_parts(target).iter().any(|part| part.contains('/'))
}

/// Whether the absolute `path` stays in the collection at `root` at each step,
/// also where it goes through symbolic links. Nothing outside is looked at.
fn stays_inside(root: &Path, path: &Path) -> bool {
    follow_inside(root, PathBuf::new(), path, &mut 40).is_some_and(|end| end.starts_with(root))
}

/// Where `path`, seen from the folder `at`, leads. Nothing if a step leads out
/// of `root`. The folders above `root` may be passed on the way back to it.
/// Follows at most `links` symbolic links; the file system refuses more.
fn follow_inside(root: &Path, mut at: PathBuf, path: &Path, links: &mut u8) -> Option<PathBuf> {
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                at.pop();
            }
            Component::Normal(name) => {
                let next = at.join(name);
                let target = (*links > 0 && next.starts_with(root))
                    .then(|| fs::read_link(&next).ok())
                    .flatten();
                at = match target {
                    Some(target) => {
                        *links -= 1;
                        follow_inside(root, at, &target, links)?
                    }
                    None => next,
                };
            }
            other => at.push(other.as_os_str()),
        }
        if !at.starts_with(root) && !root.starts_with(&at) {
            return None;
        }
    }
    Some(at)
}

/// The bytes of a tree path, with `/` between the names.
fn tree_bytes(rel: &Path) -> Vec<u8> {
    rel.components()
        .map(|c| c.as_os_str().as_encoded_bytes())
        .collect::<Vec<_>>()
        .join(&b'/')
}

/// Where `path` leads if it exists. `canonicalize` alone accepts a file with a
/// closing slash on macOS, but nothing can open such a path.
fn real_location(path: &Path) -> Option<PathBuf> {
    fs::metadata(path).and_then(|_| fs::canonicalize(path)).ok()
}

/// Where the absolute `path` leads if its last parts do not exist yet, and
/// whether only a folder may be there, because `path` or a link it ends in has
/// a closing slash. Follows at most `links` symbolic links that lead to
/// nothing, also in a loop. `..` needs an existing folder, as it does for the
/// file system.
fn planned_location(path: &Path, links: &mut u8) -> Option<(PathBuf, bool)> {
    let text = path.as_os_str().as_encoded_bytes();
    let closed = text.ends_with(b"/") || text.ends_with(b"/.");
    let mut needs_folder = false;
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.is_dir().then_some(())?;
                resolved.pop();
            }
            Component::Normal(name) => {
                let next = resolved.join(name);
                (resolved, needs_folder) = if let Some(real) = real_location(&next) {
                    (real, false)
                } else if let Ok(target) = fs::read_link(&next) {
                    *links = links.checked_sub(1)?;
                    planned_location(&resolved.join(target), links)?
                } else {
                    (next, false)
                };
            }
            other => resolved.push(other.as_os_str()),
        }
    }
    Some((resolved, needs_folder || closed))
}

/// Whether two paths differ only in letter case: Unicode case for UTF-8
/// paths, ASCII case otherwise.
fn same_ignoring_case(a: &[u8], b: &[u8]) -> bool {
    match (std::str::from_utf8(a), std::str::from_utf8(b)) {
        (Ok(a), Ok(b)) => a.to_lowercase() == b.to_lowercase(),
        _ => a.eq_ignore_ascii_case(b),
    }
}

/// Whether `path` begins with a Windows drive letter such as `C:` or `d:/`.
pub(crate) fn is_drive_path(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
}

/// Whether `path` begins with a Windows UNC share prefix (`\\server\...`).
pub(crate) fn is_unc_path(path: &str) -> bool {
    path.starts_with("\\\\")
}

pub(crate) fn has_scheme(target: &str) -> bool {
    let bytes = target.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) || is_drive_path(target) {
        return false;
    }
    for &b in &bytes[1..] {
        if b == b':' {
            return true;
        }
        if !(b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.') {
            return false;
        }
    }
    false
}

fn percent_decode(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| {
                char::from(b)
                    .to_digit(16)
                    .and_then(|d| u8::try_from(d).ok())
            };
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

pub(crate) fn file_name(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&b| b == b'/') {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

pub(crate) fn parent(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&b| b == b'/') {
        Some(i) => &path[..i],
        None => b"",
    }
}

/// `a.b.md` becomes `a.b`; a name with no dot, or only a leading dot, is kept.
pub(crate) fn strip_extension(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&b| b == b'.') {
        Some(0) | None => name,
        Some(i) => &name[..i],
    }
}

fn strip_extension_of_path(path: &[u8]) -> &[u8] {
    let name = file_name(path);
    let stem = strip_extension(name);
    &path[..path.len() - (name.len() - stem.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes_are_recognized() {
        for url in [
            "http://x",
            "https://x",
            "mailto:a@b",
            "ftp://x",
            "tel:1",
            "data:x",
        ] {
            assert!(has_scheme(url), "{url}");
        }
        for path in ["a.md", "./a.md", "a/b:c.md", "#x", "../a.md"] {
            assert!(!has_scheme(path), "{path}");
        }
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("my%20file.md"), "my file.md");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("%ff"), "%ff");
    }

    #[test]
    fn extensions() {
        assert_eq!(strip_extension(b"a.b.md"), b"a.b");
        assert_eq!(strip_extension(b".hidden"), b".hidden");
        assert_eq!(strip_extension_of_path(b"x/y.md"), b"x/y");
        assert_eq!(strip_extension_of_path(b"x.d/y"), b"x.d/y");
        assert_eq!(file_name(b"x/y.md"), b"y.md");
        assert_eq!(parent(b"x/y.md"), b"x");
        assert_eq!(parent(b"y.md"), b"");
    }

    /// A test folder of the program tests always lies in a repository.
    #[test]
    fn check_44_without_a_repository_a_link_outside_is_not_checked() {
        let mut resolver = Resolver {
            root: Path::new("/collection"),
            cache: HashMap::new(),
            known: HashSet::from([b"guides".as_slice()]),
            outputs: HashSet::new(),
            folders: HashSet::from([b"guides".as_slice()]),
            symlinks: &[],
        };
        let native_dir = Path::new("/collection/guides");
        let mut resolve = |raw| resolver.markdown(b"guides", native_dir, None, raw);
        assert!(matches!(resolve("../../src/main.rs"), Resolved::Unchecked));
        assert!(matches!(resolve("/../src/main.rs"), Resolved::Escapes));
        assert!(matches!(resolve("../gone.md"), Resolved::Broken));
    }

    #[test]
    fn wikilink_text_never_matches_a_non_utf8_name() {
        let ff: &[u8] = b"a\xff.md";
        let names = Names::new([ff].into_iter(), &[ff]);
        for text in ["a\u{FFFD}", "a\u{FFFD}.md", "a\\xff", "a\\xff.md"] {
            assert!(names.find(text).is_empty(), "{text}");
        }
        assert!(same_ignoring_case(b"A\xff.md", b"a\xff.md"));
        assert!(!same_ignoring_case(b"a\xfe.md", b"a\xff.md"));
    }

    #[test]
    fn g36_and_g37_drive_letters_and_backslashes_are_not_web_schemes() {
        for drive in [
            "C:\\docs\\car.md",
            "C:/docs/car.md",
            "C:car.md",
            "d:/notes/a.md",
            "\\\\server\\share\\car.md",
        ] {
            assert!(!has_scheme(drive), "{drive}");
        }
        let mut resolver = Resolver {
            root: Path::new("/collection"),
            cache: HashMap::new(),
            known: HashSet::from([
                b"guides".as_slice(),
                b"guides/other.md".as_slice(),
                b"guides/a\\b.md".as_slice(),
            ]),
            outputs: HashSet::new(),
            folders: HashSet::from([b"guides".as_slice()]),
            symlinks: &[],
        };
        let native_dir = Path::new("/collection/guides");
        let mut resolve = |raw| resolver.markdown(b"guides", native_dir, None, raw);
        for outside in [
            "C:\\docs\\car.md",
            "C:/docs/car.md",
            "C:car.md",
            "\\\\server\\share\\car.md",
        ] {
            assert!(matches!(resolve(outside), Resolved::Escapes), "{outside}");
        }
        assert!(matches!(resolve("guides\\other.md"), Resolved::Backslash));
        // On Unix a real file whose name contains a backslash stays reachable
        // by its exact name and through `%5C`.
        #[cfg(not(windows))]
        for written in ["a\\b.md", "a%5Cb.md"] {
            assert!(
                matches!(
                    resolve(written),
                    Resolved::File { ref path, .. } if path == b"guides/a\\b.md"
                ),
                "{written}"
            );
        }
    }
}
