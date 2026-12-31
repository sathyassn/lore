//! Links, headings and link targets in a Markdown body, with their places.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use pulldown_cmark::{BrokenLink, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

/// What Lore reads beyond plain Markdown.
pub(crate) const OPTIONS: Options = Options::ENABLE_WIKILINKS
    .union(Options::ENABLE_TABLES)
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS);

/// How a link was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkKind {
    /// An inline link or image, or a reference definition.
    Markdown,
    /// `[[target]]` or `[[target|label]]`.
    Wiki,
}

/// The characters around the address of a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `[text](address)` or `<address>`.
    Plain,
    /// `[name]: address`.
    Definition,
    /// `[[address]]`.
    Wiki,
    /// `href="address"` or `src="address"` in an HTML tag.
    Html,
}

/// One link found in the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: LinkKind,
    pub target: String,
    /// File line of the link.
    pub line: usize,
    pub form: Form,
    /// Whether the document shows the file (`![..](..)`, `![[..]]`, `<img src>`,
    /// or a definition that a picture uses) instead of leading to it.
    pub picture: bool,
    /// The bytes of the file that hold the address as written, without the
    /// blanks, angle brackets or quotes around it. Nothing may be written when
    /// it is `None`: the address was read, but its place was not found.
    pub place: Option<Range<usize>>,
    /// The address in `[[..]] (address)`. The blank before it keeps the two
    /// from being one link.
    pub after_blank: Option<String>,
    /// File lines of Markdown table rows containing uses of this link.
    pub table_rows: Vec<usize>,
    /// File lines of Markdown table rows containing non-image link uses.
    pub link_table_rows: Vec<usize>,
    /// Whether this link has any use outside a Markdown table row.
    pub has_non_table_use: bool,
}

/// `[text][name]` where nothing defines `name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undefined {
    pub name: String,
    /// File line of the link.
    pub line: usize,
}

/// One heading written with `#` or underlined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// 1 for the highest level, 6 for the lowest.
    pub level: u8,
    /// Its text without formatting and without a name in `{#name}`.
    pub text: String,
    /// File line of the heading.
    pub line: usize,
}

/// What the body offers to the link checks and index generation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Body {
    /// Links in Markdown, without those of `unused_definitions`.
    pub links: Vec<Link>,
    /// Links in HTML tags.
    pub html_links: Vec<Link>,
    /// Definitions that no link or picture uses, and repeats of a definition,
    /// of which only the first one counts. They lead nobody anywhere.
    pub unused_definitions: Vec<Link>,
    /// Uses of a definition that does not exist. A name in single brackets is
    /// mostly plain text and not among them.
    pub undefined: Vec<Undefined>,
    /// GitHub-style heading slugs, repeats numbered `-1`, `-2`.
    pub anchors: BTreeSet<String>,
    /// Further link targets, written in the text itself: `{#name}` at the end
    /// of a heading, `id` of any HTML tag, `name` of `<a>`.
    pub names: BTreeSet<String>,
    pub headings: Vec<Heading>,
    /// Text of the first non-empty level-1 heading, if any.
    pub title: Option<String>,
    /// Markdown file paths named inside inline code spans (never fenced code
    /// blocks), used as inbound references for orphan detection only.
    pub code_spans: Vec<String>,
}

/// Parses `body`, whose first line is file line `first_line`. The places are
/// those in `body` itself; [`parse_at`] gives those in the whole file.
pub fn parse(body: &str, first_line: usize) -> Body {
    parse_at(body, first_line, 0)
}

/// If an inline code span names a Markdown file path (with optional `#anchor`
/// or `:line` suffix), returns the normalized path without leading `./`.
fn inline_code_markdown_path(text: &str) -> Option<&str> {
    let base = text.trim().split(['#', ':']).next()?.trim();
    let base = base.strip_prefix("./").unwrap_or(base);
    if base.is_empty() || base.contains(char::is_whitespace) {
        return None;
    }
    let lower_end = base.rsplit_once('.')?.1;
    (lower_end.eq_ignore_ascii_case("md") || lower_end.eq_ignore_ascii_case("markdown"))
        .then_some(base)
}

/// Parses `body`, which begins at line `first_line` and byte `first_byte` of
/// its file. A byte order mark counts as three bytes.
///
/// Text inside code fences, indented code and inline code is never read as a
/// link. Reference-style links are read from their definitions, so each
/// definition is checked once however often it is used, and one that no link
/// or image uses is not among `links`.
pub fn parse_at(body: &str, first_line: usize, first_byte: usize) -> Body {
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(body.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let line_of = |offset: usize| line_starts.partition_point(|&s| s <= offset) + first_line - 1;

    let options = OPTIONS;
    let mut out = Body::default();
    let mut slugger = Slugger::default();
    let in_file = |place: Range<usize>| place.start + first_byte..place.end + first_byte;
    let mut heading: Option<OpenHeading> = None;
    // Each used label: (used as picture, table rows where used, table rows where used as a non-image link, used outside a table row).
    let mut used_labels: BTreeMap<String, (bool, BTreeSet<usize>, BTreeSet<usize>, bool)> =
        BTreeMap::new();
    let mut opened: Vec<OpenLink> = Vec::new();
    let mut image_depth: usize = 0;
    let mut open_html_a: Option<OpenHtmlLink> = None;
    let mut html_block: Option<Html> = None;
    let mut in_table_row: Option<usize> = None;
    // Where the address in `[[1]](<address>)` ends. The parser reads `[[1]]`
    // alone, and then the address once more as a link or HTML tag.
    let mut address_end = 0;
    // What looks like a definition and has no part in any event is one that
    // the parser left out, because an earlier one has the same label.
    let mut maybe_definitions = lines_like_definitions(body);
    let bracketed = bracketed_links(body, options);
    let undefined = RefCell::new(BTreeMap::new());
    let not_defined = |link: BrokenLink| {
        if link.link_type == LinkType::Reference && is_written_as_link(body, &link) {
            undefined
                .borrow_mut()
                .insert(link.span.start, link.reference.to_string());
        }
        None
    };

    let mut events =
        Parser::new_with_broken_link_callback(body, options, Some(not_defined)).into_offset_iter();
    for (event, range) in events.by_ref() {
        if !maybe_definitions.is_empty() && !range.is_empty() && !is_container(&event) {
            let read: Vec<usize> = maybe_definitions.range(range.clone()).copied().collect();
            for start in read {
                maybe_definitions.remove(&start);
            }
        }
        if matches!(event, Event::End(TagEnd::Image)) {
            image_depth = image_depth.saturating_sub(1);
        }
        if let Event::End(TagEnd::Link | TagEnd::Image) = event {
            if let Some(OpenLink {
                inline,
                text_end,
                nav_link,
                nav_ref,
                has_label,
                has_hidden,
            }) = opened.pop()
            {
                if let Some(index) = inline {
                    let link: &mut Link = &mut out.links[index];
                    link.place = inline_address(body, text_end..range.end)
                        .and_then(|place| confirmed(body, place, &link.target))
                        .map(in_file);
                }
                if has_label && !has_hidden {
                    if let Some((index, row)) = nav_link {
                        out.links[index].link_table_rows.push(row);
                    }
                    if let Some((label, row)) = nav_ref {
                        used_labels.entry(label).or_default().2.insert(row);
                    }
                }
            }
        }
        if let Some(around) = opened.last_mut() {
            around.text_end = around.text_end.max(range.end);
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some(OpenHeading {
                    level,
                    text: String::new(),
                    code_end: 0,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(OpenHeading {
                    level,
                    text,
                    code_end,
                }) = heading.take()
                {
                    let trimmed = text.trim();
                    if level == HeadingLevel::H1 && out.title.is_none() && !trimmed.is_empty() {
                        out.title = Some(trimmed.to_string());
                    }
                    out.anchors.insert(slugger.slug(&text));
                    let named = heading_name(&text, code_end)
                        .filter(|(_, name)| !body[range.clone()].contains(&format!("\\{{#{name}")));
                    let shown = match named {
                        Some((shown, name)) => {
                            out.names.insert(composed(name));
                            shown
                        }
                        None => trimmed,
                    };
                    out.headings.push(Heading {
                        level: level as u8,
                        text: shown.to_string(),
                        line: line_of(range.start),
                    });
                }
            }
            Event::Text(text) => {
                if let Some(h) = heading.as_mut() {
                    h.text.push_str(&text);
                }
                if !text.trim().is_empty() {
                    if let Some(a) = open_html_a.as_mut() {
                        a.has_label = true;
                    }
                    for link in &mut opened {
                        link.has_label = true;
                    }
                }
            }
            Event::Code(text) => {
                if let Some(h) = heading.as_mut() {
                    h.text.push_str(&text);
                    h.code_end = h.text.len();
                }
                if !text.trim().is_empty() {
                    if let Some(a) = open_html_a.as_mut() {
                        a.has_label = true;
                    }
                    for link in &mut opened {
                        link.has_label = true;
                    }
                }
                if let Some(path) = inline_code_markdown_path(&text) {
                    out.code_spans.push(path.to_string());
                }
            }
            Event::Start(Tag::TableRow) => {
                in_table_row = Some(line_of(range.start));
                open_html_a = None;
            }
            Event::End(TagEnd::TableRow) => {
                in_table_row = None;
                open_html_a = None;
            }
            Event::Start(Tag::TableCell) | Event::End(TagEnd::TableCell) => {
                open_html_a = None;
            }
            Event::Start(Tag::HtmlBlock) => html_block = Some(Html::default()),
            Event::Html(text) => {
                if let Some(block) = html_block.as_mut() {
                    block.push(&text, range);
                }
            }
            Event::End(TagEnd::HtmlBlock) => {
                if let Some(block) = html_block.take() {
                    let _ = block.read(body, &mut out, line_of, in_file, in_table_row, false);
                }
            }
            Event::InlineHtml(text) if range.start >= address_end => {
                if is_closing_a(&text) {
                    if let Some(a) = open_html_a.take().filter(|a| a.has_label && !a.has_hidden) {
                        out.html_links[a.index].link_table_rows.push(a.table_row);
                    }
                } else {
                    let mut tag = Html::default();
                    tag.push(&text, range);
                    if let Some(a) = tag.read(
                        body,
                        &mut out,
                        line_of,
                        in_file,
                        in_table_row,
                        image_depth == 0,
                    ) {
                        open_html_a = Some(a);
                    } else {
                        for parsed in tags(&text) {
                            if parsed.hidden {
                                if let Some(a) = open_html_a.as_mut() {
                                    a.has_hidden = true;
                                }
                                for link in &mut opened {
                                    link.has_hidden = true;
                                }
                            } else if parsed.name == "img" {
                                if let Some(a) = open_html_a.as_mut() {
                                    a.has_label = true;
                                }
                                for link in &mut opened {
                                    link.has_label = true;
                                }
                            }
                        }
                    }
                }
            }
            Event::Start(
                ref tag @ (Tag::Link {
                    link_type,
                    ref dest_url,
                    ref id,
                    ..
                }
                | Tag::Image {
                    link_type,
                    ref dest_url,
                    ref id,
                    ..
                }),
            ) => {
                let picture = matches!(tag, Tag::Image { .. });
                let navigable = !picture && image_depth == 0;
                if picture {
                    if let Some(a) = open_html_a.as_mut() {
                        a.has_label = true;
                    }
                    for link in &mut opened {
                        link.has_label = true;
                    }
                    image_depth += 1;
                }
                // For a link behind the bar of `[[..|..]]` the parser gives the
                // place of the bar, which may lie inside the link.
                let mark = if picture { "![" } else { "[" };
                let start = if body[range.start..].starts_with(mark) {
                    range.start
                } else {
                    body[..range.start].rfind(mark).unwrap_or(range.start)
                };
                let mut open = OpenLink {
                    inline: None,
                    text_end: start,
                    nav_link: None,
                    nav_ref: None,
                    has_label: false,
                    has_hidden: false,
                };
                if range.start < address_end {
                    opened.push(open);
                    continue;
                }
                let mut target = dest_url.to_string();
                let mut after_blank = None;
                let (kind, form, place) = match link_type {
                    LinkType::WikiLink { .. }
                        if body[range.end..].starts_with(['(', '['])
                            && bracketed.contains_key(&range.start) =>
                    {
                        // `[[1]](notes.md)` is a link whose text is `[1]`.
                        let link = &bracketed[&range.start];
                        opened.push(open);
                        if let Some(label) = &link.label {
                            let entry = used_labels.entry(label.clone()).or_default();
                            entry.0 |= picture;
                            match in_table_row {
                                Some(row) => {
                                    entry.1.insert(row);
                                    if navigable {
                                        entry.2.insert(row);
                                    }
                                }
                                None => entry.3 = true,
                            }
                            continue;
                        }
                        address_end = link.end;
                        target = link.target.clone();
                        let place = inline_address(body, range.end - 1..link.end)
                            .and_then(|place| confirmed(body, place, &target));
                        out.links.push(Link {
                            kind: LinkKind::Markdown,
                            target,
                            line: line_of(range.start),
                            form: Form::Plain,
                            picture,
                            place: place.map(in_file),
                            after_blank,
                            table_rows: in_table_row.into_iter().collect(),
                            link_table_rows: if navigable {
                                in_table_row.into_iter().collect()
                            } else {
                                Vec::new()
                            },
                            has_non_table_use: in_table_row.is_none(),
                        });
                        continue;
                    }
                    LinkType::Inline => {
                        // Its place is known once the text before it is read.
                        open.inline = Some(out.links.len());
                        (LinkKind::Markdown, Form::Plain, None)
                    }
                    LinkType::Autolink => (
                        LinkKind::Markdown,
                        Form::Plain,
                        confirmed(body, range.start + 1..range.end - 1, dest_url),
                    ),
                    LinkType::WikiLink { .. } => {
                        let inside = range.start + if picture { 3 } else { 2 }..range.end;
                        let place = wiki_address(body, inside, dest_url);
                        if let Some(place) = &place {
                            target = body[place.clone()].to_string();
                        }
                        after_blank = address_after_blank(body, range.end);
                        (LinkKind::Wiki, Form::Wiki, place)
                    }
                    // Reference forms come from their definitions below.
                    LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                        let entry = used_labels.entry(id.to_string()).or_default();
                        entry.0 |= picture;
                        match in_table_row {
                            Some(row) => {
                                entry.1.insert(row);
                                if navigable {
                                    open.nav_ref = Some((id.to_string(), row));
                                }
                            }
                            None => entry.3 = true,
                        }
                        opened.push(open);
                        continue;
                    }
                    // Bare e-mail autolinks are never files.
                    _ => {
                        opened.push(open);
                        continue;
                    }
                };
                if let Some(row) = in_table_row.filter(|_| navigable) {
                    open.nav_link = Some((out.links.len(), row));
                }
                open.has_label =
                    matches!(link_type, LinkType::Autolink | LinkType::WikiLink { .. });
                opened.push(open);
                out.links.push(Link {
                    kind,
                    target,
                    line: line_of(range.start),
                    form,
                    picture,
                    place: place.map(in_file),
                    after_blank,
                    table_rows: in_table_row.into_iter().collect(),
                    link_table_rows: Vec::new(),
                    has_non_table_use: in_table_row.is_none(),
                });
            }
            _ => {}
        }
    }
    // Looking each label up lets the parser ignore letter case; two spellings
    // of one label find the same definition, kept once by its position.
    let known = events.reference_definitions();
    let mut used: BTreeMap<usize, (bool, BTreeSet<usize>, BTreeSet<usize>, bool)> = BTreeMap::new();
    for (label, (picture, rows, link_rows, non_table)) in &used_labels {
        if let Some(def) = known.get(label) {
            let entry = used.entry(def.span.start).or_default();
            entry.0 |= *picture;
            entry.1.extend(rows.iter().copied());
            entry.2.extend(link_rows.iter().copied());
            entry.3 |= *non_table;
        }
    }
    let definition = |start: usize, target: String, place: Option<Range<usize>>| {
        let (picture, table_rows, link_table_rows, has_non_table_use) = match used.get(&start) {
            Some((picture, rows, link_rows, non_table)) => (
                *picture,
                rows.iter().copied().collect(),
                link_rows.iter().copied().collect(),
                *non_table,
            ),
            None => (false, Vec::new(), Vec::new(), true),
        };
        Link {
            kind: LinkKind::Markdown,
            target,
            line: line_of(start),
            form: Form::Definition,
            picture,
            place: place.map(in_file),
            after_blank: None,
            table_rows,
            link_table_rows,
            has_non_table_use,
        }
    };
    let mut definitions: Vec<Link> = Vec::new();
    let mut unused: BTreeMap<usize, Link> = BTreeMap::new();
    for (_, def) in known.iter() {
        let start = def.span.start;
        let place = definition_address(body, start)
            .and_then(|found| confirmed(body, found.address, &def.dest));
        let link = definition(start, def.dest.to_string(), place);
        if used.contains_key(&start) {
            definitions.push(link);
        } else {
            unused.insert(start, link);
        }
        let inside: Vec<usize> = maybe_definitions.range(def.span.clone()).copied().collect();
        for start in inside {
            maybe_definitions.remove(&start);
        }
    }
    for start in maybe_definitions {
        if let Some(found) = definition_address(body, start) {
            let target = decoded(&body[found.whole]);
            let place = confirmed(body, found.address, &target);
            unused.insert(start, definition(start, target, place));
        }
    }
    definitions.sort_by(|a, b| (a.line, &a.target).cmp(&(b.line, &b.target)));
    out.links.extend(definitions);
    out.unused_definitions = unused.into_values().collect();
    out.undefined = undefined
        .borrow()
        .iter()
        .map(|(start, name)| Undefined {
            name: name.clone(),
            line: line_of(*start),
        })
        .collect();
    out
}

/// A link whose text begins with a bracket, as `[[1]](notes.md)`.
struct Bracketed {
    end: usize,
    target: String,
    /// The name in `[[1]][name]`, if it is written so.
    label: Option<String>,
}

/// Links that begin with `[[` and are read as links when `[[Name]]` has no
/// meaning of its own, by the place where they begin.
fn bracketed_links(body: &str, options: Options) -> BTreeMap<usize, Bracketed> {
    if !body.contains("]](") && !body.contains("]][") {
        return BTreeMap::new();
    }
    let mut found = BTreeMap::new();
    let plain = Parser::new_ext(body, options.difference(Options::ENABLE_WIKILINKS));
    for (event, range) in plain.into_offset_iter() {
        let Event::Start(
            Tag::Link {
                link_type,
                dest_url,
                id,
                ..
            }
            | Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            },
        ) = event
        else {
            continue;
        };
        let label = match link_type {
            LinkType::Inline => None,
            LinkType::Reference => Some(id.to_string()),
            _ => continue,
        };
        found.insert(
            range.start,
            Bracketed {
                end: range.end,
                target: dest_url.to_string(),
                label,
            },
        );
    }
    found
}

/// Whether `[text][name]` stands there as a link. `row[0][1]` and `[a][b][c]`
/// are text, and `[^name]` is a footnote.
fn is_written_as_link(body: &str, link: &BrokenLink) -> bool {
    let before = body[..link.span.start].chars().next_back();
    let glued = before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ']' | ')'));
    let followed = body[link.span.end..].starts_with(['[', '(']);
    let empty = body[link.span.clone()].starts_with("[]");
    !glued && !followed && !empty && !link.reference.starts_with('^')
}

/// The address of `(address)` that follows `at` after at least one blank. A
/// word in brackets without a dot or slash is text.
fn address_after_blank(body: &str, at: usize) -> Option<String> {
    let rest = &body[at..];
    let blanks = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    let start = at + blanks + 1;
    if blanks == 0 || !rest[blanks..].starts_with('(') {
        return None;
    }
    let found = address_at(body, start)?;
    let address = &body[found.address];
    let closed = body[found.whole.end..].starts_with(')');
    (closed && address.contains(['.', '/'])).then(|| address.to_string())
}

/// A heading whose end was not reached yet.
struct OpenHeading {
    level: HeadingLevel,
    text: String,
    /// Where the last inline code in `text` ends. A name in code is no name.
    code_end: usize,
}

/// A link or picture whose end was not reached yet.
struct OpenLink {
    /// Its number in `links`, if its address follows its text.
    inline: Option<usize>,
    /// Where the part of its text that was read so far ends.
    text_end: usize,
    /// `(link index, table row)` to record in `link_table_rows` once visible
    /// label content appears inside this clickable Markdown link.
    nav_link: Option<(usize, usize)>,
    /// `(reference label, table row)` to record as a clickable reference link
    /// once visible label content appears.
    nav_ref: Option<(String, usize)>,
    /// Whether non-empty content appeared inside this link.
    has_label: bool,
    /// Whether any HTML element carrying `hidden` appeared inside this link.
    has_hidden: bool,
}

struct OpenHtmlLink {
    index: usize,
    table_row: usize,
    has_label: bool,
    has_hidden: bool,
}

fn is_closing_a(html: &str) -> bool {
    let s = html.trim();
    s.strip_prefix("</")
        .and_then(|rest| rest.strip_suffix('>'))
        .is_some_and(|name| name.trim().eq_ignore_ascii_case("a"))
}

/// Whether `event` begins or ends a block that only holds other blocks. A
/// definition inside one lies in its range without being read as text.
fn is_container(event: &Event) -> bool {
    matches!(
        event,
        Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::Item | Tag::FootnoteDefinition(_))
            | Event::End(
                TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item | TagEnd::FootnoteDefinition
            )
    )
}

/// Splits a heading that ends in `{#name}`, also `{#name .class}`, into its
/// text and the name. The braces may not begin before `code_end`.
fn heading_name(text: &str, code_end: usize) -> Option<(&str, &str)> {
    let open = text.rfind("{#").filter(|&open| open >= code_end)?;
    let inner = text[open + 2..].trim_end().strip_suffix('}')?;
    let name = inner.split_whitespace().next()?;
    let allowed = !inner.starts_with(char::is_whitespace) && !inner.contains(['{', '}']);
    allowed.then(|| (text[..open].trim(), name))
}

/// Skips blanks and at most one line end, with the `>` of a quoted block that
/// the next line begins with.
fn skip_gap(body: &str, mut at: usize) -> usize {
    let bytes = body.as_bytes();
    let skip = |at: usize, set: &[u8]| {
        at + bytes[at..]
            .iter()
            .take_while(|byte| set.contains(byte))
            .count()
    };
    at = skip(at, b" \t\x0b\x0c");
    let line_end = if bytes[at..].starts_with(b"\r\n") {
        2
    } else {
        usize::from(matches!(bytes.get(at), Some(b'\n' | b'\r')))
    };
    if line_end > 0 {
        at = skip(at + line_end, b" \t\x0b\x0c>");
    }
    at
}

/// An address as written.
struct Written {
    /// With its angle brackets, if it has any.
    whole: Range<usize>,
    /// Without them.
    address: Range<usize>,
}

/// Reads the address that begins at `start`: `<..>` on one line, or else all
/// up to a blank or to a `)` that no `(` of the address opened.
fn address_at(body: &str, start: usize) -> Option<Written> {
    let bytes = body.as_bytes();
    let pointed = bytes.get(start) == Some(&b'<');
    let mut at = start + usize::from(pointed);
    let mut open = 0_usize;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' if bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation) => at += 1,
            b'>' if pointed => {
                return Some(Written {
                    whole: start..at + 1,
                    address: start + 1..at,
                });
            }
            b'\n' | b'\r' if pointed => return None,
            0..=0x20 if !pointed => break,
            b'(' => open += 1,
            b')' if !pointed && open == 0 => break,
            b')' => open = open.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
    (!pointed).then_some(Written {
        whole: start..at,
        address: start..at,
    })
}

/// The address of `[text](address "title")`. `rest` begins where the text ends
/// or a few blanks earlier, and ends with the link.
fn inline_address(body: &str, rest: Range<usize>) -> Option<Range<usize>> {
    let open = rest.start + body.get(rest)?.find("](")? + 2;
    address_at(body, skip_gap(body, open)).map(|found| found.address)
}

/// The address of the definition `[label]: address` that begins at `start`.
fn definition_address(body: &str, start: usize) -> Option<Written> {
    let bytes = body.as_bytes();
    let mut at = start + 1;
    loop {
        match bytes.get(at)? {
            b'\\' => at += 2,
            b'[' => return None,
            b']' => break,
            _ => at += 1,
        }
    }
    if bytes.get(at + 1) != Some(&b':') {
        return None;
    }
    let found = address_at(body, skip_gap(body, at + 2))?;
    (!found.whole.is_empty()).then_some(found)
}

/// The address of `[[address]]` or `[[address|label]]` in `inside`, where the
/// parser read `target`. The `\` of a bar in a table is not part of it.
fn wiki_address(body: &str, inside: Range<usize>, target: &str) -> Option<Range<usize>> {
    let text = body.get(inside.clone())?;
    let lead = inside.start + (text.len() - text.trim_start().len());
    let mut start = inside.start + text.find(target)?;
    let mut end = start + target.len();
    // The parser reads a written `\\` as one backslash, so an address it read
    // as starting with a backslash begins with the backslashes before it. A
    // single escape such as `\!` stays out, and so do blanks the parser kept.
    // `[[\\]]` alone still reads as one backslash.
    if target.starts_with('\\')
        && lead < start
        && body.as_bytes()[lead..start].iter().all(|b| *b == b'\\')
    {
        start = lead;
    }
    if target.ends_with('\\') && body.as_bytes().get(end) == Some(&b'|') {
        end -= 1;
    }
    Some(without_blanks(body, start..end))
}

fn without_blanks(body: &str, place: Range<usize>) -> Range<usize> {
    let text = &body[place.clone()];
    let start = place.start + (text.len() - text.trim_start().len());
    start..start + text.trim().len()
}

/// `place` without blanks around it, if the parser read `target` there.
fn confirmed(body: &str, place: Range<usize>, target: &str) -> Option<Range<usize>> {
    let place = without_blanks(body, place);
    let written = &body[place.clone()];
    let same = written == target.trim()
        || decoded(written).trim() == target.trim()
        || decoded(&format!("<{written}>")).trim() == target.trim();
    // In a table, `\\|` stands for `\|`, which no text outside one does.
    (same || written.contains("\\|")).then_some(place)
}

/// What the parser reads in an address, given with its angle brackets if it
/// has any: `\(` stands for `(`, and `&amp;` for `&`.
fn decoded(address: &str) -> String {
    let definition = format!("[x]: {address}\n");
    Parser::new(&definition)
        .reference_definitions()
        .get("x")
        .map_or_else(|| address.to_string(), |def| def.dest.to_string())
}

/// Where a line begins with `[label]:`, after the marks of quotes and lists.
fn lines_like_definitions(body: &str) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    let mut line_start = 0;
    for line in body.split_inclusive('\n') {
        let text = without_marks(line);
        if text.starts_with('[') && !text.starts_with("[^") && line.contains("]:") {
            found.insert(line_start + line.len() - text.len());
        }
        line_start += line.len();
    }
    found
}

/// The line behind its blanks, `>` and list marks.
fn without_marks(line: &str) -> &str {
    let mut rest = line;
    loop {
        rest = rest.trim_start_matches([' ', '\t', '>']);
        let number = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let behind = if number.len() < rest.len() {
            number.strip_prefix(['.', ')'])
        } else {
            rest.strip_prefix(['-', '*', '+'])
        };
        match behind {
            Some(behind) if behind.starts_with([' ', '\t']) => rest = behind,
            _ => return rest,
        }
    }
}

/// HTML as the parser gives it, in pieces: without the marks of the quote or
/// list that holds it.
#[derive(Default)]
struct Html {
    text: String,
    /// Where each piece begins in `text`, and its place in the body.
    pieces: Vec<(usize, Range<usize>)>,
}

impl Html {
    fn push(&mut self, text: &str, range: Range<usize>) {
        self.pieces.push((self.text.len(), range));
        self.text.push_str(text);
    }

    /// The place in the body of the byte `at` of the text.
    fn place_of(&self, body: &str, at: usize) -> usize {
        let index = self.pieces.partition_point(|(start, _)| *start <= at) - 1;
        let (start, range) = &self.pieces[index];
        let end = self
            .pieces
            .get(index + 1)
            .map_or(self.text.len(), |(next, _)| *next);
        if end - start == range.len() {
            return range.start + (at - start);
        }
        // The parser left bytes out, such as the `>` of a quoted line.
        let bytes = body.as_bytes();
        let mut place = range.start;
        for (index, byte) in self.text.as_bytes()[*start..=at].iter().enumerate() {
            place += usize::from(index > 0);
            while place + 1 < range.end && bytes[place] != *byte {
                place += 1;
            }
        }
        place
    }

    /// Adds the links and names of all tags to `out`.
    fn read(
        &self,
        body: &str,
        out: &mut Body,
        line_of: impl Fn(usize) -> usize,
        in_file: impl Fn(Range<usize>) -> Range<usize>,
        in_table_row: Option<usize>,
        allow_navigable: bool,
    ) -> Option<OpenHtmlLink> {
        let mut opened_a = None;
        for tag in tags(&self.text) {
            for (key, value) in tag.attributes {
                let written = &self.text[value.clone()];
                let is_name = key == "id" || (key == "name" && tag.name == "a");
                if is_name && !written.trim().is_empty() {
                    out.names
                        .insert(composed(&without_entities(written.trim())));
                }
                if key == "href" || key == "src" {
                    let value = without_blanks(&self.text, value);
                    let place = if value.is_empty() {
                        None
                    } else {
                        let last = self.place_of(body, value.end - 1);
                        Some(self.place_of(body, value.start)..last + 1)
                    };
                    let target = without_entities(&self.text[value.clone()]);
                    let picture = key == "src" && tag.name == "img";
                    let link_idx = out.html_links.len();
                    out.html_links.push(Link {
                        kind: LinkKind::Markdown,
                        target,
                        line: line_of(self.place_of(body, tag.start)),
                        form: Form::Html,
                        picture,
                        place: place
                            .filter(|p| body.get(p.clone()) == Some(&self.text[value]))
                            .map(&in_file),
                        after_blank: None,
                        table_rows: in_table_row.into_iter().collect(),
                        link_table_rows: Vec::new(),
                        has_non_table_use: in_table_row.is_none(),
                    });
                    if let Some(row) = in_table_row.filter(|_| {
                        allow_navigable
                            && key == "href"
                            && tag.name == "a"
                            && !tag.self_closing
                            && !tag.hidden
                    }) {
                        opened_a = Some(OpenHtmlLink {
                            index: link_idx,
                            table_row: row,
                            has_label: false,
                            has_hidden: false,
                        });
                    }
                }
            }
        }
        opened_a
    }
}

/// One opening HTML tag.
struct HtmlTag {
    /// In small letters.
    name: String,
    /// Where its `<` stands.
    start: usize,
    /// Whether the tag ends with `/>`.
    self_closing: bool,
    /// Whether the tag carries the HTML `hidden` attribute.
    hidden: bool,
    /// Each name in small letters, and the place of its value without quotes.
    attributes: Vec<(String, Range<usize>)>,
}

/// The opening tags of `html`. A comment holds none, and neither does the
/// inside of a tag whose content is plain text for a browser.
fn tags(html: &str) -> Vec<HtmlTag> {
    const PLAIN_INSIDE: [&str; 4] = ["script", "style", "textarea", "title"];
    let small_letters = html.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(next) = html[at..].find('<') {
        let start = at + next;
        let rest = &html[start..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            match comment.find("-->") {
                Some(end) => at = start + 4 + end + 3,
                None => break,
            }
        } else if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            let Some((tag, end)) = tag_at(html, start) else {
                break; // The tag never ends, so nothing behind it is one.
            };
            at = end;
            if PLAIN_INSIDE.contains(&tag.name.as_str()) {
                let inside = &small_letters[at..];
                at += inside
                    .find(&format!("</{}", tag.name))
                    .unwrap_or(inside.len());
            }
            found.push(tag);
        } else {
            at = start + 1;
        }
    }
    found
}

/// Reads the tag that begins at `start`, and where it ends. `None` if its `>`
/// is missing.
fn tag_at(html: &str, start: usize) -> Option<(HtmlTag, usize)> {
    let bytes = html.as_bytes();
    let until = |from: usize, stop: &dyn Fn(u8) -> bool| {
        let length = bytes[from..].iter().take_while(|b| !stop(**b)).count();
        from + length
    };
    let blank = |b: u8| b.is_ascii_whitespace();
    let mut at = until(start + 1, &|b| blank(b) || b == b'/' || b == b'>');
    let mut tag = HtmlTag {
        name: html[start + 1..at].to_ascii_lowercase(),
        start,
        self_closing: false,
        hidden: false,
        attributes: Vec::new(),
    };
    loop {
        let before_skip = at;
        at = until(at, &|b| !blank(b) && b != b'/');
        if *bytes.get(at)? == b'>' {
            tag.self_closing = html[before_skip..at].contains('/');
            return Some((tag, at + 1));
        }
        // A `=` at the front belongs to the name, as in a browser.
        let key_end = until(at + 1, &|b| blank(b) || b == b'/' || b == b'>' || b == b'=');
        let key = html.get(at..key_end)?.to_ascii_lowercase();
        if key == "hidden" {
            tag.hidden = true;
        }
        at = until(key_end, &|b| !blank(b));
        if bytes.get(at) != Some(&b'=') {
            continue;
        }
        at = until(at + 1, &|b| !blank(b));
        let value = match *bytes.get(at)? {
            quote @ (b'"' | b'\'') => {
                let end = until(at + 1, &|b| b == quote);
                bytes.get(end)?;
                let value = at + 1..end;
                at = end + 1;
                value
            }
            _ => {
                let end = until(at, &|b| blank(b) || b == b'>');
                let value = at..end;
                at = end;
                value
            }
        };
        // The first of two equal names counts.
        if !tag.attributes.iter().any(|(known, _)| *known == key) {
            tag.attributes.push((key, value));
        }
    }
}

/// Replaces entities such as `&amp;`. A `&` that begins none stays.
fn without_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest[1..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '#')
            .map(|end| end + 1)
            .filter(|&end| rest[end..].starts_with(';'));
        let length = end.map_or(1, |end| end + 1);
        if length == 1 {
            out.push('&');
        } else {
            out.push_str(&decoded(&format!("<{}>", &rest[..length])));
        }
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
}

/// GitHub's heading slug: lower case, keep letters, digits, `_` and `-`,
/// turn spaces into `-`, drop everything else.
pub fn slugify(text: &str) -> String {
    slugify_with(text, '-')
}

/// [`slugify`] for a site that turns spaces into `space`.
pub(crate) fn slugify_with(text: &str, space: char) -> String {
    composed(text.trim())
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some(space),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

/// Joins a letter and the accent behind it into one character. A Mac may store
/// `ü` as `u` and two dots, and both forms are the same text. Only common
/// Latin letters with one accent are joined; others stay as they are.
pub(crate) fn composed(text: &str) -> String {
    // Each accent, then pairs of a letter without and with it.
    const ACCENTS: [(char, &str); 12] = [
        ('\u{300}', "aàeèiìoòuùnǹAÀEÈIÌOÒUÙNǸ"),
        (
            '\u{301}',
            "aáeéiíoóuúyýcćnńsśzźlĺrŕAÁEÉIÍOÓUÚYÝCĆNŃSŚZŹLĹRŔ",
        ),
        (
            '\u{302}',
            "aâeêiîoôuûcĉgĝhĥjĵsŝwŵyŷAÂEÊIÎOÔUÛCĈGĜHĤJĴSŜWŴYŶ",
        ),
        ('\u{303}', "aãnñoõiĩuũAÃNÑOÕIĨUŨ"),
        ('\u{304}', "aāeēiīoōuūAĀEĒIĪOŌUŪ"),
        ('\u{306}', "aăeĕgğiĭoŏuŭAĂEĔGĞIĬOŎUŬ"),
        ('\u{307}', "cċeėgġzżCĊEĖGĠIİZŻ"),
        ('\u{308}', "aäeëiïoöuüyÿAÄEËIÏOÖUÜYŸ"),
        ('\u{30a}', "aåuůAÅUŮ"),
        ('\u{30b}', "oőuűOŐUŰ"),
        ('\u{30c}', "cčdďeěnňrřsštťzžCČDĎEĚNŇRŘSŠTŤZŽ"),
        ('\u{327}', "cçsştţCÇSŞTŢ"),
    ];
    if text.is_ascii() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let joined = ACCENTS
            .iter()
            .find(|(accent, _)| *accent == c)
            .and_then(|(_, pairs)| {
                let letter = out.chars().next_back()?;
                let mut pairs = pairs.chars();
                while let (Some(plain), Some(accented)) = (pairs.next(), pairs.next()) {
                    if plain == letter {
                        return Some(accented);
                    }
                }
                None
            });
        if joined.is_some() {
            out.pop();
        }
        out.push(joined.unwrap_or(c));
    }
    out
}

/// Numbers repeated slugs the way GitHub does (`x`, `x-1`, `x-2`).
#[derive(Default)]
struct Slugger {
    occurrences: BTreeMap<String, usize>,
}

impl Slugger {
    fn slug(&mut self, text: &str) -> String {
        let original = slugify(text);
        let mut slug = original.clone();
        while self.occurrences.contains_key(&slug) {
            let count = self.occurrences.entry(original.clone()).or_insert(0);
            *count += 1;
            slug = format!("{original}-{count}");
        }
        self.occurrences.insert(slug.clone(), 0);
        slug
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(body: &Body) -> Vec<(&str, usize, LinkKind)> {
        body.links
            .iter()
            .map(|l| (l.target.as_str(), l.line, l.kind))
            .collect()
    }

    #[test]
    fn finds_inline_reference_image_and_wiki_links_outside_code() {
        let text = "\
# Title

See [a](a.md), ![img](img/x.png) and [[Note]] and [[Other|label]].
Use [ref][r] twice: [again][r].

```
[not](in-fence.md) [[not-wiki]]
```

    [not](indented.md)

Inline `[not](code.md)` here.

[r]: docs/ref.md
";
        let body = parse(text, 5);
        assert_eq!(
            targets(&body),
            vec![
                ("a.md", 7, LinkKind::Markdown),
                ("img/x.png", 7, LinkKind::Markdown),
                ("Note", 7, LinkKind::Wiki),
                ("Other", 7, LinkKind::Wiki),
                ("docs/ref.md", 18, LinkKind::Markdown),
            ]
        );
    }

    #[test]
    fn only_used_reference_definitions_are_links() {
        let text = "\
[Full text][One  Label], [again][ONE label], [two][], [three], ![pic][four].

`[code][unused]` [^note]

[one label]: one.md
[TWO]: two.md
[three]: three.md
[four]: four.png
[unused]: unused.md
[two]: second-definition.md

[^note]: A footnote.
";
        let body = parse(text, 1);
        assert_eq!(
            targets(&body),
            vec![
                ("one.md", 5, LinkKind::Markdown),
                ("two.md", 6, LinkKind::Markdown),
                ("three.md", 7, LinkKind::Markdown),
                ("four.png", 8, LinkKind::Markdown),
            ]
        );
    }

    /// All links of a body, in the order of their places.
    fn every_link(body: &Body) -> Vec<Link> {
        let mut all = [&body.links, &body.html_links, &body.unused_definitions]
            .into_iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        all.sort_by_key(|link| link.place.as_ref().map(|place| place.start));
        all
    }

    /// Checks that `text` holds exactly the addresses `expected`, as written,
    /// and that a new address at the place of one changes this link only.
    fn assert_places(text: &str, expected: &[(&str, Form)]) {
        let links = every_link(&parse(text, 1));
        let found: Vec<(&str, Form)> = links
            .iter()
            .map(|l| {
                let place = l.place.clone().expect("a place for each link");
                (&text[place], l.form)
            })
            .collect();
        assert_eq!(found, expected, "{text}");
        for (index, link) in links.iter().enumerate() {
            let mut changed = text.to_string();
            changed.replace_range(link.place.clone().expect("a place"), "moved:to/new.md");
            let targets: Vec<String> = every_link(&parse(&changed, 1))
                .into_iter()
                .map(|l| l.target)
                .collect();
            let wanted: Vec<String> = links
                .iter()
                .enumerate()
                .map(|(i, l)| match i == index {
                    // Blanks inside angle brackets stay beside the new address.
                    true => l.target.replace(l.target.trim(), "moved:to/new.md"),
                    false => l.target.clone(),
                })
                .collect();
            assert_eq!(targets, wanted, "{changed}");
        }
    }

    #[test]
    fn every_address_in_many_small_texts_has_a_place() {
        const PARTS: [&str; 18] = [
            "[",
            "]",
            "![",
            "](",
            ")",
            "[[",
            "]]",
            "|",
            "\\",
            "`",
            "<",
            ">",
            "\n> ",
            "[a]: ",
            "a.md",
            " ",
            "<a href='",
            "ü",
        ];
        let count = PARTS.len();
        for number in 0..count.pow(4) {
            let mut text = String::from("> ");
            let mut rest = number;
            for _ in 0..4 {
                text.push_str(PARTS[rest % count]);
                rest /= count;
            }
            // An ending that closes what the parts have opened.
            text.push_str("b.md)]]'>\n\n[a]: c.md\n");
            for link in every_link(&parse(&text, 1)) {
                // An HTML address over two quoted lines has the `>` of the
                // second line inside, so no place holds the address alone.
                let none = link.target.trim().is_empty()
                    || (link.form == Form::Html && link.target.contains('\n'));
                assert!(link.place.is_some() || none, "{text:?}: {link:?}");
            }
        }
    }

    #[test]
    fn move_2_place_of_every_kind_of_link() {
        use Form::{Definition, Html, Plain, Wiki};
        assert_places(
            "\
See [the insurance](car.md), [a heading](car.md#costs) and ![photo](img/car.png).
Also [the insurance][c], [[car]], [[car#Costs|the costs]] and ![[car.png]].
Web: <https://example.org/a>.

<a href=\"car.md\">car</a> and <img alt='x' src='img/car.png'>

[c]: car.md
",
            &[
                ("car.md", Plain),
                ("car.md#costs", Plain),
                ("img/car.png", Plain),
                ("car", Wiki),
                ("car#Costs", Wiki),
                ("car.png", Wiki),
                ("https://example.org/a", Plain),
                ("car.md", Html),
                ("img/car.png", Html),
                ("car.md", Definition),
            ],
        );
    }

    #[test]
    fn move_2_place_in_links_over_two_lines() {
        use Form::{Definition, Plain};
        assert_places(
            "A [text over\ntwo lines](a.md), [b](\nb.md), [c](\r\n  c.md\r\n  \"title\").\n",
            &[("a.md", Plain), ("b.md", Plain), ("c.md", Plain)],
        );
        assert_places(
            "> A [text over\n> two lines](a.md), [b](\n> b.md) and [c].\n>\n> [c]:\n> c.md\n",
            &[("a.md", Plain), ("b.md", Plain), ("c.md", Definition)],
        );
        assert_places(
            "- item [c]\n\n  [c]:\n    c.md\n    'title'\n",
            &[("c.md", Definition)],
        );
    }

    #[test]
    fn move_2_place_behind_brackets_in_the_link_text() {
        use Form::Plain;
        assert_places(
            "[a [b] c](a.md) [](b.md) [x\\](y](c.md) [`](`](d.md) [e ](e.md) [*f*](f.md)\n",
            &[
                ("a.md", Plain),
                ("b.md", Plain),
                ("c.md", Plain),
                ("d.md", Plain),
                ("e.md", Plain),
                ("f.md", Plain),
            ],
        );
    }

    #[test]
    fn move_2_place_of_a_picture_that_is_a_link() {
        use Form::{Definition, Html, Plain};
        assert_places(
            "[![scan](scan.png)](scan.pdf) [![scan][s]](b.pdf) [![scan](c.png)][p]\n\n\
             [s]: s.png\n[p]: p.pdf\n",
            &[
                ("scan.png", Plain),
                ("scan.pdf", Plain),
                ("b.pdf", Plain),
                ("c.png", Plain),
                ("s.png", Definition),
                ("p.pdf", Definition),
            ],
        );
        assert_places(
            "<a href=\"scan.pdf\"><img src=\"scan.png\"></a>\n",
            &[("scan.pdf", Html), ("scan.png", Html)],
        );
        let body = parse("[![a](a.png)](a.pdf) ![b][b]\n\n[b]: b.png\n", 1);
        let pictures: Vec<(&str, bool)> = body
            .links
            .iter()
            .map(|l| (l.target.as_str(), l.picture))
            .collect();
        assert_eq!(
            pictures,
            [("a.pdf", false), ("a.png", true), ("b.png", true)]
        );
    }

    #[test]
    fn move_14_place_with_blanks_title_and_angle_brackets() {
        use Form::{Definition, Plain};
        assert_places(
            "\
[a](  a.md  (p)) [b](  b.md) [c](c.md \"The ](x.md) car\") [d](<a b.md>) [e](< e.md > 't')
[f](f_(1).md) [g](g\\).md) [h](h&amp;i.md) [i](%20i.md#x?y) [j][j] [k][k]

[j]:   j.md   \"The car\"
  [k]: <k l.md> (The car)
",
            &[
                ("a.md", Plain),
                ("b.md", Plain),
                ("c.md", Plain),
                ("a b.md", Plain),
                ("e.md", Plain),
                ("f_(1).md", Plain),
                ("g\\).md", Plain),
                ("h&amp;i.md", Plain),
                ("%20i.md#x?y", Plain),
                ("j.md", Definition),
                ("k l.md", Definition),
            ],
        );
    }

    #[test]
    fn move_14_place_in_definitions_that_nobody_uses() {
        let text = "\
[used]

[used]: first.md
[used]: <second one.md> \"title\"
[never]: never\\_.md
> - [Used]: third.md

Plain [text]: not-one.md

[^1]: note.md

```
[code]: code.md
```

<div>
[html]: html.md
</div>
";
        let body = parse(text, 1);
        let unused: Vec<(&str, &str, usize)> = body
            .unused_definitions
            .iter()
            .map(|l| {
                let place = l.place.clone().expect("a place");
                (l.target.as_str(), &text[place], l.line)
            })
            .collect();
        assert_eq!(
            unused,
            [
                ("second one.md", "second one.md", 4),
                ("never_.md", "never\\_.md", 5),
                ("third.md", "third.md", 6),
            ]
        );
        assert_eq!(
            targets(&body),
            vec![("first.md", 3, LinkKind::Markdown)],
            "an unused definition is no link that is checked"
        );
    }

    #[test]
    fn move_15_places_count_from_the_start_of_the_file() {
        // A byte order mark, a label block and line ends of Windows.
        let file = "\u{feff}---\r\ntitle: Grüße\r\n---\r\n\r\nÄ [ü](ü.md)\r\n\r\n<p>\r\n<a\r\n  href=\"a.md\">\r\n";
        let text = &file[3..];
        let crate::frontmatter::Split::Block {
            body_offset,
            body_line,
            ..
        } = crate::frontmatter::split(text)
        else {
            panic!("the file has a label block");
        };
        let body = parse_at(&text[body_offset..], body_line, body_offset + 3);
        let found: Vec<(&str, usize)> = every_link(&body)
            .into_iter()
            .map(|l| (&file[l.place.expect("a place")], l.line))
            .collect();
        assert_eq!(found, [("ü.md", 5), ("a.md", 8)]);
    }

    #[test]
    fn check_30_place_beside_a_bar_in_a_table() {
        let text = "| a |\n|---|\n| [[Setup\\|how to begin]] [x](a\\|b.md) |\n";
        let found: Vec<&str> = parse(text, 1)
            .links
            .iter()
            .map(|l| &text[l.place.clone().expect("a place")])
            .collect();
        assert_eq!(found, ["Setup", "a\\|b.md"]);
    }

    /// The written text at the place of each wikilink in `text`.
    fn wiki_places(text: &str) -> Vec<Option<&str>> {
        parse(text, 1)
            .links
            .iter()
            .filter(|l| l.kind == LinkKind::Wiki)
            .map(|l| l.place.clone().map(|place| &text[place]))
            .collect()
    }

    #[test]
    fn g37_wikilink_place_keeps_a_doubled_leading_backslash() {
        let share = "\\\\server\\share\\car.md";
        assert_eq!(
            wiki_places("[[\\\\server\\share\\car.md]]\n"),
            [Some(share)]
        );
        assert_eq!(
            wiki_places("[[\\\\server\\share\\car.md|the car]]\n"),
            [Some(share)]
        );
        assert_eq!(
            wiki_places("| a |\n|---|\n| [[\\\\server\\share\\car.md]] |\n"),
            [Some(share)]
        );
        // A single escape is read without its backslash, as the parser does.
        assert_eq!(wiki_places("[[\\!car]]\n"), [Some("!car")]);
        assert_eq!(wiki_places("[[car|car]]\n"), [Some("car")]);
        assert_eq!(
            wiki_places("| a |\n|---|\n| [[Über\\|wie es geht]] |\n"),
            [Some("Über")]
        );
    }

    #[test]
    fn wikilink_place_after_blanks_the_parser_kept() {
        assert_eq!(wiki_places("[[ car]]\n"), [Some("car")]);
        assert_eq!(wiki_places("[[\u{3000}car]]\n"), [Some("car")]);
        for place in wiki_places("[[   ]]\n").into_iter().flatten() {
            assert_eq!(place.trim(), "");
        }
    }

    #[test]
    fn check_33_place_behind_a_number_in_brackets() {
        use Form::{Definition, Plain, Wiki};
        assert_places(
            "[[1]](notes.md) ![[2]](<a b.png> \"t\") [[3]][source] [[Page]](two words)\n\n\
             [source]: source.md\n",
            &[
                ("notes.md", Plain),
                ("a b.png", Plain),
                ("Page", Wiki),
                ("source.md", Definition),
            ],
        );
    }

    #[test]
    fn check_35_uses_of_a_definition_that_does_not_exist() {
        let text = "\
[a][known] [b][gone] ![c][Gone too]
over two [lines
here][lost]

row[0][1] [x][y][z] [single] [collapsed][] [][empty] \\[no][no] [n][^1] `[code][code]`

[known]: a.md
[^1]: note
";
        let found: Vec<(String, usize)> = parse(text, 1)
            .undefined
            .into_iter()
            .map(|u| (u.name, u.line))
            .collect();
        let wanted = [("gone", 1), ("Gone too", 1), ("lost", 2)];
        assert_eq!(found, wanted.map(|(name, line)| (name.to_string(), line)));
    }

    #[test]
    fn check_27_an_accent_is_one_character_or_two() {
        assert_eq!(slugify("Gru\u{308}ße"), "grüße");
        assert_eq!(composed("Cafe\u{301} A\u{30a} x\u{308}"), "Café Å x\u{308}");
    }

    #[test]
    fn check_35_links_in_html_tags() {
        let text = "\
<div>
  <!-- <a href=\"comment.md\"> -->
  <A HREF = a.md title=\"<a href='no.md'>\">a</A> <img src='b&amp;c.png' data-src=\"no.png\"/>
</div>

> <p
> align=\"center\"><a class=x
> href=\"quoted.md\">q</a></p>

<script>
var x = \"<a href='script.md'>\";
</script>

Text <a href=\" d.md \">d</a> and `<a href=\"code.md\">` and \\<a href=\"text.md\">.

    <a href=\"indented.md\">
";
        let body = parse(text, 1);
        let found: Vec<(&str, &str, usize, bool)> = body
            .html_links
            .iter()
            .map(|l| {
                let place = l.place.clone().expect("a place");
                (l.target.as_str(), &text[place], l.line, l.picture)
            })
            .collect();
        assert_eq!(
            found,
            [
                ("a.md", "a.md", 3, false),
                ("b&c.png", "b&amp;c.png", 3, true),
                ("quoted.md", "quoted.md", 7, false),
                ("d.md", "d.md", 14, false),
            ]
        );
        assert!(body.links.is_empty());
    }

    #[test]
    fn check_26_names_in_the_text() {
        let text = "\
# Title {#top .wide}
## Set up {#setup}
## Use `{#code}`
## Escaped \\{#escaped}
## Set `x` {#after-code} ##

<a id=\"old\"></a> <a name=\"older\"></a> <span name=\"no\"></span>

<h2 id=\"html\">Heading</h2>

`<a id=\"code\">`

```
<a id=\"fence\">
## Fence {#fence-heading}
```
";
        let body = parse(text, 10);
        let names: Vec<&str> = body.names.iter().map(String::as_str).collect();
        assert_eq!(
            names,
            ["after-code", "html", "old", "older", "setup", "top"]
        );
        let headings: Vec<(u8, &str, usize)> = body
            .headings
            .iter()
            .map(|h| (h.level, h.text.as_str(), h.line))
            .collect();
        assert_eq!(
            headings,
            [
                (1, "Title", 10),
                (2, "Set up", 11),
                (2, "Use {#code}", 12),
                (2, "Escaped {#escaped}", 13),
                (2, "Set x", 14),
            ]
        );
        // GitHub shows the braces, so its own form of the heading stays valid.
        assert!(body.anchors.contains("set-up-setup"));
    }

    #[test]
    fn check_36_level_text_and_line_of_each_heading() {
        let body = parse("Title\n===\n\n#\n\nPart *two*\n---\n\n###### Last ##\n", 3);
        let headings: Vec<(u8, &str, usize)> = body
            .headings
            .iter()
            .map(|h| (h.level, h.text.as_str(), h.line))
            .collect();
        assert_eq!(
            headings,
            [
                (1, "Title", 3),
                (1, "", 6),
                (2, "Part two", 8),
                (6, "Last", 11),
            ]
        );
    }

    #[test]
    fn numbers_repeated_headings_like_github() {
        let body = parse(
            "# Setup\n## Setup\n### Setup\n## Setup-1 \n## API `v2` & more!\n",
            1,
        );
        let anchors: Vec<&str> = body.anchors.iter().map(String::as_str).collect();
        assert_eq!(
            anchors,
            vec!["api-v2--more", "setup", "setup-1", "setup-1-1", "setup-2"]
        );
    }

    #[test]
    fn slug_keeps_unicode_letters() {
        assert_eq!(slugify("Über Straße 2"), "über-straße-2");
        assert_eq!(slugify("C++ & Rust: a/b"), "c--rust-ab");
    }

    #[test]
    fn extracts_first_non_empty_h1_as_title() {
        let body = parse("## Sub\n\n# \n\n# First `Title`\n\n# Second Title\n", 1);
        assert_eq!(body.title.as_deref(), Some("First Title"));

        let no_h1 = parse("## Only H2\n\nSome text.\n", 1);
        assert_eq!(no_h1.title, None);
    }

    #[test]
    fn table_row_navigable_excludes_image_alt_links_and_empty_anchors() {
        let text = "\
| Case | Target |
|---|---|
| RealMd | [new](real-md.md) |
| Badge | [![alt](photo.png)](badge.md) |
| RealHtml | <a href=\"real-html.md\">new</a> |
| SpanHtml | <a href=\"span-html.md\"><span>new</span></a> |
| ImgAltInline | ![see [new](alt-inline.md)](photo.png) |
| ImgAltRef | ![see [new][r]](photo.png) |
| EmptyHtml | <a href=\"empty-html.md\"></a> |
| BlankHtml | <a href=\"blank-html.md\">   </a> |
| SelfClosingHtml | <a href=\"self-html.md\" /> |
| HiddenHtml | <a hidden href=\"hidden-html.md\">new</a> |
| HiddenValHtml | <a href=\"hidden-val-html.md\" hidden=\"hidden\">new</a> |
| HiddenChildHtml | <a href=\"hidden-child-html.md\"><span hidden>new</span></a> |
| HiddenChildMd | [<span hidden>new</span>](hidden-child-md.md) |
| HiddenImgChild | <a href=\"hidden-img-child.md\"><img hidden src=\"photo.png\"></a> |
| HiddenNestedHtml | <a href=\"hidden-nested-html.md\"><span hidden><span>a</span>b</span></a> |
| HiddenNestedMd | [<span hidden><span>a</span>b</span>](hidden-nested-md.md) |
| HiddenPlusVisible | <a href=\"hidden-plus-visible.md\"><span hidden>secret</span>new</a> |
| EmptyMd | [](empty-md.md) |

[r]: alt-ref.md
";
        let body = parse(text, 1);
        let nav_md: BTreeSet<&str> = body
            .links
            .iter()
            .filter(|l| !l.link_table_rows.is_empty())
            .map(|l| l.target.as_str())
            .collect();
        let nav_html: BTreeSet<&str> = body
            .html_links
            .iter()
            .filter(|l| !l.link_table_rows.is_empty())
            .map(|l| l.target.as_str())
            .collect();
        assert_eq!(nav_md, BTreeSet::from(["real-md.md", "badge.md"]));
        assert_eq!(nav_html, BTreeSet::from(["real-html.md", "span-html.md"]));
    }
}
