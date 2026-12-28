//! What `lore check --fix` proposes: for each link that leads nowhere, the
//! files of the collection that have the name in it. That is all Lore can show:
//! such a file may still be another document of the same name.

use crate::addresses;
use crate::links::{alike, split_address, strip_extension, wiki_parts, PATH_LABELS};
use crate::markdown::Form;
use crate::report::{Fact, Finding, Report, TreePath};
use crate::targets::{is_page, Kind, Lead, Place, Reference, Targets, Tree};
use crate::Config;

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

/// The links in `report` that lead nowhere, in its order.
pub fn broken_links(report: &Report, tree: &Tree, settings: &Config) -> Vec<BrokenLink> {
    let targets = Targets::new(tree, settings);
    let broken = |finding: &Finding| {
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
            link.candidates = candidates(&link, tree, settings);
        }
        Some(link)
    };
    report.findings.iter().filter_map(broken).collect()
}

/// The files with the name in `link`. The exact spelling counts first.
fn candidates(link: &BrokenLink, tree: &Tree, settings: &Config) -> Vec<String> {
    let written = match link.kind {
        Kind::Address(_) => split_address(link.target.trim()).0,
        Kind::Name => wiki_parts(&link.target).0.to_string(),
        Kind::Label(_) => link.target.clone(),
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
    let with = |is_same: &dyn Fn(&str) -> bool| -> Vec<String> {
        let fits = |(file, path): &&(&TreePath, &str)| {
            let name = path.rsplit('/').next().unwrap_or(path);
            // A name in brackets may leave out the ending of a page.
            let bare = &name[..strip_extension(name.as_bytes()).len()];
            is_same(name) || link.kind == Kind::Name && is_page(file) && is_same(bare)
        };
        let fitting = files.iter().filter(fits);
        fitting.map(|(_, path)| path.to_string()).collect()
    };
    let exact = with(&|name| name == wanted);
    if !exact.is_empty() {
        return exact;
    }
    let wanted = alike(wanted);
    with(&|name| alike(name) == wanted)
}
