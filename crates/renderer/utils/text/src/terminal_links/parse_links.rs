//! Finds URLs and possible file paths in one logical line of a terminal.
//!
//! It runs on text an agent printed whenever the pointer enters a row, so nothing here goes over the text
//! more than a few times, apart from trimming a run of closing brackets. Places count UTF-16 units.

use std::sync::LazyLock;

use kangentic_shared_domain::js::length;
use kangentic_shared_domain::terminal::{MAX_LINK_PATHS_PER_ROW, MAX_PRINTED_PATH_LENGTH};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::js::{is_space, pattern};

/// A part of the text, `end` not included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextSpan {
    pub start: usize,
    pub end: usize,
}

impl TextSpan {
    const fn overlaps(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParsedUrl {
    pub url: String,
    #[serde(flatten)]
    pub span: TextSpan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParsedPath {
    /// The path as printed, without its `:line:column`.
    pub path: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
    /// Where it stands, `:line:column` included.
    #[serde(flatten)]
    pub span: TextSpan,
}

/// Whitespace, quotes and angle brackets, and the box, block and geometric glyphs that borders and bullets
/// are drawn with.
const fn ends_token(character: char) -> bool {
    is_space(character)
        || matches!(
            character,
            '"' | '\'' | '`' | '<' | '>' | '|' | '\u{23a0}'..='\u{23ff}' | '\u{2500}'..='\u{25ff}'
        )
}

/// A part of the text with its place in UTF-16 units.
#[derive(Clone, Copy)]
struct Piece<'text> {
    text: &'text str,
    start: usize,
}

impl Piece<'_> {
    fn span(&self) -> TextSpan {
        TextSpan {
            start: self.start,
            end: self.start + length(self.text),
        }
    }

    /// What is left after the first `bytes` bytes.
    fn after(&self, bytes: usize) -> Self {
        let (skipped, text) = self.text.split_at(bytes);
        Self {
            text,
            start: self.start + length(skipped),
        }
    }
}

/// The runs of characters that can be in a link.
fn tokens(text: &str) -> impl Iterator<Item = Piece<'_>> {
    let mut start = 0;
    text.split_inclusive(ends_token).filter_map(move |part| {
        let piece = Piece {
            text: part.strip_suffix(ends_token).unwrap_or(part),
            start,
        };
        start += length(part);
        (!piece.text.is_empty()).then_some(piece)
    })
}

const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

fn trim_punctuation(text: &str) -> &str {
    text.trim_end_matches(['.', ',', ';', ':', '!', '?'])
}

/// Drops what belongs to the prose around: punctuation, and a closer with no opener in the text.
fn trim_trailing(text: &str) -> &str {
    let mut trimmed = trim_punctuation(text);
    while let Some((opener, closer)) = BRACKETS
        .into_iter()
        .find(|(_, closer)| trimmed.ends_with(*closer))
    {
        if trimmed.matches(opener).count() >= trimmed.matches(closer).count() {
            break;
        }
        trimmed = trim_punctuation(&trimmed[..trimmed.len() - 1]);
    }
    trimmed
}

/// The byte after the last opener with no closer, so `Update(src/a.ts` starts at `src`.
fn start_after_unmatched_opener(text: &str) -> usize {
    let mut open = Vec::new();
    for (index, character) in text.char_indices() {
        if BRACKETS.iter().any(|(opener, _)| *opener == character) {
            open.push(index);
        } else if BRACKETS.iter().any(|(_, closer)| *closer == character) {
            open.pop();
        }
    }
    open.last().map_or(0, |index| index + 1)
}

/// The length of `http://` or `https://` in any case at the start of the text.
fn web_scheme_length(text: &str) -> Option<usize> {
    let starts_with = |scheme: &&str| {
        let start = text.as_bytes().get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme.as_bytes()))
    };
    ["http://", "https://"]
        .iter()
        .find(|scheme| starts_with(scheme))
        .map(|scheme| scheme.len())
}

#[must_use]
pub fn parse_urls(text: &str) -> Vec<ParsedUrl> {
    let in_token = |token: Piece<'_>| {
        // A match takes the rest of the token, so a token holds one URL at most.
        let mut starts = token.text.char_indices().map(|(index, _)| index);
        let start = starts.find(|index| {
            let rest = &token.text[*index..];
            web_scheme_length(rest).is_some_and(|scheme| rest.len() > scheme)
        })?;
        let found = token.after(start);
        let url = trim_trailing(found.text);
        // Not a bare scheme, nor one whose host was all punctuation.
        let after_scheme = &url[web_scheme_length(url)?..];
        if after_scheme.is_empty() || after_scheme.starts_with(['/', '?', '#']) {
            return None;
        }
        Some(ParsedUrl {
            url: url.to_owned(),
            span: Piece { text: url, ..found }.span(),
        })
    };
    tokens(text).filter_map(in_token).collect()
}

static WSL_SHARE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[\\/]{2}(?i-u:wsl)(?:\$|(?i-u:\.localhost))[\\/]"));
/// A name on its own needs an extension: `package.json` is a path, `done` is not.
static FILE_NAME: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[A-Za-z0-9_.-]*[A-Za-z0-9_-]\.[A-Za-z][A-Za-z0-9]{0,7}$"));
/// The line an agent prints for a tool: `Update(src/app.ts)`.
static CALL_SHAPED: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z0-9_-]*\((D+)\)$"));
static LOCATION_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| pattern(r":([0-9]{1,7})(?::([0-9]{1,7}))?$"));

const SEPARATORS: [char; 2] = ['\\', '/'];

fn looks_like_path(candidate: &str) -> bool {
    let after_drive = candidate
        .strip_prefix(|letter: char| letter.is_ascii_alphabetic())
        .and_then(|rest| rest.strip_prefix(':'));
    if after_drive.is_some_and(|rest| rest.starts_with(SEPARATORS)) {
        return true;
    }
    if candidate.starts_with(r"\\") || candidate.starts_with("//") {
        return WSL_SHARE.is_match(candidate);
    }
    if let Some(rest) = candidate.strip_prefix('/') {
        return !rest.is_empty();
    }
    if candidate
        .strip_prefix('~')
        .is_some_and(|rest| rest.starts_with(SEPARATORS))
    {
        return true;
    }
    let after_dots = candidate
        .strip_prefix("..")
        .or_else(|| candidate.strip_prefix('.'));
    if after_dots.is_some_and(|rest| rest.starts_with(SEPARATORS)) {
        return length(candidate) > 3;
    }
    if candidate.contains(SEPARATORS) {
        return candidate.contains(|character: char| {
            character.is_ascii_alphanumeric() || "_-".contains(character)
        });
    }
    FILE_NAME.is_match(candidate)
}

/// The path of a token with its `:line:column` split off, or `None` when it is no path.
fn parse_path_token(token: Piece<'_>) -> Option<ParsedPath> {
    let mut piece = Piece {
        text: trim_trailing(token.text),
        ..token
    };
    if let Some(inner) = CALL_SHAPED
        .captures(piece.text)
        .and_then(|call| call.get(1))
    {
        piece = Piece {
            text: inner.as_str(),
            ..piece.after(inner.start())
        };
    }
    let opener_end = start_after_unmatched_opener(piece.text);
    let last_equals = piece.text.rfind('=');
    // `--config=a/b.json` names a flag. `src/a=b/c.ts` has a folder before the `=`, so all of it is the path.
    let assignment_end = match last_equals {
        Some(equals)
            if !piece
                .text
                .get(opener_end..equals)
                .is_some_and(|name| name.contains(SEPARATORS)) =>
        {
            equals + 1
        }
        _ => 0,
    };
    let skip = opener_end.max(assignment_end);
    if skip > 0 {
        let rest = piece.after(skip);
        piece = Piece {
            text: trim_trailing(rest.text),
            ..rest
        };
    }
    let location = LOCATION_SUFFIX.captures(piece.text);
    let location_start = location
        .as_ref()
        .and_then(|found| found.get(0))
        .map(|found| found.start());
    let path = &piece.text[..location_start.unwrap_or(piece.text.len())];
    if path.is_empty()
        || length(path) > MAX_PRINTED_PATH_LENGTH
        || path.contains("://")
        || !looks_like_path(path)
    {
        return None;
    }
    // At most seven digits, so each fits.
    let number = |group: usize| location.as_ref()?.get(group)?.as_str().parse().ok();
    Some(ParsedPath {
        path: path.to_owned(),
        line: number(1),
        column: number(2),
        span: piece.span(),
    })
}

/// The texts between two quotes of one kind on one line, with the bytes they start at.
fn quoted(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut place = 0;
    std::iter::from_fn(move || {
        loop {
            let opening = place + text[place..].find(['"', '\''])?;
            let quote = char::from(text.as_bytes()[opening]);
            place = opening + 1;
            let rest = &text[place..];
            let Some(end) = rest
                .find([quote, '\n'])
                .filter(|end| rest[*end..].starts_with(quote))
            else {
                continue;
            };
            let inner = &rest[..end];
            if (1..=MAX_PRINTED_PATH_LENGTH).contains(&length(inner)) {
                let start = place;
                place += end + 1;
                return Some((start, inner));
            }
        }
    })
}

/// The possible paths in a line that share no text with `urls`, which [`parse_urls`] finds. Whether one
/// exists is for the main process to say.
#[must_use]
pub fn parse_paths(text: &str, urls: &[TextSpan]) -> Vec<ParsedPath> {
    let mut paths = Vec::new();
    let mut taken = urls.to_vec();
    let is_taken =
        |taken: &[TextSpan], span: TextSpan| taken.iter().any(|other| span.overlaps(other));

    // A quoted path may hold spaces, so quotes go first and nothing else is read in them.
    for (start, inner) in quoted(text) {
        if !inner.contains(' ') || !inner.contains(SEPARATORS) {
            continue;
        }
        let piece = Piece {
            text: inner,
            start: length(&text[..start]),
        };
        let span = piece.span();
        if is_taken(&taken, span) {
            continue;
        }
        if let Some(parsed) = parse_path_token(piece) {
            paths.push(parsed);
            taken.push(TextSpan {
                start: span.start - 1,
                end: span.end + 1,
            });
        }
    }

    for token in tokens(text) {
        if paths.len() >= MAX_LINK_PATHS_PER_ROW {
            break;
        }
        if !is_taken(&taken, token.span()) {
            paths.extend(parse_path_token(token));
        }
    }
    paths.sort_by_key(|path| path.span.start);
    paths.truncate(MAX_LINK_PATHS_PER_ROW);
    paths
}
