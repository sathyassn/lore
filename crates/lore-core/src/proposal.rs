//! What `lore check --fix` proposes: for each link that leads nowhere, the
//! files of the collection that have the name in it. That is all Lore can show:
//! such a file may still be another document of the same name.

use std::collections::HashMap;

use crate::addresses;
use crate::documents::read_body;
use crate::links::{
    alike, space_in, split_address, strip_extension, wiki_parts, HeadingNames, PATH_LABELS,
};
use crate::markdown::{Body, Form};
use crate::report::{Fact, Finding, Report, TreePath};
use crate::targets::{is_page, Kind, Lead, Place, Reference, Targets, Tree};
use crate::{walk, Config};

/// A link, or a path in a label, that leads nowhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenLink {
    pub path: TreePath,
    pub line: usize,
    /// The form of an address is not known here.
    pub kind: Kind,
    pub target: String,
    /// Whether the settings map it as the address of a website. Lore does not
    /// know the new form of such a one, so it proposes nothing.
    pub is_website: bool,
    /// The files that it may mean, sorted.
    pub candidates: Vec<String>,
}

impl BrokenLink {
    /// Whether it is the link `reference` of its page.
    pub fn is(&self, reference: &Reference) -> bool {
        let is_kind = match (self.kind, reference.kind) {
            (Kind::Address(_), Kind::Address(_)) => true,
            (one, other) => one == other,
        };
        is_kind && self.line == reference.line && self.target == reference.target
    }

    /// Whether `finding` is the fault that this link was made from.
    pub fn is_of(&self, finding: &Finding) -> bool {
        finding.path == self.path
            && finding.line == Some(self.line)
            && link_of(finding) == Some((self.kind, &self.target))
    }
}

/// The kind and the target of the link that `finding` calls broken, if it is
/// about one.
fn link_of(finding: &Finding) -> Option<(Kind, &String)> {
    let fact = |found: fn(&Fact) -> Option<&String>| finding.facts.iter().find_map(found);
    let target = fact(|fact| match fact {
        Fact::Target(target) => Some(target),
        _ => None,
    })?;
    let label = fact(|fact| match fact {
        Fact::Field(label) => Some(label),
        _ => None,
    });
    let kind = match (finding.code, label) {
        ("wikilink-unresolved", _) => Kind::Name,
        ("broken-link" | "link-escapes-root", None) => Kind::Address(Form::Plain),
        ("broken-link" | "link-escapes-root", Some(label)) => {
            let known = PATH_LABELS.into_iter().find(|known| known == label);
            Kind::Label(known?)
        }
        _ => return None,
    };
    Some((kind, target))
}

/// The links in `report` that lead nowhere, in its order. Candidate heading
/// checks read files through `walked`'s guarded reader and use the same heading
/// matcher and separator as the link check.
pub fn broken_links(
    report: &Report,
    tree: &Tree,
    walked: &walk::Tree,
    settings: &Config,
) -> Vec<BrokenLink> {
    let targets = Targets::new(tree, settings);
    let mut checker = CandidateHeadings::new(walked, settings);
    let mut broken = |finding: &Finding| {
        let (kind, target) = link_of(finding)?;
        let mut link = BrokenLink {
            path: finding.path.clone(),
            line: finding.line?,
            kind,
            target: target.clone(),
            is_website: matches!(kind, Kind::Address(_))
                && addresses::map(&settings.addresses, target).is_some(),
            candidates: Vec::new(),
        };
        if finding.code == "link-escapes-root" {
            // One that leaves through a symbolic link leads to something.
            let reference = Reference {
                kind,
                line: link.line,
                target: target.clone(),
                bytes: None,
            };
            let lead = targets.lead(&Place::Inside(link.path.clone()), &reference);
            if link.is_website || !matches!(lead, Lead::Missing(_)) {
                return None;
            }
        }
        if !link.is_website {
            link.candidates = candidates(&link, tree, settings, &mut checker);
        }
        Some(link)
    };
    report.findings.iter().filter_map(&mut broken).collect()
}

/// The files with the name in `link`. The exact spelling counts first. When
/// `link` names a heading, a file fits only if it also holds that heading.
fn candidates(
    link: &BrokenLink,
    tree: &Tree,
    settings: &Config,
    checker: &mut CandidateHeadings<'_>,
) -> Vec<String> {
    let (written, heading) = match link.kind {
        Kind::Address(_) => {
            let (path, fragment) = split_address(link.target.trim());
            (path, fragment.filter(|f| !f.is_empty()))
        }
        Kind::Name => {
            let (name, heading) = wiki_parts(&link.target);
            (name.to_string(), heading.map(str::to_string))
        }
        Kind::Label(_) => (link.target.clone(), None),
    };
    let wanted = written.rsplit('/').next().unwrap_or_default();
    if matches!(wanted, "" | "." | "..") {
        return Vec::new();
    }
    let files = tree.files().filter(|file| **file != link.path);
    let files = files.filter(|file| !settings.is_excluded(&file.display()));
    let files: Vec<(&TreePath, &str)> = files
        .filter_map(|file| Some((file, file.as_str()?)))
        .collect();
    let mut with = |is_same: &dyn Fn(&str) -> bool| -> Vec<String> {
        let mut out = Vec::new();
        for &(file, path) in &files {
            let name = path.rsplit('/').next().unwrap_or(path);
            // A name in brackets may leave out the ending of a page.
            let bare = &name[..strip_extension(name.as_bytes()).len()];
            let name_fits =
                is_same(name) || link.kind == Kind::Name && is_page(file) && is_same(bare);
            if !name_fits {
                continue;
            }
            let fits_heading = match heading.as_deref() {
                Some(fragment) => checker.has(file, path, link.kind, fragment),
                None => true,
            };
            if fits_heading {
                out.push(path.to_string());
            }
        }
        out
    };
    let exact = with(&|name| name == wanted);
    if !exact.is_empty() {
        return exact;
    }
    let wanted = alike(wanted);
    with(&|name| alike(name) == wanted)
}

/// Checks headings of candidate pages using the collection's guarded reader
/// and the same heading-separator rules as [`crate::links`]. Each candidate
/// page is read at most once.
struct CandidateHeadings<'a> {
    walked: &'a walk::Tree,
    settings: &'a Config,
    index: HashMap<&'a TreePath, usize>,
    bodies: HashMap<usize, Option<Body>>,
    names: HeadingNames,
}

impl<'a> CandidateHeadings<'a> {
    fn new(walked: &'a walk::Tree, settings: &'a Config) -> Self {
        let index = walked
            .files
            .iter()
            .enumerate()
            .map(|(i, file)| (&file.path, i))
            .collect();
        Self {
            walked,
            settings,
            index,
            bodies: HashMap::new(),
            names: HeadingNames::default(),
        }
    }

    fn has(&mut self, file: &TreePath, path: &str, kind: Kind, fragment: &str) -> bool {
        if !is_page(file) {
            return false;
        }
        let Some(&page) = self.index.get(file) else {
            return false;
        };
        let walked = self.walked;
        let settings = self.settings;
        let body = self
            .bodies
            .entry(page)
            .or_insert_with(|| read_body(walked, &walked.files[page], settings));
        let Some(body) = body.as_ref() else {
            return false;
        };
        let rule = addresses::heading_rule(&self.settings.addresses, path);
        let space = space_in(self.settings, rule);
        match kind {
            Kind::Address(_) => self.names.has_anchor(page, body, fragment, space),
            Kind::Name => self.names.has_heading(page, body, fragment, space),
            Kind::Label(_) => true,
        }
    }
}
