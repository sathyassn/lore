//! Where the links and labels of a collection lead, in the tree on the disk or
//! in the one that a move would make, and how a link to a new place is written.
//! Nothing here writes a file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::addresses::{self, Mapped};
use crate::frontmatter::{self, Fields, Split};
use crate::labels::same_name;
use crate::links::{
    files_in_labels, has_scheme, is_windows_drive_path, path_parts, split_address, wiki_parts,
    Names,
};
use crate::markdown::{self, composed, Form, LinkKind};
use crate::privacy::is_markdown_path;
use crate::report::TreePath;
use crate::{index, walk, Config};

/// A file or folder that a link leads to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// In the collection, by its path from there.
    Inside(TreePath),
    /// Elsewhere, by its full path. It need not exist.
    Outside(PathBuf),
}

impl Place {
    pub fn inside(path: &str) -> Place {
        Place::Inside(TreePath::from(path))
    }
}

/// The files and folders of a collection by their names. They need not be on
/// the disk, so a change can be looked at before it is made.
#[derive(Clone, Debug)]
pub struct Tree {
    root: PathBuf,
    /// The repository that the collection lies in.
    repository: Option<PathBuf>,
    files: BTreeSet<TreePath>,
    folders: BTreeSet<TreePath>,
    /// The symbolic links, and where the disk says that each leads.
    links: BTreeMap<TreePath, Option<Place>>,
}

impl Tree {
    /// The tree that `walked` found in `root`, a full path without links.
    pub fn new(root: &Path, walked: &walk::Tree) -> Tree {
        let repository = root.ancestors().find(|dir| dir.join(".git").exists());
        let mut tree = Tree {
            root: root.to_path_buf(),
            repository: repository.map(Path::to_path_buf),
            files: walked.files.iter().map(|file| file.path.clone()).collect(),
            folders: walked.dirs.iter().cloned().collect(),
            links: BTreeMap::new(),
        };
        for link in &walked.symlinks {
            // A name that is not valid UTF-8 is not looked up.
            let real = link.as_str().map(|path| fs::canonicalize(root.join(path)));
            let place = real.and_then(Result::ok).map(|real| tree.place_of(&real));
            tree.links.insert(link.clone(), place);
        }
        tree
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn repository(&self) -> Option<&Path> {
        self.repository.as_deref()
    }

    pub fn has_file(&self, path: &str) -> bool {
        self.files.contains(&TreePath::from(path))
    }

    pub fn has_folder(&self, path: &str) -> bool {
        self.folders.contains(&TreePath::from(path))
    }

    /// Every file, sorted by its path.
    pub fn files(&self) -> impl Iterator<Item = &TreePath> {
        self.files.iter()
    }

    /// Whether a symbolic link has this name.
    pub fn has_link(&self, path: &str) -> bool {
        self.links.contains_key(&TreePath::from(path))
    }

    /// The symbolic links that lead to the file `path` of the collection.
    pub fn links_to(&self, path: &str) -> impl Iterator<Item = &TreePath> {
        let place = Some(Place::inside(path));
        let links = self.links.iter();
        links.filter_map(move |(link, to)| (*to == place).then_some(link))
    }

    /// Gives a file another name. Its new folder is there from then on; the
    /// old one stays, as it does on the disk.
    pub fn rename(&mut self, old: &str, new: &str) {
        self.files.remove(&TreePath::from(old));
        self.files.insert(TreePath::from(new));
        for (end, _) in new.match_indices('/') {
            self.folders.insert(TreePath::from(&new[..end]));
        }
    }

    /// The place of a full path without links.
    pub fn place_of(&self, real: &Path) -> Place {
        match real.strip_prefix(&self.root) {
            Ok(inside) => {
                let parts: Vec<_> = inside
                    .iter()
                    .map(|part| part.as_encoded_bytes().to_vec())
                    .collect();
                Place::Inside(TreePath::from_bytes(parts.join(&b'/')))
            }
            Err(_) => Place::Outside(real.to_path_buf()),
        }
    }

    /// Where `written` leads from the file at `from`, as a path with `/`. It
    /// must name a file or folder of the tree exactly, with its capitals.
    fn locate(&self, from: &Place, written: &str) -> Option<Place> {
        let is_absolute = written.starts_with('/');
        let mut at = match from {
            Place::Inside(_) if is_absolute => Place::inside(""),
            // The top of a repository is what its own pages mean by a slash.
            Place::Outside(_) if is_absolute => self.place_of(self.repository()?),
            Place::Inside(path) => Place::Inside(folder_of(path)),
            Place::Outside(path) => Place::Outside(path.parent()?.to_path_buf()),
        };
        let top = at.clone();
        for part in written.split('/') {
            at = match part {
                "" | "." => at,
                ".." if is_absolute && at == top => return None,
                ".." => self.above(at)?,
                name => self.below(at, name)?,
            };
        }
        let needs_folder = is_folder(written);
        match &at {
            Place::Inside(path) => {
                let is_there =
                    self.folders.contains(path) || !needs_folder && self.files.contains(path);
                if is_there {
                    return Some(at);
                }
                self.in_other_form(path, needs_folder).map(Place::Inside)
            }
            Place::Outside(_) => Some(at),
        }
    }

    /// The file or folder whose name has the letters of `path`, such as `ü`,
    /// stored in the other form. A disk may take the two for one name, so a
    /// link of this kind can work. `lore check` still faults it.
    fn in_other_form(&self, path: &TreePath, needs_folder: bool) -> Option<TreePath> {
        let wanted = path.as_str().filter(|path| !path.is_ascii())?;
        let is_same = |other: &&TreePath| {
            let other = other.as_str().filter(|other| !other.is_ascii());
            other.is_some_and(|other| same_name(other, wanted))
        };
        let files = self.files.iter().filter(|_| !needs_folder);
        files.chain(&self.folders).find(is_same).cloned()
    }

    fn above(&self, at: Place) -> Option<Place> {
        match at {
            Place::Inside(path) if path.as_bytes().is_empty() => {
                Some(Place::Outside(self.root.parent()?.to_path_buf()))
            }
            Place::Inside(path) => {
                let is_folder = self.folders.contains(&path);
                is_folder.then(|| Place::Inside(folder_of(&path)))
            }
            Place::Outside(path) => Some(Place::Outside(path.parent()?.to_path_buf())),
        }
    }

    fn below(&self, at: Place, name: &str) -> Option<Place> {
        match at {
            Place::Inside(path) => {
                let next = walk::child(&path, name.as_ref());
                match self.links.get(&next) {
                    Some(place) => place.clone(),
                    None => Some(Place::Inside(next)),
                }
            }
            Place::Outside(path) => {
                let next = path.join(name);
                let Ok(real) = fs::canonicalize(&next) else {
                    return Some(self.place_of(&next));
                };
                // Found only because the disk ignores capitals. It keeps the
                // name as it is written, under which `is_outside` finds none.
                let (a, b) = (real.to_string_lossy(), next.to_string_lossy());
                let in_other_capitals = a != b && a.to_lowercase() == b.to_lowercase();
                Some(match in_other_capitals {
                    true => Place::Outside(next),
                    false => self.place_of(&real),
                })
            }
        }
    }
}

/// Whether a path as it is written can only name a folder.
fn is_folder(written: &str) -> bool {
    written.ends_with('/') || written.ends_with("/.")
}

/// Whether `path`, a place outside the collection, is there under this name.
fn is_outside(path: &Path, needs_folder: bool) -> bool {
    let is_kind = !needs_folder || path.is_dir();
    is_kind && fs::canonicalize(path).is_ok_and(|real| real == path)
}

fn folder_of(path: &TreePath) -> TreePath {
    TreePath::from_bytes(crate::links::parent(path.as_bytes()).to_vec())
}

/// How a page names another file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The address of a link.
    Address(Form),
    /// `[[Name]]`.
    Name,
    /// A path in this label.
    Label(&'static str),
}

/// One link of a page, or one path in its labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub kind: Kind,
    /// The line of the file.
    pub line: usize,
    /// The address, name or path as the reader takes it.
    pub target: String,
    /// The bytes of the file that hold it. A label has none, and neither has a
    /// link whose place was not found.
    pub bytes: Option<Range<usize>>,
}

/// What a Markdown file names, also an index that Lore wrote.
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// In the order of the file, first the labels.
    pub references: Vec<Reference>,
    pub labels: Fields,
    /// The bytes of a block of labels that cannot be read. What it names is
    /// not among the references.
    pub broken: Option<Range<usize>>,
    /// Whether Lore wrote it, as an index.
    pub is_index: bool,
}

impl Page {
    pub fn read(content: &str) -> Page {
        let text = content.strip_prefix('\u{feff}').unwrap_or(content);
        let mark = content.len() - text.len();
        let mut page = Page::default();
        let (body, first_line) = match frontmatter::split(text) {
            Split::Missing => {
                page.is_index = index::is_generated(content.as_bytes());
                (text, 1)
            }
            Split::Unterminated => {
                page.broken = Some(mark..content.len());
                (text, 1)
            }
            Split::Block {
                yaml,
                body_offset,
                body_line,
            } => {
                match frontmatter::parse(yaml) {
                    Ok(labels) if labels.duplicates.is_empty() => page.labels = labels,
                    _ => page.broken = Some(mark..mark + body_offset),
                }
                (&text[body_offset..], body_line)
            }
        };
        for label in files_in_labels(&page.labels) {
            page.references.push(Reference {
                kind: Kind::Label(label.label),
                line: label.line,
                target: label.path.to_string(),
                bytes: None,
            });
        }
        let body = markdown::parse_at(body, first_line, content.len() - body.len());
        let lists = [body.links, body.html_links, body.unused_definitions];
        let mut links: Vec<Reference> = lists
            .into_iter()
            .flatten()
            .map(|link| Reference {
                kind: match link.kind {
                    LinkKind::Markdown => Kind::Address(link.form),
                    LinkKind::Wiki => Kind::Name,
                },
                line: link.line,
                target: link.target,
                bytes: link.place,
            })
            .collect();
        links.sort_by_key(|link| (link.line, link.bytes.as_ref().map(|bytes| bytes.start)));
        page.references.extend(links);
        page
    }
}

/// Where a reference leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lead {
    /// It names no file: a web address, or a heading of its own page.
    NoFile,
    /// There is no such file.
    Nowhere,
    /// It leaves the collection, and nothing has this path there.
    Missing(PathBuf),
    To(Place),
    /// The address of a website that stands for this file by the settings. Its
    /// new form is not known.
    ByWebsite(Place),
    /// A name that several files fit.
    Several(Vec<TreePath>),
}

/// Finds where references lead in one tree.
pub struct Targets<'a> {
    tree: &'a Tree,
    settings: &'a Config,
    names: Names<'a>,
}

impl<'a> Targets<'a> {
    pub fn new(tree: &'a Tree, settings: &'a Config) -> Targets<'a> {
        let all = tree.files.iter().map(TreePath::as_bytes);
        let candidates: Vec<&[u8]> = tree
            .files
            .iter()
            .filter(|file| !settings.is_excluded(&file.display()))
            .map(TreePath::as_bytes)
            .collect();
        Targets {
            tree,
            settings,
            names: Names::new(all, &candidates),
        }
    }

    /// Where a reference in the page at `from` leads.
    pub fn lead(&self, from: &Place, reference: &Reference) -> Lead {
        self.lead_of(from, reference.kind, &reference.target)
    }

    fn lead_of(&self, from: &Place, kind: Kind, target: &str) -> Lead {
        let found = |place: Option<Place>, written: &str| match place {
            None => Lead::Nowhere,
            Some(Place::Outside(path)) if !is_outside(&path, is_folder(written)) => {
                Lead::Missing(path)
            }
            Some(place) => Lead::To(place),
        };
        match kind {
            Kind::Label(_) => match self.tree.locate(from, target) {
                Some(Place::Inside(path)) if !self.tree.files.contains(&path) => Lead::Nowhere,
                place => found(place, target),
            },
            Kind::Name => {
                let (name, _) = wiki_parts(target);
                if name.is_empty() || matches!(from, Place::Outside(_)) {
                    return Lead::NoFile;
                }
                let place = |path: &&[u8]| TreePath::from_bytes(path.to_vec());
                match self.names.find(name).as_slice() {
                    [] => Lead::Nowhere,
                    [one] => Lead::To(Place::Inside(place(one))),
                    several => Lead::Several(several.iter().map(place).collect()),
                }
            }
            Kind::Address(_) => {
                let target = target.trim();
                if let Place::Inside(_) = from {
                    match addresses::map(&self.settings.addresses, target) {
                        Some(Mapped::To(place)) => {
                            let top = Place::inside("");
                            let files = place.files.iter().map(|file| (file, false));
                            let folder = place.folder.iter().map(|folder| (folder, true));
                            let mut places = files.chain(folder).filter_map(|(path, any)| {
                                let place = self.tree.locate(&top, &format!("/{path}"))?;
                                let is_file = matches!(&place, Place::Inside(path)
                                    if self.tree.files.contains(path));
                                (any || is_file).then_some(place)
                            });
                            return places.next().map_or(Lead::Nowhere, Lead::ByWebsite);
                        }
                        Some(Mapped::Leaves | Mapped::WithUser(_)) => return Lead::NoFile,
                        None => {}
                    }
                }
                if target.is_empty() || target.starts_with("//") || has_scheme(target) {
                    return Lead::NoFile;
                }
                let (path, _) = split_address(target);
                if path.is_empty() {
                    return Lead::NoFile;
                }
                // No name of a file holds a slash.
                let is_website = target.starts_with('/')
                    && path_parts(target).iter().any(|part| part.contains('/'));
                if is_website {
                    return Lead::Nowhere;
                }
                found(self.tree.locate(from, &path), &path)
            }
        }
    }

    /// How `reference` is written so that it leads from the page at `from` to
    /// the file `to`. `content` is the page as it was read. Whatever can stay
    /// does: a slash or `./` in front, a heading behind `#`, the form of the
    /// folders. `None` if there is no such form.
    pub fn written(
        &self,
        from: &Place,
        reference: &Reference,
        content: &str,
        to: &Place,
    ) -> Option<String> {
        let leads = |text: &String| {
            let text = text.trim();
            self.lead_of(from, reference.kind, text) == Lead::To(to.clone())
        };
        match reference.kind {
            Kind::Label(_) => {
                let old = &reference.target;
                let path = self.path_between(from, to, old.starts_with('/'), str::to_string)?;
                [in_same_folder(old, to, str::to_string), Some(path)]
                    .into_iter()
                    .flatten()
                    .map(|path| with_dot(path, old))
                    .find(leads)
            }
            Kind::Name => {
                let old = content.get(reference.bytes.clone()?)?;
                let (name, rest) = old.split_at(old.find('#').unwrap_or(old.len()));
                self.name_for(name.trim_end(), to)
                    .map(|name| format!("{name}{rest}"))
            }
            Kind::Address(form) => {
                let bytes = reference.bytes.clone()?;
                let old = content.get(bytes.clone())?;
                let in_angles = form != Form::Html
                    && content[..bytes.start].ends_with('<')
                    && content[bytes.end..].starts_with('>');
                let (old, rest) = old.split_at(end_of_path(old));
                let kept: Vec<&str> = old.split('/').collect();
                let write = |name: &str| {
                    let same = kept.iter().find(|part| split_address(part).0 == name);
                    same.map_or_else(|| encoded(name, in_angles), |part| part.to_string())
                };
                let mut path = self.path_between(from, to, old.starts_with('/'), write)?;
                if old.ends_with('/') && !path.ends_with('/') {
                    path.push('/');
                }
                let path = [in_same_folder(old, to, write), Some(path)]
                    .into_iter()
                    .flatten()
                    .map(|path| with_dot(path, old))
                    .find(leads)?;
                Some(format!("{path}{rest}"))
            }
        }
    }

    /// Whether `reference` in `content` names the file `to` exactly as it is
    /// stored, also a letter such as `ü`.
    pub fn is_exact(&self, from: &Place, reference: &Reference, content: &str, to: &Place) -> bool {
        let old = match (&reference.bytes, reference.kind) {
            (_, Kind::Name) => return true,
            (Some(bytes), Kind::Address(_)) => content.get(bytes.clone()),
            _ => Some(&*reference.target),
        };
        let new = self.written(from, reference, content, to);
        new.is_none() || new.as_deref() == old
    }

    /// The path from the folder of the page `from` to `to`, with every name in
    /// the form that `write` gives it, or the path from the top of the
    /// collection with a slash in front.
    fn path_between(
        &self,
        from: &Place,
        to: &Place,
        from_top: bool,
        write: impl Fn(&str) -> String,
    ) -> Option<String> {
        if from_top {
            let Place::Inside(path) = to else { return None };
            let parts: Vec<String> = path.as_str()?.split('/').map(write).collect();
            return Some(format!("/{}", parts.join("/")));
        }
        let (mut from, to) = (self.parts(from)?, self.parts(to)?);
        from.pop();
        let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
        let up = from[same..].iter().map(|_| "..".to_string());
        let down = to[same..].iter().map(|name| write(name));
        let parts: Vec<String> = up.chain(down).collect();
        Some(match parts.is_empty() {
            true => ".".to_string(),
            false => parts.join("/"),
        })
    }

    /// The names in the full path of a place.
    fn parts(&self, place: &Place) -> Option<Vec<String>> {
        let full = match place {
            Place::Inside(path) => self.tree.root.join(path.as_str()?),
            Place::Outside(path) => path.clone(),
        };
        let parts = full.iter().map(|part| part.to_str().map(str::to_string));
        parts.collect()
    }

    /// The name in `[[..]]` for the file `to`, with as many folders as `old`
    /// has, or more if other files would fit too.
    fn name_for(&self, old: &str, to: &Place) -> Option<String> {
        let Place::Inside(path) = to else { return None };
        let whole = path
            .as_str()
            .filter(|path| !path.contains(['[', ']', '|', '#']))?;
        let slash = if old.starts_with('/') { "/" } else { "" };
        let old = old.trim_start_matches('/');
        let ending = |path: &str| {
            let name = path.rsplit('/').next().unwrap_or(path);
            let dot = name.rfind('.').filter(|dot| *dot > 0);
            dot.map(|dot| name[dot..].to_lowercase())
        };
        let bare = &whole[..whole.len() - ending(whole).map_or(0, |ending| ending.len())];
        let with_ending = ending(old).is_some() && ending(old) == ending(whole);
        let forms = if with_ending {
            [whole; 2]
        } else {
            [bare, whole]
        };
        forms.into_iter().find_map(|form| {
            let parts: Vec<&str> = form.split('/').collect();
            let folders = old.split('/').count().min(parts.len());
            (folders..=parts.len())
                .map(|n| format!("{slash}{}", parts[parts.len() - n..].join("/")))
                .find(|name| {
                    self.lead_of(&Place::inside(""), Kind::Name, name) == Lead::To(to.clone())
                })
        })
    }

    /// The places in `text`, the file at `from`, that name one of `files`
    /// without being a link: the byte at which each path begins.
    pub fn mentions(&self, from: &Place, text: &str, files: &[&str]) -> Vec<usize> {
        let top = Place::inside("");
        let in_repository = self.tree.repository().map(|dir| dir.join("top"));
        let in_repository = in_repository.map(|page| self.tree.place_of(&page));
        let mut found = BTreeSet::new();
        for file in files {
            let place = Some(Place::inside(file));
            let name = file.rsplit('/').next().unwrap_or(file);
            for (at, _) in text.match_indices(name) {
                let behind = &text[at + name.len()..];
                let mut next = behind.chars();
                let goes_on = match next.next() {
                    Some('.') => next.next().is_some_and(char::is_alphanumeric),
                    Some(c) => c.is_alphanumeric() || matches!(c, '-' | '_' | '/'),
                    None => false,
                };
                if goes_on {
                    continue;
                }
                let ends_path = |c: char| c.is_whitespace() || "\"'`()<>[]{},;:=|*!".contains(c);
                let start = text[..at].rfind(ends_path);
                let start = start.map_or(0, |i| {
                    i + text[i..].chars().next().map_or(1, char::len_utf8)
                });
                let path = &text[start..at + name.len()];
                let from = [Some(from), Some(&top), in_repository.as_ref()];
                if from
                    .into_iter()
                    .flatten()
                    .any(|from| self.tree.locate(from, path) == place)
                {
                    found.insert(start);
                }
            }
        }
        found.into_iter().collect()
    }
}

/// A byte in the line of `block`, labels that nobody can read, that may name
/// one of `files`, in whatever spelling. Signs that stand for others make it
/// unclear, and then it is the first of them.
pub fn may_name(block: &str, files: &[&str]) -> Option<usize> {
    // Without blanks, because a name may go on in the next line.
    let bare = |text: &str| {
        let signs = text.chars().filter(|c| !c.is_whitespace());
        composed(&signs.collect::<String>()).to_lowercase()
    };
    let plain = bare(block);
    // Behind the first `%` the places are no longer those of the block.
    let decoded = bare(&split_address(&plain.replace(['#', '?'], " ")).0);
    for file in files {
        let name = bare(file.rsplit('/').next().unwrap_or(file));
        if plain.contains(&name) {
            // The end of the shortest beginning that holds it.
            let mut lines = block.split_inclusive('\n');
            let mut start = 0;
            let mut end = 0;
            while !bare(&block[..end]).contains(&name) {
                start = end;
                end += lines.next()?.len();
            }
            return Some(start);
        }
        if decoded.contains(&name) {
            return block.find('%');
        }
    }
    // `"\x61"` is an `a` in the labels, and nobody can tell here.
    block.match_indices('\\').map(|(at, _)| at).find(|at| {
        let next = block[at + 1..].chars().next();
        next.is_some_and(|c| "xuU".contains(c))
    })
}

/// Whether Lore reads `path` as a page of Markdown.
pub fn is_page(path: &TreePath) -> bool {
    is_markdown_path(path)
}

/// `old` with the name of the file `to` in place of its last part.
fn in_same_folder(old: &str, to: &Place, write: impl Fn(&str) -> String) -> Option<String> {
    let Place::Inside(to) = to else { return None };
    let folder = &old[..old.rfind('/').map_or(0, |i| i + 1)];
    let name = to.as_str()?.rsplit('/').next()?;
    (folder.len() < old.len()).then(|| format!("{folder}{}", write(name)))
}

/// `path` with `./` in front if `old` had it, or if it would be read as the
/// address of a website or a Windows drive path without it.
fn with_dot(path: String, old: &str) -> String {
    let had = old.starts_with("./") && !path.starts_with('.') && !path.starts_with('/');
    if had || has_scheme(&path) || is_windows_drive_path(&path) {
        format!("./{path}")
    } else {
        path
    }
}

/// Where the path in the address of a link ends, before `?` or `#`. The one in
/// `&#38;` does not count.
fn end_of_path(address: &str) -> usize {
    let mut before = ' ';
    for (at, c) in address.char_indices() {
        if c == '?' || c == '#' && before != '&' {
            return at;
        }
        before = c;
    }
    address.len()
}

/// The name of a file or folder as a part of an address. `in_angles` says that
/// `<` and `>` stand around the address, so that it may hold a blank.
fn encoded(name: &str, in_angles: bool) -> String {
    let mut depth = 0;
    let is_balanced = name.chars().all(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        depth >= 0
    }) && depth == 0;
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        let stays = match c {
            ' ' => in_angles,
            '(' | ')' => in_angles || is_balanced,
            '<' | '>' | '[' | ']' | '"' | '\'' | '\\' | '#' | '?' | '%' | '|' | '`' | '&' => false,
            _ => !c.is_control() && !c.is_whitespace(),
        };
        if stays {
            out.push(c);
            continue;
        }
        for byte in c.encode_utf8(&mut [0; 4]).bytes() {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> Tree {
        let mut tree = Tree {
            root: PathBuf::from("/nowhere/affairs"),
            repository: None,
            files: BTreeSet::new(),
            folders: BTreeSet::from([TreePath::from("")]),
            links: BTreeMap::new(),
        };
        for file in files {
            tree.rename(file, file);
        }
        tree
    }

    fn settings(text: &str) -> Config {
        let types = "labels: {title: {form: text}}\ntypes: {note: {required: [title]}}\n";
        Config::parse(&format!("{types}{text}")).unwrap()
    }

    /// The page `content` at `from` with its first reference written anew, so
    /// that it leads to `to`.
    fn rewritten(tree: &Tree, from: &str, content: &str, to: &str) -> Option<String> {
        let settings = settings("exclude: []");
        let targets = Targets::new(tree, &settings);
        let page = Page::read(content);
        let to = Place::inside(to);
        targets.written(&Place::inside(from), &page.references[0], content, &to)
    }

    #[test]
    fn a_reference_leads_where_the_check_says() {
        let tree = tree(&["a.md", "guides/b.md", "guides/car.pdf", "notes/a.md"]);
        let settings = settings("addresses: [{begins: /docs, folder: guides}]");
        let targets = Targets::new(&tree, &settings);
        let inside = |path: &str| Lead::To(Place::inside(path));
        for (written, lead) in [
            ("[x](../a.md#top)", inside("a.md")),
            ("[x](/guides/car.pdf)", inside("guides/car.pdf")),
            ("[x](c%61r.pdf)", inside("guides/car.pdf")),
            ("[x](../notes/)", inside("notes")),
            ("[x](b.md/)", Lead::Nowhere),
            ("[x](B.md)", Lead::Nowhere),
            ("[x](../gone/../a.md)", Lead::Nowhere),
            // It climbs above the website that the settings map.
            ("[x](/../a.md)", Lead::NoFile),
            ("[x](#top)", Lead::NoFile),
            ("[x](https://example.org/a.md)", Lead::NoFile),
            // Nothing of the kind is on any disk.
            ("[x](../../b.md)", Lead::Missing("/nowhere/b.md".into())),
            ("[x](../../affairs/a.md)", inside("a.md")),
            (
                "[x](/docs/b)",
                Lead::ByWebsite(Place::inside("guides/b.md")),
            ),
            ("[[b#Part]]", inside("guides/b.md")),
            (
                "[[a]]",
                Lead::Several(vec!["a.md".into(), "notes/a.md".into()]),
            ),
            ("[[notes/a]]", inside("notes/a.md")),
            ("[[c]]", Lead::Nowhere),
        ] {
            let page = Page::read(written);
            let from = Place::inside("guides/b.md");
            assert_eq!(targets.lead(&from, &page.references[0]), lead, "{written}");
        }
    }

    #[test]
    fn a_letter_stored_in_the_other_form_names_the_same_file() {
        let tree = tree(&["a/B\u{fc}s.md", "u\u{308}/b.md"]);
        let settings = settings("exclude: []");
        let targets = Targets::new(&tree, &settings);
        for (written, lead) in [
            (
                "[x](a/Bu\u{308}s.md)",
                Lead::To(Place::inside("a/B\u{fc}s.md")),
            ),
            ("[x](\u{fc}/)", Lead::To(Place::inside("u\u{308}"))),
            ("[x](a/Bu\u{308}s.md/)", Lead::Nowhere),
            ("[x](a/B\u{f6}s.md)", Lead::Nowhere),
        ] {
            let page = Page::read(written);
            let from = Place::inside("c.md");
            assert_eq!(targets.lead(&from, &page.references[0]), lead, "{written}");
        }
    }

    #[test]
    fn a_page_from_outside_leads_in() {
        let mut tree = tree(&["insurance/car.md"]);
        tree.repository = Some("/nowhere".into());
        let settings = settings("exclude: []");
        let targets = Targets::new(&tree, &settings);
        let readme = Place::Outside("/nowhere/README.md".into());
        for written in ["affairs/insurance/car.md", "/affairs/insurance/car.md"] {
            let page = Page::read(&format!("[x]({written})")).references;
            let lead = Lead::To(Place::inside("insurance/car.md"));
            assert_eq!(targets.lead(&readme, &page[0]), lead);
        }
    }

    #[test]
    fn a_link_keeps_its_form() {
        let tree = tree(&[
            "guides/a.md",
            "insurance/car-2026.md",
            "insurance/car (2026).md",
            "insurance/a) 50%.md",
            "m\u{fc}ll/x:y.md",
            "x:y.md",
        ]);
        let car = "insurance/car-2026.md";
        for (from, content, to, new) in [
            (
                "guides/a.md",
                "[x](../insurance/car.md)",
                car,
                "../insurance/car-2026.md",
            ),
            (
                "guides/a.md",
                "[x](/insurance/car.md#top)",
                car,
                "/insurance/car-2026.md#top",
            ),
            (
                "guides/a.md",
                "[x](./../insurance/car.md?a#b)",
                car,
                "./../insurance/car-2026.md?a#b",
            ),
            ("insurance/b.md", "[x](./car.md)", car, "./car-2026.md"),
            (
                "insurance/b.md",
                "[x](../insurance/car.md)",
                car,
                "../insurance/car-2026.md",
            ),
            (
                "insurance/b.md",
                "[x](car.md)",
                "insurance/car (2026).md",
                "car%20(2026).md",
            ),
            (
                "insurance/b.md",
                "[x](<car.md>)",
                "insurance/car (2026).md",
                "car (2026).md",
            ),
            (
                "insurance/b.md",
                "[x](car.md)",
                "insurance/a) 50%.md",
                "a%29%2050%25.md",
            ),
            (
                "insurance/b.md",
                "[x]: car.md \"The car\"",
                car,
                "car-2026.md",
            ),
            (
                "insurance/b.md",
                "<a href=\"car.md\">x</a>",
                car,
                "car-2026.md",
            ),
            // The part that stays keeps its spelling.
            (
                "guides/a.md",
                "[x](../m%C3%BCll/a.md)",
                "m\u{fc}ll/x:y.md",
                "../m%C3%BCll/x:y.md",
            ),
            ("a.md", "[x](guides/a.md)", "x:y.md", "./x:y.md"),
            ("insurance/b.md", "[[car]]", car, "car-2026"),
            (
                "insurance/b.md",
                "[[insurance/car.md#Part|text]]",
                car,
                "insurance/car-2026.md#Part",
            ),
            // `a` alone would fit two files.
            (
                "b.md",
                "---\nabout: insurance/car.md\n---\n",
                "insurance/car (2026).md",
                "insurance/car (2026).md",
            ),
            (
                "insurance/b.md",
                "---\nabout: /insurance/car.md\n---\n",
                car,
                "/insurance/car-2026.md",
            ),
        ] {
            assert_eq!(
                rewritten(&tree, from, content, to).as_deref(),
                Some(new),
                "{content}"
            );
        }
        assert_eq!(
            rewritten(&tree, "b.md", "[[car]]", "insurance/gone.md"),
            None
        );
    }

    #[test]
    fn a_name_gets_more_folders_until_one_file_fits() {
        let tree = tree(&["plan.md", "old/plan.md", "old/x/plan.md"]);
        let name = |to| rewritten(&tree, "b.md", "[[car]]", to);
        assert_eq!(name("old/x/plan.md").as_deref(), Some("x/plan"));
        assert_eq!(name("old/plan.md").as_deref(), Some("old/plan"));
        // `[[plan]]` and every longer form of it fits the others too.
        assert_eq!(name("plan.md"), None);
    }

    #[test]
    fn a_path_that_is_no_link_is_found() {
        let tree = tree(&["insurance/car.md", "guides/a.md", "guides/car.md"]);
        let settings = settings("exclude: []");
        let targets = Targets::new(&tree, &settings);
        let found = |from: &str, text: &str| {
            targets.mentions(&Place::inside(from), text, &["insurance/car.md"])
        };
        assert_eq!(found("guides/a.md", "cp ../insurance/car.md x"), [3]);
        assert_eq!(found("lore.yaml", "- \"insurance/car.md\""), [3]);
        assert_eq!(found("insurance/x.sh", "car.md."), [0]);
        for text in ["car.md", "car.md.bak", "insurance/car.mdx", "oscar.md"] {
            assert_eq!(found("guides/a.md", text), [0; 0], "{text}");
        }
    }

    #[test]
    fn a_block_that_cannot_be_read_is_searched_in_every_spelling() {
        let files = ["insurance/M\u{fc}ll car.md"];
        for block in [
            "about: insurance/m\u{fc}ll car.md\nx",
            "about: Mu\u{308}ll%20c%61r.md",
            "about: M\u{fc}ll\n  car.md",
            "about: \"\\x4d\"",
        ] {
            assert!(may_name(block, &files).is_some(), "{block}");
        }
        assert_eq!(may_name("a: [\nabout: M\u{fc}ll car.md", &files), Some(5));
        for block in ["about: other.md", "title: 100% [", "note: C:\\temp ["] {
            assert_eq!(may_name(block, &files), None, "{block}");
        }
    }

    #[test]
    fn a_block_that_cannot_be_read_is_named_and_its_links_count() {
        let page = Page::read("\u{feff}---\na: [\n---\n[x](a.md)\n");
        assert_eq!(page.broken, Some(3..16));
        assert_eq!(page.references[0].bytes, Some(20..24));
        let twice = Page::read("---\na: 1\na: 2\n---\n");
        assert!(twice.broken.is_some());
    }
}
