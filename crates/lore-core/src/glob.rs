//! Glob patterns matched against tree-relative paths that use `/`.
//!
//! A pattern matches the whole relative path. Supported syntax:
//!
//! - `*` any run of characters inside one path segment
//! - `?` one character inside one path segment
//! - `**` as a whole segment: zero or more segments
//! - `[abc]`, `[a-z]`, `[!a-z]` one character from (or not from) a class
//! - `{a,b}` alternatives, which may nest
//! - `\x` the character `x` literally
//!
//! A leading `/` is ignored, since every pattern is anchored at the root.

use std::fmt;

/// A compiled glob pattern.
#[derive(Clone, Debug)]
pub struct Glob {
    source: String,
    alternatives: Vec<Vec<Segment>>,
}

#[derive(Clone, Debug)]
enum Segment {
    AnyDepth,
    Tokens(Vec<Token>),
}

#[derive(Clone, Debug)]
enum Token {
    Literal(char),
    AnyOne,
    AnyRun,
    Class {
        negated: bool,
        items: Vec<(char, char)>,
    },
}

/// Why a pattern could not be compiled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobError {
    pub pattern: String,
    pub reason: &'static str,
}

impl fmt::Display for GlobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid glob `{}`: {}", self.pattern, self.reason)
    }
}

impl std::error::Error for GlobError {}

const MAX_ALTERNATIVES: usize = 256;

impl Glob {
    /// Compiles `pattern`.
    pub fn new(pattern: &str) -> Result<Glob, GlobError> {
        let error = |reason| GlobError {
            pattern: pattern.to_string(),
            reason,
        };
        if pattern.is_empty() {
            return Err(error("pattern is empty"));
        }
        let trimmed = pattern.strip_prefix('/').unwrap_or(pattern);
        let chars: Vec<char> = trimmed.chars().collect();
        let expanded = expand_braces(&chars).map_err(error)?;
        let mut alternatives = Vec::with_capacity(expanded.len());
        for alt in expanded {
            alternatives.push(compile(&alt).map_err(error)?);
        }
        Ok(Glob {
            source: pattern.to_string(),
            alternatives,
        })
    }

    /// The pattern as written.
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// True when the whole of `path` matches.
    pub fn is_match(&self, path: &str) -> bool {
        let parts: Vec<Vec<char>> = path.split('/').map(|s| s.chars().collect()).collect();
        self.alternatives
            .iter()
            .any(|segments| match_segments(segments, &parts))
    }
}

fn expand_braces(chars: &[char]) -> Result<Vec<Vec<char>>, &'static str> {
    // Find the first top-level `{` that is not escaped or inside a class.
    let mut i = 0;
    let mut in_class = false;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '{' if !in_class => {
                let (end, parts) = split_brace(chars, i)?;
                let mut out = Vec::new();
                for part in parts {
                    let mut candidate = chars[..i].to_vec();
                    candidate.extend_from_slice(&part);
                    candidate.extend_from_slice(&chars[end + 1..]);
                    for expanded in expand_braces(&candidate)? {
                        out.push(expanded);
                        if out.len() > MAX_ALTERNATIVES {
                            return Err("too many `{}` alternatives");
                        }
                    }
                }
                return Ok(out);
            }
            '}' if !in_class => return Err("unmatched `}`"),
            _ => {}
        }
        i += 1;
    }
    Ok(vec![chars.to_vec()])
}

/// Splits the brace group opening at `open`; returns its closing index and parts.
fn split_brace(chars: &[char], open: usize) -> Result<(usize, Vec<Vec<char>>), &'static str> {
    let mut depth = 0usize;
    let mut parts = Vec::new();
    let mut current = Vec::new();
    let mut i = open + 1;
    let mut in_class = false;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                current.push(c);
                if let Some(&next) = chars.get(i + 1) {
                    current.push(next);
                }
                i += 2;
                continue;
            }
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '{' if !in_class => depth += 1,
            '}' if !in_class && depth == 0 => {
                parts.push(current);
                return Ok((i, parts));
            }
            '}' if !in_class => depth -= 1,
            ',' if !in_class && depth == 0 => {
                parts.push(std::mem::take(&mut current));
                i += 1;
                continue;
            }
            _ => {}
        }
        current.push(c);
        i += 1;
    }
    Err("unclosed `{`")
}

fn compile(chars: &[char]) -> Result<Vec<Segment>, &'static str> {
    let mut segments = Vec::new();
    let mut raw: Vec<Vec<char>> = vec![Vec::new()];
    let mut i = 0;
    let mut in_class = false;
    while i < chars.len() {
        let c = chars[i];
        let last = raw.last_mut().expect("raw is never empty");
        match c {
            '\\' => {
                last.push(c);
                if let Some(&next) = chars.get(i + 1) {
                    last.push(next);
                    i += 1;
                } else {
                    return Err("trailing `\\`");
                }
            }
            '[' if !in_class => {
                in_class = true;
                last.push(c);
            }
            ']' if in_class => {
                in_class = false;
                last.push(c);
            }
            '/' if !in_class => raw.push(Vec::new()),
            '/' => return Err("`/` inside a `[...]` class"),
            _ => last.push(c),
        }
        i += 1;
    }
    if in_class {
        return Err("unclosed `[`");
    }
    for part in raw {
        if part.is_empty() {
            return Err("empty path segment");
        }
        if part == ['*', '*'] {
            segments.push(Segment::AnyDepth);
        } else {
            segments.push(Segment::Tokens(tokens(&part)?));
        }
    }
    Ok(segments)
}

fn tokens(chars: &[char]) -> Result<Vec<Token>, &'static str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                out.push(Token::Literal(chars[i + 1]));
                i += 2;
                continue;
            }
            '?' => out.push(Token::AnyOne),
            '*' => {
                if !matches!(out.last(), Some(Token::AnyRun)) {
                    out.push(Token::AnyRun);
                }
            }
            '[' => {
                let mut j = i + 1;
                let negated = matches!(chars.get(j), Some('!') | Some('^'));
                if negated {
                    j += 1;
                }
                let mut items = Vec::new();
                let mut first = true;
                loop {
                    let Some(&c) = chars.get(j) else {
                        return Err("unclosed `[`");
                    };
                    if c == ']' && !first {
                        break;
                    }
                    first = false;
                    let c = if c == '\\' {
                        j += 1;
                        *chars.get(j).ok_or("trailing `\\`")?
                    } else {
                        c
                    };
                    if chars.get(j + 1) == Some(&'-') && chars.get(j + 2).is_some_and(|&e| e != ']')
                    {
                        let end = chars[j + 2];
                        if end < c {
                            return Err("reversed `[a-z]` range");
                        }
                        items.push((c, end));
                        j += 3;
                    } else {
                        items.push((c, c));
                        j += 1;
                    }
                }
                out.push(Token::Class { negated, items });
                i = j + 1;
                continue;
            }
            c => out.push(Token::Literal(c)),
        }
        i += 1;
    }
    Ok(out)
}

fn match_segments(segments: &[Segment], parts: &[Vec<char>]) -> bool {
    match segments.split_first() {
        None => parts.is_empty(),
        Some((Segment::AnyDepth, rest)) => {
            (0..=parts.len()).any(|skip| match_segments(rest, &parts[skip..]))
        }
        Some((Segment::Tokens(tokens), rest)) => match parts.split_first() {
            Some((part, remaining)) => {
                match_tokens(tokens, part) && match_segments(rest, remaining)
            }
            None => false,
        },
    }
}

fn match_tokens(tokens: &[Token], text: &[char]) -> bool {
    match tokens.split_first() {
        None => text.is_empty(),
        Some((Token::AnyRun, rest)) => (0..=text.len()).any(|n| match_tokens(rest, &text[n..])),
        Some((token, rest)) => match text.split_first() {
            Some((&c, remaining)) => match_one(token, c) && match_tokens(rest, remaining),
            None => false,
        },
    }
}

fn match_one(token: &Token, c: char) -> bool {
    match token {
        Token::Literal(l) => *l == c,
        Token::AnyOne => true,
        Token::AnyRun => true,
        Token::Class { negated, items } => {
            let hit = items.iter().any(|&(lo, hi)| lo <= c && c <= hi);
            hit != *negated
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Glob;

    fn m(pattern: &str, path: &str) -> bool {
        Glob::new(pattern).unwrap().is_match(path)
    }

    #[test]
    fn star_stays_inside_a_segment() {
        assert!(m("*.md", "README.md"));
        assert!(!m("*.md", "docs/a.md"));
        assert!(m("docs/*.md", "docs/a.md"));
        assert!(!m("docs/*.md", "docs/x/a.md"));
    }

    #[test]
    fn double_star_spans_zero_or_more_segments() {
        assert!(m("**/*.md", "a.md"));
        assert!(m("**/*.md", "a/b/c.md"));
        assert!(m("docs/**", "docs/a/b.md"));
        assert!(m("docs/**/x.md", "docs/x.md"));
        assert!(!m("docs/**/x.md", "other/x.md"));
    }

    #[test]
    fn classes_braces_and_escapes() {
        assert!(m("[a-c].md", "b.md"));
        assert!(!m("[!a-c].md", "b.md"));
        assert!(m("**/*.{md,markdown}", "x/y.markdown"));
        assert!(m("{docs,notes/{a,b}}/*.md", "notes/b/z.md"));
        assert!(m("a\\*.md", "a*.md"));
        assert!(!m("a\\*.md", "ab.md"));
        assert!(m("/README.md", "README.md"));
        assert!(m("?.md", "x.md"));
        assert!(!m("?.md", "xy.md"));
    }

    #[test]
    fn rejects_broken_patterns() {
        for bad in ["", "[abc", "{a,b", "a}", "a//b", "x\\", "[z-a]"] {
            assert!(Glob::new(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
