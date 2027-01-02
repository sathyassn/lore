//! How words are split, compared and ranked for a search.
//!
//! `ä` fits `a` and `ae`, likewise `ö` and `ü`, and `ß` fits `ss`. The fit
//! holds between two spellings of one word, so `Gebühr` fits `gebuhr` and
//! `gebuehr`, which do not fit each other. Capitals do not count. All sums
//! are whole numbers, so two computers rank alike.

use std::collections::BTreeSet;

/// A word as it stands in a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word<'a> {
    pub text: &'a str,
    /// Line of the word; the caller says which number the first line has.
    pub line: usize,
}

/// Cuts `text`, whose first line is line `first_line`, into words: runs of
/// letters and digits. Everything else parts two words, `-` and `_` too.
pub fn words(text: &str, first_line: usize) -> Words<'_> {
    Words {
        rest: text,
        line: first_line,
    }
}

/// Whether `c` continues a simple word.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || is_mark(c) || c == SOFT_HYPHEN
}

/// Whether `c` joins pieces of a compound token such as `4.3.0` or
/// `release-plz`.
fn is_compound_sep(c: char) -> bool {
    matches!(c, '-' | '.' | '_')
}

/// Cuts `text` into maximal compound tokens: runs of word characters joined by
/// single internal `-`, `.` or `_` separators.
fn compounds(text: &str, first_line: usize) -> Compounds<'_> {
    Compounds {
        rest: text,
        line: first_line,
    }
}

#[derive(Clone, Debug)]
struct Compounds<'a> {
    rest: &'a str,
    line: usize,
}

impl<'a> Iterator for Compounds<'a> {
    type Item = Word<'a>;

    fn next(&mut self) -> Option<Word<'a>> {
        let start = self.rest.find(char::is_alphanumeric)?;
        self.line += self.rest[..start].matches('\n').count();
        let from_start = &self.rest[start..];
        let mut end = 0;
        let mut chars = from_start.char_indices().peekable();
        while let Some((idx, c)) = chars.next() {
            if is_word_char(c) {
                end = idx + c.len_utf8();
            } else if is_compound_sep(c)
                && end == idx
                && chars.peek().is_some_and(|&(_, next)| is_word_char(next))
            {
                // Separator joins two word characters; keep scanning.
            } else {
                break;
            }
        }
        let (text, rest) = from_start.split_at(end);
        self.rest = rest;
        Some(Word {
            text,
            line: self.line,
        })
    }
}

/// The iterator of [`words`].
#[derive(Clone, Debug)]
pub struct Words<'a> {
    rest: &'a str,
    line: usize,
}

impl<'a> Iterator for Words<'a> {
    type Item = Word<'a>;

    fn next(&mut self) -> Option<Word<'a>> {
        let start = self.rest.find(char::is_alphanumeric)?;
        self.line += self.rest[..start].matches('\n').count();
        let from_start = &self.rest[start..];
        let end = from_start
            .find(|c: char| !c.is_alphanumeric() && !is_mark(c) && c != SOFT_HYPHEN)
            .unwrap_or(from_start.len());
        let (text, rest) = from_start.split_at(end);
        self.rest = rest;
        Some(Word {
            text,
            line: self.line,
        })
    }
}

/// Marks a place where a word may be broken; not part of the word.
const SOFT_HYPHEN: char = '\u{ad}';

/// A sign that is stored after its letter, such as the two dots of a split
/// `ü`.
fn is_mark(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

/// Writes the letters that count in a comparison into `out`: small, with
/// split letters joined and `ß` as `ss`.
fn fold(text: &str, out: &mut Vec<char>) {
    out.clear();
    for c in text.chars().filter(|&c| c != SOFT_HYPHEN) {
        if is_mark(c) {
            if let Some(joined) = out.last().and_then(|&letter| join(letter, c)) {
                out.pop();
                out.push(joined);
                continue;
            }
        }
        for small in c.to_lowercase() {
            match small {
                'ß' => out.extend(['s', 's']),
                // The Greek s at the end of a word; its capital is the same.
                'ς' => out.push('σ'),
                _ => out.push(small),
            }
        }
    }
}

/// The letters of `text` that count in a comparison.
fn letters(text: &str) -> Vec<char> {
    let mut out = Vec::new();
    fold(text, &mut out);
    out
}

/// The letters of the path or name of a file. Two names are one name on every
/// system if these are the same: capitals and split letters do not count, but
/// `ß` and `ss` are two names.
pub(crate) fn name_letters(name: &str) -> Vec<char> {
    let mut out = Vec::new();
    for (i, part) in name.split(['ß', 'ẞ']).enumerate() {
        if i > 0 {
            out.push('ß');
        }
        out.append(&mut letters(part));
    }
    out
}

/// Whether two texts are the same but for capitals and the spelling of
/// umlauts.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a == b || same_letters(&letters(a), &letters(b))
}

/// One pass over both texts. Where one has `ä` and the other `a`, the letters
/// `e` behind them tell whether the other wrote `ae`: it then has one more.
fn same_letters(mut a: &[char], mut b: &[char]) -> bool {
    let count_e = |letters: &[char]| letters.iter().take_while(|&&c| c == 'e').count();
    loop {
        let (Some((&x, a_rest)), Some((&y, b_rest))) = (a.split_first(), b.split_first()) else {
            return a.is_empty() && b.is_empty();
        };
        (a, b) = (a_rest, b_rest);
        if x == y {
            continue;
        }
        let (a_e, b_e) = (count_e(a), count_e(b));
        let (dotted, other) = if plain(x) == Some(y) {
            (a_e, b_e)
        } else if plain(y) == Some(x) {
            (b_e, a_e)
        } else {
            return false;
        };
        if other != dotted && other != dotted + 1 {
            return false;
        }
        (a, b) = (&a[a_e..], &b[b_e..]);
    }
}

/// The one letter for a small letter and the mark after it. Holds the split
/// letters of Western Europe; other split letters stay as they are.
fn join(letter: char, mark: char) -> Option<char> {
    let (letters, joined) = match mark {
        '\u{300}' => ("aeiou", "àèìòù"),
        '\u{301}' => ("aeiouy", "áéíóúý"),
        '\u{302}' => ("aeiou", "âêîôû"),
        '\u{303}' => ("ano", "ãñõ"),
        '\u{308}' => ("aeiouy", "äëïöüÿ"),
        '\u{30a}' => ("a", "å"),
        '\u{327}' => ("c", "ç"),
        _ => return None,
    };
    let at = letters.chars().position(|l| l == letter)?;
    joined.chars().nth(at)
}

/// The letter below the dots.
fn plain(letter: char) -> Option<char> {
    match letter {
        'ä' => Some('a'),
        'ö' => Some('o'),
        'ü' => Some('u'),
        _ => None,
    }
}

/// How a word of the question fits a word of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// It is a part of a longer word.
    Part,
    Whole,
}

/// The most letters that a word of the question may have. One number then has
/// a bit for each of them, so a search takes one step for each letter of the
/// text, whatever the word is.
pub const LONGEST_WORD: usize = 120;

/// A word of the question, ready to be searched for.
///
/// A search keeps a set of numbers: bit `n` is on when the first `n` letters
/// of the word fit the letters read last. Every letter read moves the set on.
#[derive(Clone, Debug)]
struct Pattern {
    /// What each letter that can move the set does, sorted by letter.
    steps: Vec<(char, Step)>,
    /// The bit that says that the whole word fits.
    end: u128,
}

/// What reading one letter does. Bit `n` stands for the letter `n` of the
/// word, counted from 0.
#[derive(Clone, Copy, Debug, Default)]
struct Step {
    /// The letters of the word that fit.
    one: u128,
    /// Those that fit together with the `e` after them: `ae` against `ä`.
    two: u128,
    /// Those with dots, read without: an `e` may still follow.
    before_e: u128,
}

/// How far a word fits, and where an `e` may still belong to an umlaut.
#[derive(Clone, Copy, Default)]
struct Reached {
    fits: u128,
    before_e: u128,
}

impl Reached {
    fn read(self, letter: char, step: Step) -> Reached {
        let e = if letter == 'e' { self.before_e } else { 0 };
        Reached {
            fits: ((self.fits & step.one) << 1) | ((self.fits & step.two) << 2) | e,
            before_e: (self.fits & step.before_e) << 1,
        }
    }
}

impl Pattern {
    /// `asked` has 1 to [`LONGEST_WORD`] letters.
    fn new(asked: &[char]) -> Pattern {
        let mut read: Vec<char> = Vec::new();
        for &a in asked {
            read.push(a);
            read.extend(plain(a));
            read.extend(['ä', 'ö', 'ü'].into_iter().filter(|&u| plain(u) == Some(a)));
        }
        read.sort_unstable();
        read.dedup();
        let step = |f: char| {
            let mut step = Step::default();
            for (n, &a) in asked.iter().enumerate() {
                let bit = 1 << n;
                if a == f || plain(a) == Some(f) || plain(f) == Some(a) {
                    step.one |= bit;
                }
                if plain(a) == Some(f) {
                    step.before_e |= bit;
                }
                if plain(f) == Some(a) && asked.get(n + 1) == Some(&'e') {
                    step.two |= bit;
                }
            }
            step
        };
        Pattern {
            steps: read.into_iter().map(|f| (f, step(f))).collect(),
            end: 1 << asked.len(),
        }
    }

    fn fit(&self, found: &[char]) -> Option<Fit> {
        const START: u128 = 1;
        let mut from_start = Reached {
            fits: START,
            before_e: 0,
        };
        let mut from_any = Reached::default();
        let mut is_part = false;
        for &f in found {
            let step = match self.steps.binary_search_by_key(&f, |(letter, _)| *letter) {
                Ok(at) => self.steps[at].1,
                Err(_) => Step::default(),
            };
            from_start = from_start.read(f, step);
            from_any.fits |= START;
            from_any = from_any.read(f, step);
            is_part = is_part || from_any.fits & self.end != 0;
            if is_part && from_start.fits == 0 {
                break;
            }
        }
        if from_start.fits & self.end != 0 {
            Some(Fit::Whole)
        } else {
            is_part.then_some(Fit::Part)
        }
    }
}

/// Where a word stands in a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The title or a tag.
    Title,
    Heading,
    Text,
}

impl Place {
    /// 9, 3 and 1, doubled so that half of it is a whole number.
    fn points(self, fit: Fit) -> u64 {
        let whole = match self {
            Place::Title => 18,
            Place::Heading => 6,
            Place::Text => 2,
        };
        match fit {
            Fit::Whole => whole,
            Fit::Part => whole / 2,
        }
    }
}

/// How one asked term is matched against document text.
#[derive(Clone, Debug)]
enum TermKind {
    Word(Pattern),
    Compound {
        whole: Pattern,
        pieces: Vec<Pattern>,
    },
    Phrase {
        /// Whether any token in the phrase contains a compound separator.
        has_compound: bool,
        tokens: Vec<Vec<char>>,
    },
}

/// The words somebody asks for, each once.
#[derive(Clone, Debug)]
pub struct Question {
    asked: Vec<(String, TermKind)>,
}

/// Splits a query string into unquoted segments and `"..."` quoted phrases.
fn parse_segments(text: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after_open) = rest.strip_prefix('"') {
            if let Some(close) = after_open.find('"') {
                out.push((true, &after_open[..close]));
                rest = &after_open[close + 1..];
            } else {
                out.push((true, after_open));
                break;
            }
        } else if let Some(quote) = rest.find('"') {
            out.push((false, &rest[..quote]));
            rest = &rest[quote..];
        } else {
            out.push((false, rest));
            break;
        }
    }
    out
}

impl Question {
    /// Refuses a word with more than [`LONGEST_WORD`] letters.
    pub fn new(text: &str) -> Result<Question, String> {
        let mut known_words: BTreeSet<Vec<char>> = BTreeSet::new();
        let mut known_phrases: BTreeSet<Vec<Vec<char>>> = BTreeSet::new();
        let mut asked = Vec::new();
        for (quoted, segment) in parse_segments(text) {
            if quoted {
                let raw_tokens: Vec<&str> = compounds(segment, 1).map(|w| w.text).collect();
                if raw_tokens.is_empty() {
                    continue;
                }
                let has_compound = raw_tokens
                    .iter()
                    .any(|tok| tok.chars().any(is_compound_sep));
                let tokens: Vec<Vec<char>> = if has_compound {
                    raw_tokens.iter().map(|tok| letters(tok)).collect()
                } else {
                    words(segment, 1).map(|w| letters(w.text)).collect()
                };
                if tokens.iter().any(|tok| tok.len() > LONGEST_WORD) {
                    return Err(format!(
                        "a word of the question has more than {LONGEST_WORD} letters. Ask for a \
                         part of it."
                    ));
                }
                if known_phrases.insert(tokens.clone()) {
                    let display = format!("\"{}\"", segment.trim());
                    asked.push((
                        display,
                        TermKind::Phrase {
                            has_compound,
                            tokens,
                        },
                    ));
                }
                continue;
            }
            for token in compounds(segment, 1) {
                let folded = letters(token.text);
                if folded.len() > LONGEST_WORD {
                    return Err(format!(
                        "a word of the question has more than {LONGEST_WORD} letters. Ask for a \
                         part of it."
                    ));
                }
                if !known_words.insert(folded.clone()) {
                    continue;
                }
                if token.text.chars().any(is_compound_sep) {
                    let whole = Pattern::new(&folded);
                    let pieces: Vec<Pattern> = words(token.text, 1)
                        .map(|w| Pattern::new(&letters(w.text)))
                        .collect();
                    asked.push((token.text.to_string(), TermKind::Compound { whole, pieces }));
                } else {
                    let pattern = Pattern::new(&folded);
                    asked.push((token.text.to_string(), TermKind::Word(pattern)));
                }
            }
        }
        Ok(Question { asked })
    }

    /// The words as they were typed. Empty if the text holds no letter and no
    /// digit.
    pub fn words(&self) -> impl ExactSizeIterator<Item = &str> {
        self.asked.iter().map(|(text, _)| text.as_str())
    }

    /// The first word or phrase of `text` that fits one of the terms asked for,
    /// and the byte at which it begins.
    pub fn first_in<'a>(&self, text: &'a str) -> Option<(usize, &'a str)> {
        // Check exact phrases first.
        for (_, kind) in &self.asked {
            if let TermKind::Phrase {
                has_compound,
                tokens,
            } = kind
            {
                if let Some(found) = find_phrase_in(text, *has_compound, tokens) {
                    return Some(found);
                }
            }
        }
        // Check whole compound tokens next (must match the whole token, never a
        // substring inside a longer number or word such as `14.3.0`).
        let mut comp_iter = compounds(text, 1);
        while let Some(token) = comp_iter.next() {
            let found = letters(token.text);
            if self.asked.iter().any(|(_, kind)| match kind {
                TermKind::Compound { whole, .. } => whole.fit(&found) == Some(Fit::Whole),
                _ => false,
            }) {
                let end = text.len() - comp_iter.rest.len();
                return Some((end - token.text.len(), token.text));
            }
        }
        // Check plain words and compound pieces.
        let mut rest = words(text, 1);
        while let Some(word) = rest.next() {
            let found = letters(word.text);
            if self.asked.iter().any(|(_, kind)| match kind {
                TermKind::Word(a) => a.fit(&found).is_some(),
                TermKind::Compound { pieces, .. } => pieces.iter().any(|p| p.fit(&found).is_some()),
                TermKind::Phrase { .. } => false,
            }) {
                let end = text.len() - rest.rest.len();
                return Some((end - word.text.len(), word.text));
            }
        }
        None
    }

    /// Hits of a document nothing of which has been read yet.
    pub fn no_hits(&self) -> Hits {
        let pieces = self
            .asked
            .iter()
            .map(|(_, kind)| match kind {
                TermKind::Compound { pieces, .. } => vec![None; pieces.len()],
                _ => Vec::new(),
            })
            .collect();
        Hits {
            best: vec![None; self.asked.len()],
            pieces,
            first_line: None,
            piece_first_line: None,
        }
    }

    /// Looks for the words in one piece of a document and adds what it finds
    /// to `hits`.
    pub fn look(&self, place: Place, text: &str, first_line: usize, hits: &mut Hits) {
        let has_words_or_pieces = self
            .asked
            .iter()
            .any(|(_, k)| matches!(k, TermKind::Word(_) | TermKind::Compound { .. }));
        let has_compounds = self
            .asked
            .iter()
            .any(|(_, k)| matches!(k, TermKind::Compound { .. }));
        let has_word_phrase = self.asked.iter().any(|(_, k)| {
            matches!(
                k,
                TermKind::Phrase {
                    has_compound: false,
                    ..
                }
            )
        });
        let has_compound_phrase = self.asked.iter().any(|(_, k)| {
            matches!(
                k,
                TermKind::Phrase {
                    has_compound: true,
                    ..
                }
            )
        });

        let mut buf = Vec::new();
        if has_compounds || has_compound_phrase {
            let mut comp_tokens: Vec<(Word<'_>, Vec<char>)> = Vec::new();
            for token in compounds(text, first_line) {
                fold(token.text, &mut buf);
                if has_compounds {
                    for ((_, kind), best) in self.asked.iter().zip(&mut hits.best) {
                        let TermKind::Compound { whole, .. } = kind else {
                            continue;
                        };
                        let Some(Fit::Whole) = whole.fit(&buf) else {
                            continue;
                        };
                        let fit = Fit::Whole;
                        let line = hits.first_line.get_or_insert(token.line);
                        *line = token.line.min(*line);
                        let points = place.points(fit);
                        if best.as_ref().is_none_or(|b| b.points < points) {
                            *best = Some(Hit {
                                points,
                                place,
                                fit,
                                line: token.line,
                                text: token.text.to_string(),
                            });
                        }
                    }
                }
                if has_compound_phrase {
                    comp_tokens.push((token, buf.clone()));
                }
            }
            if has_compound_phrase {
                match_phrases(
                    &self.asked,
                    true,
                    &comp_tokens,
                    place,
                    &mut hits.best,
                    &mut hits.first_line,
                );
            }
        }

        if has_words_or_pieces || has_word_phrase {
            let mut word_tokens: Vec<(Word<'_>, Vec<char>)> = Vec::new();
            for word in words(text, first_line) {
                fold(word.text, &mut buf);
                if has_words_or_pieces {
                    for (idx, (_, kind)) in self.asked.iter().enumerate() {
                        match kind {
                            TermKind::Word(asked) => {
                                let Some(fit) = asked.fit(&buf) else {
                                    continue;
                                };
                                let line = hits.first_line.get_or_insert(word.line);
                                *line = word.line.min(*line);
                                let points = place.points(fit);
                                if hits.best[idx].as_ref().is_none_or(|b| b.points < points) {
                                    hits.best[idx] = Some(Hit {
                                        points,
                                        place,
                                        fit,
                                        line: word.line,
                                        text: word.text.to_string(),
                                    });
                                }
                            }
                            TermKind::Compound { pieces, .. } => {
                                for (piece_pat, piece_best) in
                                    pieces.iter().zip(&mut hits.pieces[idx])
                                {
                                    let Some(fit) = piece_pat.fit(&buf) else {
                                        continue;
                                    };
                                    let line = hits.piece_first_line.get_or_insert(word.line);
                                    *line = word.line.min(*line);
                                    let points = place.points(fit);
                                    if piece_best.as_ref().is_none_or(|b| b.points < points) {
                                        *piece_best = Some(Hit {
                                            points,
                                            place,
                                            fit,
                                            line: word.line,
                                            text: word.text.to_string(),
                                        });
                                    }
                                }
                            }
                            TermKind::Phrase { .. } => {}
                        }
                    }
                }
                if has_word_phrase {
                    word_tokens.push((word, buf.clone()));
                }
            }
            if has_word_phrase {
                match_phrases(
                    &self.asked,
                    false,
                    &word_tokens,
                    place,
                    &mut hits.best,
                    &mut hits.first_line,
                );
            }
        }
    }
}

fn match_phrases(
    asked: &[(String, TermKind)],
    is_compound: bool,
    doc_tokens: &[(Word<'_>, Vec<char>)],
    place: Place,
    best: &mut [Option<Hit>],
    first_line: &mut Option<usize>,
) {
    let points = place.points(Fit::Whole);
    for (idx, (_, kind)) in asked.iter().enumerate() {
        let TermKind::Phrase {
            has_compound,
            tokens,
        } = kind
        else {
            continue;
        };
        if *has_compound != is_compound || tokens.is_empty() || doc_tokens.len() < tokens.len() {
            continue;
        }
        for window in doc_tokens.windows(tokens.len()) {
            if window
                .iter()
                .zip(tokens)
                .all(|((_, found), want)| same_letters(want, found))
            {
                let start_word = window[0].0;
                let line = first_line.get_or_insert(start_word.line);
                *line = start_word.line.min(*line);
                if best[idx].as_ref().is_none_or(|b| b.points < points) {
                    let matched = window
                        .iter()
                        .map(|(w, _)| w.text)
                        .collect::<Vec<_>>()
                        .join(" ");
                    best[idx] = Some(Hit {
                        points,
                        place,
                        fit: Fit::Whole,
                        line: start_word.line,
                        text: matched,
                    });
                }
                break;
            }
        }
    }
}

fn find_phrase_in<'a>(
    text: &'a str,
    has_compound: bool,
    tokens: &[Vec<char>],
) -> Option<(usize, &'a str)> {
    if tokens.is_empty() {
        return None;
    }
    let mut spanned: Vec<(usize, usize, Vec<char>)> = Vec::new();
    if has_compound {
        let mut iter = compounds(text, 1);
        while let Some(tok) = iter.next() {
            let end = text.len() - iter.rest.len();
            spanned.push((end - tok.text.len(), end, letters(tok.text)));
        }
    } else {
        let mut iter = words(text, 1);
        while let Some(tok) = iter.next() {
            let end = text.len() - iter.rest.len();
            spanned.push((end - tok.text.len(), end, letters(tok.text)));
        }
    }
    for window in spanned.windows(tokens.len()) {
        if window
            .iter()
            .zip(tokens)
            .all(|((_, _, found), want)| same_letters(want, found))
        {
            let start = window[0].0;
            let end = window[window.len() - 1].1;
            return Some((start, &text[start..end]));
        }
    }
    None
}

/// The best place of one word in one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    points: u64,
    pub place: Place,
    pub fit: Fit,
    pub line: usize,
    /// The word as it stands in the document.
    pub text: String,
}

/// What one document has of a [`Question`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hits {
    /// Full hits, in the order of [`Question::words`].
    pub best: Vec<Option<Hit>>,
    /// Piece-level hits for compound terms; empty for plain words and phrases.
    pieces: Vec<Vec<Option<Hit>>>,
    /// The first line in which a full match fits.
    pub first_line: Option<usize>,
    /// The first line in which a piece of a compound term fits.
    pub piece_first_line: Option<usize>,
}

impl Hits {
    /// Whether compound term `idx` has at least one matching piece and no whole
    /// match.
    fn has_any_piece(&self, idx: usize) -> bool {
        self.best[idx].is_none() && self.pieces[idx].iter().any(Option::is_some)
    }

    /// Whether compound term `idx` matched all of its pieces without a whole
    /// match.
    fn has_all_pieces(&self, idx: usize) -> bool {
        self.best[idx].is_none()
            && !self.pieces[idx].is_empty()
            && self.pieces[idx].iter().all(Option::is_some)
    }

    /// How many compound terms matched all of their pieces without a whole
    /// match.
    fn all_pieces_found(&self) -> usize {
        (0..self.best.len())
            .filter(|&i| self.has_all_pieces(i))
            .count()
    }

    /// Points contributed by term `idx` (full hit, or a reduced score for
    /// piece-only compound matches).
    fn term_points(&self, idx: usize) -> Option<u64> {
        if let Some(hit) = &self.best[idx] {
            return Some(hit.points);
        }
        if self.has_any_piece(idx) {
            let total: u64 = self.pieces[idx].iter().flatten().map(|h| h.points).sum();
            let denom = (self.pieces[idx].len() as u64).saturating_mul(2).max(2);
            return Some((total / denom).max(1));
        }
        None
    }

    /// How many of the asked terms have a full match (excluding piece-only
    /// compound matches).
    pub fn full_found(&self) -> usize {
        self.best.iter().flatten().count()
    }

    /// How many of the asked terms matched, including partial compound piece
    /// matches.
    pub fn found(&self) -> usize {
        (0..self.best.len())
            .filter(|&i| self.best[i].is_some() || self.has_any_piece(i))
            .count()
    }

    /// True only when every asked term has a full match.
    pub fn has_all(&self) -> bool {
        self.best.iter().all(Option::is_some)
    }

    /// The earliest matching line, preferring full matches over piece-only
    /// matches.
    pub fn best_line(&self) -> Option<usize> {
        self.first_line.or(self.piece_first_line)
    }
}

/// Orders the documents that have at least one of the words, best first, and
/// gives their positions in `documents`.
///
/// `documents` holds every document that was searched, those without a hit
/// too: from it follows how rare a word is. Documents with all full matches
/// come first, then full matches before piece-only matches, then all-piece
/// compound matches before single-piece matches, then the higher sum, then the
/// smaller path.
pub fn rank<P: Ord>(documents: &[(P, Hits)]) -> Vec<usize> {
    let asked = documents.first().map_or(0, |(_, hits)| hits.best.len());
    let weights: Vec<u64> = (0..asked)
        .map(|word| {
            let with = documents
                .iter()
                .filter(|(_, hits)| hits.term_points(word).is_some())
                .count();
            weight(documents.len(), with)
        })
        .collect();
    let mut ranked: Vec<(usize, u64)> = documents
        .iter()
        .enumerate()
        .filter(|(_, (_, hits))| hits.found() > 0)
        .map(|(position, (_, hits))| {
            let sum = (0..asked)
                .filter_map(|i| hits.term_points(i).map(|pts| pts * weights[i]))
                .sum();
            (position, sum)
        })
        .collect();
    ranked.sort_by(|&(a, a_sum), &(b, b_sum)| {
        let ((a_path, a_hits), (b_path, b_hits)) = (&documents[a], &documents[b]);
        b_hits
            .has_all()
            .cmp(&a_hits.has_all())
            .then((b_hits.full_found() > 0).cmp(&(a_hits.full_found() > 0)))
            .then(b_hits.all_pieces_found().cmp(&a_hits.all_pieces_found()))
            .then(b_sum.cmp(&a_sum))
            .then_with(|| a_path.cmp(b_path))
    });
    ranked.into_iter().map(|(position, _)| position).collect()
}

/// 1 plus the logarithm to base 2 of `all / with`, rounded down.
fn weight(all: usize, with: usize) -> u64 {
    let quotient = all.checked_div(with).unwrap_or(0);
    1 + quotient.checked_ilog2().map_or(0, u64::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Vec<(&str, usize)> {
        words(text, 1).map(|w| (w.text, w.line)).collect()
    }

    fn compare(asked: &str, found: &str) -> Option<Fit> {
        Pattern::new(&letters(asked)).fit(&letters(found))
    }

    fn ask(text: &str) -> Question {
        Question::new(text).unwrap()
    }

    /// What fits by definition: every way to write each umlaut is tried.
    fn by_definition(asked: &[char], found: &[char]) -> Option<Fit> {
        fn from_here(asked: &[char], found: &[char]) -> Option<Fit> {
            let Some((&a, asked)) = asked.split_first() else {
                let is_end = found.is_empty();
                return Some(if is_end { Fit::Whole } else { Fit::Part });
            };
            let (&f, found) = found.split_first()?;
            let with_e = if plain(a) == Some(f) && found.first() == Some(&'e') {
                from_here(asked, &found[1..])
            } else if plain(f) == Some(a) && asked.first() == Some(&'e') {
                from_here(&asked[1..], found)
            } else {
                None
            };
            let fits = a == f || plain(a) == Some(f) || plain(f) == Some(a);
            with_e.max(fits.then(|| from_here(asked, found)).flatten())
        }
        let inside = (1..found.len()).filter_map(|n| from_here(asked, &found[n..]));
        from_here(asked, found).max(inside.map(|_| Fit::Part).max())
    }

    #[test]
    fn every_short_word_fits_as_defined() {
        let mut words: Vec<Vec<char>> = vec![Vec::new()];
        let mut from = 0;
        for _ in 0..4 {
            let to = words.len();
            for n in from..to {
                for letter in ['a', 'e', 'ä', 'b'] {
                    let mut word = words[n].clone();
                    word.push(letter);
                    words.push(word);
                }
            }
            from = to;
        }
        for asked in &words[1..] {
            let pattern = Pattern::new(asked);
            for found in &words[1..] {
                let expected = by_definition(asked, found);
                assert_eq!(pattern.fit(found), expected, "{asked:?} {found:?}");
                let is_same = expected == Some(Fit::Whole);
                assert_eq!(same_letters(asked, found), is_same, "{asked:?} {found:?}");
            }
        }
    }

    #[test]
    fn a_very_long_word_costs_no_more_than_its_length() {
        const LONG: usize = 100_000;
        let started = std::time::Instant::now();
        let (dotted, spelled) = ("ä".repeat(LONG), "ae".repeat(LONG));
        assert!(same(&dotted, &spelled) && same(&spelled, &dotted));
        assert!(!same(&dotted, &format!("{spelled}e")));

        // Almost fits at every place, and fits only at the end.
        let near = "a".repeat(LONG);
        let longest = LONGEST_WORD - 1;
        for asked in [
            format!("{}b", "a".repeat(longest)),
            format!("{}b", "ä".repeat(longest)),
            format!("{}b", "ae".repeat(longest / 2)),
        ] {
            for text in [&near, &dotted, &spelled] {
                assert_eq!(compare(&asked, &format!("{text}c")), None);
            }
            assert_eq!(compare(&asked, &format!("{dotted}b")), Some(Fit::Part));
        }
        let question = ask(&"ä".repeat(LONGEST_WORD));
        assert!(question.first_in(&dotted).is_some());
        let elapsed = started.elapsed();
        assert!(elapsed.as_secs() < 10, "took {elapsed:?}");
    }

    #[test]
    fn a_word_with_too_many_letters_is_refused() {
        assert!(Question::new(&"a".repeat(LONGEST_WORD)).is_ok());
        for text in ["a".repeat(LONGEST_WORD + 1), "ä".repeat(100_000)] {
            let message = Question::new(&text).unwrap_err();
            assert!(message.contains("120 letters"), "{message}");
        }
    }

    #[test]
    fn sharp_s_and_double_s_are_two_names_of_files() {
        assert_eq!(
            name_letters("A/Stra\u{df}e.md"),
            name_letters("a/STRA\u{1e9e}E.md")
        );
        assert_ne!(name_letters("Stra\u{df}e.md"), name_letters("Strasse.md"));
        assert_eq!(
            name_letters("Gebu\u{308}hr.md"),
            name_letters("geb\u{fc}hr.md")
        );
    }

    #[test]
    fn two_texts_are_the_same_but_for_capitals_and_umlauts() {
        assert!(same("Bäcker Example", "baecker example"));
        assert!(!same("Example", "Example Insurance"));
        assert!(!same("Example Insurance", "Example"));
    }

    #[test]
    fn the_first_fitting_word_has_its_place() {
        let question = ask("schaden");
        let text = "Über den Wasserschaden, Schaden";
        assert_eq!(question.first_in(text), Some((10, "Wasserschaden")));
        assert_eq!(question.first_in("nichts"), None);
    }

    /// Ranks documents given as path and pieces, and returns their paths.
    fn order<'a>(asked: &str, documents: &[(&'a str, &[(Place, &str)])]) -> Vec<&'a str> {
        let question = ask(asked);
        let searched: Vec<(&str, Hits)> = documents
            .iter()
            .map(|(path, pieces)| {
                let mut hits = question.no_hits();
                for (place, text) in *pieces {
                    question.look(*place, text, 1, &mut hits);
                }
                (*path, hits)
            })
            .collect();
        rank(&searched).into_iter().map(|i| searched[i].0).collect()
    }

    #[test]
    fn cuts_words_with_their_lines() {
        assert_eq!(
            cut("Water-damage, 74.30 USD\r\n\n  last_reviewed: (2026)\n"),
            [
                ("Water", 1),
                ("damage", 1),
                ("74", 1),
                ("30", 1),
                ("USD", 1),
                ("last", 3),
                ("reviewed", 3),
                ("2026", 3),
            ]
        );
        assert_eq!(cut(" -- \n!"), []);
        assert_eq!(words("\na", 7).next().map(|w| w.line), Some(8));
    }

    #[test]
    fn a_split_letter_and_a_soft_hyphen_do_not_part_a_word() {
        assert_eq!(
            cut("Gebu\u{308}hr Ver\u{ad}trag"),
            [("Gebu\u{308}hr", 1), ("Ver\u{ad}trag", 1)]
        );
        assert_eq!(compare("vertrag", "Ver\u{ad}trag"), Some(Fit::Whole));
        assert_eq!(compare("caf\u{e9}", "Cafe\u{301}"), Some(Fit::Whole));
    }

    #[test]
    fn find_5_umlauts_fit_both_spellings_in_both_directions() {
        for umlaut in ["Gebühr", "Gebu\u{308}hr", "GEBÜHR", "GEBU\u{308}HR"] {
            for typed in ["gebühr", "gebu\u{308}hr", "gebuhr", "gebuehr", "GEBUEHR"] {
                assert_eq!(compare(typed, umlaut), Some(Fit::Whole), "{typed} {umlaut}");
                assert_eq!(compare(umlaut, typed), Some(Fit::Whole), "{umlaut} {typed}");
            }
        }
        // Both ways inside one word.
        assert_eq!(compare("uberpruefung", "Überprüfung"), Some(Fit::Whole));
        for (a, b) in [
            ("strasse", "Straße"),
            ("STRASSE", "straße"),
            ("Straße", "STRAẞE"),
            ("oel", "Öl"),
            ("Aerzte", "Ärzte"),
            // A letter e of its own after the umlaut.
            ("bäe", "bae"),
            ("bäe", "baee"),
        ] {
            assert_eq!(compare(a, b), Some(Fit::Whole), "{a} {b}");
            assert_eq!(compare(b, a), Some(Fit::Whole), "{b} {a}");
        }
        // Without an umlaut on either side these are two words.
        assert_eq!(compare("gebuhr", "gebuehr"), None);
        assert_eq!(compare("strase", "Straße"), None);
        assert_eq!(compare("gebohr", "Gebühr"), None);
    }

    #[test]
    fn a_part_of_a_longer_word_fits_as_a_part() {
        assert_eq!(compare("schaden", "Wasserschaden"), Some(Fit::Part));
        assert_eq!(compare("wasser", "Wasserschaden"), Some(Fit::Part));
        assert_eq!(compare("gebuehr", "Bankgebühren"), Some(Fit::Part));
        assert_eq!(compare("gebühr", "Bankgebuehren"), Some(Fit::Part));
        assert_eq!(compare("ü", "ue"), Some(Fit::Whole));
        assert_eq!(compare("wasserschaden", "Wasser"), None);
    }

    #[test]
    fn a_question_holds_each_word_once() {
        let words = |text| -> Vec<String> {
            let question = ask(text);
            question.words().map(str::to_string).collect()
        };
        assert_eq!(words("Water water damage"), ["Water", "damage"]);
        assert!(words("?! --").is_empty());
    }

    #[test]
    fn find_2_title_and_tags_before_headings_before_text() {
        use Place::{Heading, Text, Title};
        let documents: [(&str, &[(Place, &str)]); 4] = [
            ("a.md", &[(Text, "water water water water")]),
            ("b.md", &[(Heading, "Water"), (Text, "water")]),
            ("c.md", &[(Title, "Water")]),
            ("d.md", &[(Text, "fire")]),
        ];
        assert_eq!(order("water", &documents), ["c.md", "b.md", "a.md"]);
    }

    #[test]
    fn find_2_a_part_of_a_word_counts_half() {
        use Place::{Heading, Text, Title};
        let documents: [(&str, &[(Place, &str)]); 6] = [
            ("a.md", &[(Text, "waterproof")]),
            ("b.md", &[(Text, "water")]),
            ("c.md", &[(Heading, "Waterproof")]),
            ("d.md", &[(Heading, "Water")]),
            ("e.md", &[(Title, "Waterproof")]),
            ("f.md", &[(Title, "Water")]),
        ];
        assert_eq!(
            order("water", &documents),
            ["f.md", "e.md", "d.md", "c.md", "b.md", "a.md"]
        );
    }

    #[test]
    fn find_2_a_rare_word_counts_more_than_a_common_one() {
        use Place::Text;
        let documents: [(&str, &[(Place, &str)]); 5] = [
            ("a.md", &[(Text, "report")]),
            ("b.md", &[(Text, "report")]),
            ("c.md", &[(Text, "report")]),
            ("d.md", &[(Text, "report")]),
            ("e.md", &[(Text, "flood")]),
        ];
        assert_eq!(
            order("report flood", &documents),
            ["e.md", "a.md", "b.md", "c.md", "d.md"]
        );
        assert_eq!(
            [(8, 8), (8, 5), (8, 4), (8, 3), (8, 2), (8, 1), (0, 0)].map(|(a, w)| weight(a, w)),
            [1, 1, 2, 2, 3, 4, 1]
        );
    }

    #[test]
    fn find_2_all_words_come_before_some_and_the_path_decides_last() {
        use Place::{Text, Title};
        let documents: [(&str, &[(Place, &str)]); 4] = [
            ("z.md", &[(Text, "damage by water")]),
            ("a.md", &[(Title, "Water")]),
            ("c.md", &[(Text, "damage")]),
            ("b.md", &[(Text, "damage")]),
        ];
        assert_eq!(
            order("water damage", &documents),
            ["z.md", "a.md", "b.md", "c.md"]
        );
    }

    #[test]
    fn hits_name_the_best_place_and_the_first_line() {
        let question = ask("gebuehr bank");
        let mut hits = question.no_hits();
        question.look(Place::Text, "\nDie Bankgebühr\n", 5, &mut hits);
        question.look(Place::Heading, "Gebühr", 9, &mut hits);
        assert!(hits.has_all());
        assert_eq!(hits.first_line, Some(6));
        let best = hits.best[0].as_ref().unwrap();
        assert_eq!(
            (best.place, best.fit, best.line, best.text.as_str()),
            (Place::Heading, Fit::Whole, 9, "Gebühr")
        );
        assert_eq!(hits.best[1].as_ref().unwrap().fit, Fit::Part);
    }
}
