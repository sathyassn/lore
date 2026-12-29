//! The style check: five plain rules for the title, the headings, empty
//! sections, the language of code blocks, and the sections that a type needs.
//!
//! Only what stands at the top level of the text is its structure. A heading
//! in a quoted block or a list belongs to what is quoted or listed.

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};

use crate::config::{Switch, TypeRule};
use crate::labels::{article_first, quoted};
use crate::layers::Layer;
use crate::markdown::{composed, Body, Heading, OPTIONS};
use crate::report::{Check, Finding, TreePath};

pub const BUILT: bool = true;

/// One document as the style check needs it.
pub(crate) struct Styled<'a> {
    pub path: &'a TreePath,
    /// The label `title`, if it holds one value.
    pub title: Option<&'a str>,
    /// The label `id`, if it holds one value.
    pub id: Option<&'a str>,
    /// The rule of its type, if the settings know the type.
    pub rule: Option<&'a TypeRule>,
    pub body: &'a Body,
    /// The text below the labels, from which `body` was read.
    pub text: &'a str,
    /// The line of the file on which `text` begins.
    pub first_line: usize,
    /// The layer below the settings file that switches the check on, if one
    /// does.
    pub switch_from: Option<&'a Layer>,
    /// The layer below that says which sections the type needs, if one does.
    pub sections_from: Option<&'a Layer>,
}

/// A heading at the top level, and whether something to read follows it
/// before the next one.
struct Section<'a> {
    heading: &'a Heading,
    has_text: bool,
}

/// Checks one document. `switch` says whether what is found is listed or
/// stops.
pub(crate) fn check_style(document: &Styled, switch: Switch, findings: &mut Vec<Finding>) {
    let new = match switch {
        Switch::Off => return,
        Switch::List => Finding::hint,
        Switch::Stop => Finding::new,
    };
    let (sections, without_language) = read(document);
    let mut report = |code, line: Option<usize>, message: String| {
        let from = match code {
            "missing-section" => document.sections_from,
            _ => document.switch_from,
        };
        let finding = new(Check::Style, code, document.path.clone()).say(message);
        let mut finding = finding.ruled_by(from);
        finding.line = line;
        findings.push(finding);
    };
    if let Some((line, message)) = title_fault(document, &sections) {
        report("title-not-first", Some(line), message);
    }
    let highest = sections.iter().filter(|s| s.heading.level == 1);
    for section in highest.skip(1) {
        let message = "another heading of level 1. Only the title has level 1.";
        report(
            "second-title",
            Some(section.heading.line),
            message.to_string(),
        );
    }
    for pair in sections.windows(2) {
        let (from, to) = (pair[0].heading.level, pair[1].heading.level);
        if to > from + 1 {
            let message = format!("the heading jumps from level {from} to level {to}");
            report("heading-jump", Some(pair[1].heading.line), message);
        }
    }
    for (i, section) in sections.iter().enumerate() {
        let next = sections.get(i + 1);
        let has_lower = next.is_some_and(|next| next.heading.level > section.heading.level);
        if !section.has_text && !has_lower {
            let message = format!(
                "nothing stands below the heading{}. Write the section, or remove the heading.",
                quoted(&section.heading.text)
            );
            report("empty-section", Some(section.heading.line), message);
        }
    }
    for line in without_language {
        let message = "the code block names no language. Write one behind the opening signs; \
                       text is one too.";
        report("code-without-language", Some(line), message.to_string());
    }
    if let Some(rule) = document.rule {
        for needed in &rule.sections {
            let wanted = plain(needed).to_lowercase();
            let mut names = sections.iter().map(|section| &section.heading.text);
            if !names.any(|name| plain(name).to_lowercase() == wanted) {
                let message = format!(
                    "{} {} needs the section {needed}.",
                    article_first(&rule.name),
                    rule.name
                );
                report("missing-section", None, message);
            }
        }
    }
}

/// The sections of the text, and the line of each fenced code block that names
/// no language.
fn read<'a>(document: &Styled<'a>) -> (Vec<Section<'a>>, Vec<usize>) {
    let text = document.text;
    let line_ends: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
    let line_of = |at: usize| line_ends.partition_point(|&end| end < at) + document.first_line;
    // The line of each heading at the top level, and whether text follows it.
    let mut found: Vec<(usize, bool)> = Vec::new();
    let mut without_language = Vec::new();
    let mut depth = 0_usize;
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        match event {
            Event::End(_) => depth -= 1,
            Event::Start(tag) => {
                if let Tag::CodeBlock(CodeBlockKind::Fenced(info)) = &tag {
                    if info.trim().is_empty() {
                        without_language.push(line_of(range.start));
                    }
                }
                if depth == 0 {
                    if let Tag::Heading { .. } = tag {
                        found.push((line_of(range.start), false));
                    } else if let Some((_, has_text)) = found.last_mut() {
                        let is_comment =
                            matches!(tag, Tag::HtmlBlock) && only_comments(&text[range]);
                        *has_text |= !is_comment;
                    }
                }
                depth += 1;
            }
            // A dividing line alone gives nothing to read.
            _ => {}
        }
    }
    // The headings of `body` include those in quoted blocks and lists.
    let headings = document.body.headings.iter();
    let sections = headings.filter_map(|heading| {
        let at = found.binary_search_by_key(&heading.line, |(line, _)| *line);
        at.ok().map(|at| Section {
            heading,
            has_text: found[at].1,
        })
    });
    (sections.collect(), without_language)
}

/// Whether `html` holds comments and nothing else. A reader sees none of it.
fn only_comments(html: &str) -> bool {
    let mut rest = html.trim();
    while let Some(comment) = rest.strip_prefix("<!--") {
        rest = comment
            .split_once("-->")
            .map_or("", |(_, behind)| behind.trim_start());
    }
    rest.is_empty()
}

/// Why the first heading is not the title, with its line. A text without a
/// heading, or a document without the label, gives nothing to compare. The
/// heading of a record may begin with its `id` and a colon, as in
/// `ADR-0001: The title`.
fn title_fault(document: &Styled, sections: &[Section]) -> Option<(usize, String)> {
    let title = document.title.map(str::trim);
    let title = title.filter(|title| !title.is_empty())?;
    let first = sections.first()?.heading;
    let shown = plain(&first.text);
    let id = document.id.map(plain).filter(|id| !id.is_empty());
    let behind_id = id
        .and_then(|id| shown.strip_prefix(&id)?.strip_prefix(':'))
        .unwrap_or(&shown);
    let is_same = [plain(title), plain(&without_formatting(title))]
        .iter()
        .any(|title| *title == shown || title == behind_id);
    let message = match (is_same, first.level) {
        (true, 1) => return None,
        (true, level) => format!("the title is a heading of level {level}. Write it with level 1."),
        (false, _) => format!(
            "the first heading is not the title{}. Give both the same words.",
            quoted(title)
        ),
    };
    Some((first.line, message))
}

/// The title as a heading shows it, so that `code` in the label is the same as
/// in the heading.
fn without_formatting(title: &str) -> String {
    let as_heading = crate::markdown::parse(&format!("# {title}\n"), 1);
    let first = as_heading.headings.into_iter().next();
    first.map(|heading| heading.text).unwrap_or_default()
}

/// The text to compare. Blanks do not count, because a heading over two lines
/// is read without the line break.
fn plain(text: &str) -> String {
    let mut text = composed(text);
    text.retain(|c| !c.is_whitespace());
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::markdown;
    use crate::report::{Level, Paths};

    const SETTINGS: &str = "\
types:
  note: {}
  decision: {sections: [Context, Über uns]}
";

    fn findings(doc_type: &str, title: Option<&str>, text: &str, switch: Switch) -> Vec<Finding> {
        let settings = Config::parse(SETTINGS).unwrap();
        let path = TreePath::from("a.md");
        let document = Styled {
            path: &path,
            title,
            id: Some("ADR-1"),
            rule: settings.type_rule(doc_type),
            body: &markdown::parse(text, 7),
            text,
            first_line: 7,
            switch_from: None,
            sections_from: None,
        };
        let mut found = Vec::new();
        check_style(&document, switch, &mut found);
        found
    }

    /// `line: message` of each finding, where line 7 is the first of `text`.
    fn found(doc_type: &str, title: Option<&str>, text: &str) -> Vec<String> {
        let found = findings(doc_type, title, text, Switch::List);
        let shown = found.iter().map(|finding| {
            assert_eq!(finding.check, Check::Style);
            assert_eq!(finding.level, Level::Hint);
            let message = finding.sentence(Paths::Revealed);
            match finding.line {
                Some(line) => format!("{line}: {message}"),
                None => message,
            }
        });
        shown.collect()
    }

    fn note(text: &str) -> Vec<String> {
        found("note", Some("Car"), text)
    }

    #[test]
    fn check_36_the_first_heading_is_the_title() {
        let other = "the first heading is not the title \"Car\". Give both the same words.";
        assert_eq!(note("\n# Bus\n\nText.\n"), [format!("8: {other}")]);
        // The title stands there, but not first.
        assert_eq!(
            note("## Bus\n\nText.\n\n# Car\n\nText.\n"),
            [format!("7: {other}")]
        );
        assert_eq!(
            note("## Car\n\nText.\n"),
            ["7: the title is a heading of level 2. Write it with level 1."]
        );
        for same in [
            "# Car\n\nText.\n",
            "Text before it.\n\n# Car #\n\nText.\n",
            "# **Car** {#auto}\n\nText.\n",
            "Car\n===\n\nText.\n",
            "> # Quoted\n\n# Car\n\nText.\n",
        ] {
            assert_eq!(note(same), [""; 0], "{same:?}");
        }
    }

    #[test]
    fn check_36_a_title_with_signs_of_markdown_is_the_same_in_both_forms() {
        for (title, heading) in [
            ("Run `lore check`", "Run `lore check`"),
            ("Run lore check", "Run `lore check`"),
            ("A * B [x]", "A \\* B \\[x\\]"),
            ("Über uns", "U\u{308}ber uns"),
            ("A  long title", "A long title"),
        ] {
            let text = format!("# {heading}\n\nText.\n");
            assert_eq!(found("note", Some(title), &text), [""; 0], "{title}");
        }
        let two_lines = "A long\ntitle\n===\n\nText.\n";
        assert_eq!(found("note", Some("A long title"), two_lines), [""; 0]);
        // Capitals are part of the title.
        assert_eq!(note("# car\n\nText.\n").len(), 1);
    }

    #[test]
    fn check_36_the_id_of_a_record_may_stand_before_its_title() {
        assert_eq!(note("# ADR-1: Car\n\nText.\n"), [""; 0]);
        for other in [
            "ADR-2: Car",
            "ADR-1: Bus",
            "ADR-1 Car",
            "ADR-1:",
            "Car: Car",
        ] {
            assert_eq!(note(&format!("# {other}\n\nText.\n")).len(), 1, "{other}");
        }
    }

    #[test]
    fn check_36_without_the_label_no_title_is_asked_for() {
        assert_eq!(found("note", None, "## Bus\n\nText.\n"), [""; 0]);
        assert_eq!(found("note", Some("  "), "# Bus\n\nText.\n"), [""; 0]);
    }

    #[test]
    fn check_36_a_second_heading_of_level_1_and_a_jump() {
        assert_eq!(
            note("# Car\n\nA.\n\n# Bus\n\nB.\n\n# Van\n\nC.\n"),
            [
                "11: another heading of level 1. Only the title has level 1.",
                "15: another heading of level 1. Only the title has level 1."
            ]
        );
        assert_eq!(
            note("# Car\n\n## A\n\n#### B\n\nText.\n"),
            ["11: the heading jumps from level 2 to level 4"]
        );
        // Going up may leave levels out.
        let up = "# Car\n\n## A\n\n### B\n\n#### C\n\nText.\n\n## D\n\nText.\n";
        assert_eq!(note(up), [""; 0]);
        let elsewhere = "# Car\n\n> # Bus\n>\n> #### Van\n\n- # Bus\n";
        assert_eq!(note(elsewhere), [""; 0]);
    }

    #[test]
    fn check_36_a_heading_with_nothing_below_it() {
        let empty = |line: usize, name: &str| {
            format!(
                "{line}: nothing stands below the heading \"{name}\". Write the section, or \
                 remove the heading."
            )
        };
        assert_eq!(
            note("# Car\n\n## A\n\n## B\n\nText.\n\n## C\n"),
            [empty(9, "A"), empty(15, "C")]
        );
        // Nobody reads a comment, a dividing line or an unused definition.
        let nothing = "# Car\n\n## A\n\n<!-- to do\n\n-->\n<!-- b -->\n\n---\n\n[x]: b.md\n";
        assert_eq!(note(nothing), [empty(9, "A")]);
        for below in [
            "### Lower\n\nText.",
            "- item",
            "> quoted",
            "![picture](a.png)",
            "| a |\n|---|\n| b |",
            "```sh\nlore check\n```",
            "    indented",
            "<div>\nText\n</div>",
            "<!-- a --> Text",
        ] {
            let text = format!("# Car\n\n## A\n\n{below}\n");
            assert_eq!(note(&text), [""; 0], "{below}");
        }
    }

    #[test]
    fn check_36_a_code_block_without_a_language() {
        let message = "the code block names no language. Write one behind the opening signs; \
                       text is one too.";
        assert_eq!(
            note("# Car\n\n```\na\n```\n\n- b\n\n  ~~~  \n  c\n  ~~~\n"),
            [format!("9: {message}"), format!("15: {message}")]
        );
        for named in [
            "```sh\na\n```",
            "~~~ text\na\n~~~",
            "    indented",
            "`a`",
            "````md\n```\na\n```\n````",
        ] {
            let text = format!("# Car\n\nText.\n\n{named}\n");
            assert_eq!(note(&text), [""; 0], "{named}");
        }
    }

    #[test]
    fn check_37_a_section_that_the_type_needs() {
        let decision = |text: &str| found("decision", Some("Car"), text);
        assert_eq!(
            decision("# Car\n\n## Context\n\nText.\n"),
            ["A decision needs the section Über uns."]
        );
        // Neither capitals nor the order matter, nor how an accent is stored.
        let all = "# Car\n\n## U\u{308}BER UNS\n\nText.\n\n### context\n\nText.\n";
        assert_eq!(decision(all), [""; 0]);
        // Longer words are another heading, and a quoted one is not of the text.
        let near = "# Car\n\n## Context of it\n\nText.\n\n> ## Über uns\n";
        assert_eq!(decision(near).len(), 2);
        assert_eq!(found("unknown", Some("Car"), "# Car\n\nText.\n"), [""; 0]);
    }

    #[test]
    fn a_text_without_headings_lacks_only_the_needed_sections() {
        for text in ["", "\n", "\n\n\n", "Only text.\n", "---\n", "<!-- a -->"] {
            assert_eq!(note(text), [""; 0], "{text:?}");
            assert_eq!(found("decision", Some("Car"), text).len(), 2, "{text:?}");
        }
    }

    #[test]
    fn headings_in_code_and_comments_are_no_headings() {
        let text = "# Car\n\n```md\n# Bus\n\n#### Van\n\n## Context\n```\n\n    # Bus\n\n\
                    <!--\n# Bus\n\n## Über uns\n-->\n";
        assert_eq!(note(text), [""; 0]);
        assert_eq!(found("decision", Some("Car"), text).len(), 2);
        // A block that is never closed takes the rest of the text.
        assert_eq!(note("# Car\n\n```md\n# Bus\n\n#### Van\n"), [""; 0]);
    }

    #[test]
    fn very_long_lines_are_read_and_shown_short() {
        let long = "word ".repeat(200_000);
        assert_eq!(note(&format!("# Car\n\n{long}\n")), [""; 0]);
        let same = format!("# {long}\n\nText.\n");
        assert_eq!(found("note", Some(&long), &same), [""; 0]);
        let shown = note(&format!("# {long}\n"));
        assert_eq!(shown.len(), 2);
        assert!(shown.iter().all(|line| line.len() < 200), "{shown:?}");
    }

    #[test]
    fn lines_that_end_as_on_windows_count_once() {
        assert_eq!(
            note("# Car\r\n\r\n## A\r\n\r\n#### B\r\n\r\nText.\r\n"),
            ["11: the heading jumps from level 2 to level 4"]
        );
    }

    #[test]
    fn the_switch_says_whether_it_stops() {
        let of = |switch| findings("note", Some("Car"), "# Bus\n\nText.\n", switch);
        assert_eq!(of(Switch::Off), []);
        assert_eq!(of(Switch::List)[0].level, Level::Hint);
        assert_eq!(of(Switch::Stop)[0].level, Level::Fault);
    }
}
