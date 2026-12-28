//! What each piece of a line of code is, and how a theme colors it.
//!
//! A port of monaco's Monarch (`editor/standalone/common/monarch`), its themes (`themes.js`,
//! `languages/supports/tokenization.js`) and its JSON tokenizer.

mod brackets;
mod grammar;
mod js_regex;
mod json;
mod languages;
mod lexer;
mod theme;

use std::sync::Arc;

pub use brackets::{Bracket, Brackets};
pub use json::JsonState;
pub use languages::{Language, LanguageId, languages};
pub use lexer::{Stack, Stuck};
pub use theme::{StyledToken, Theme, TokenStyle, TokenType};

pub(crate) use js_regex::{JsRegex, escape};
use languages::Support;
use lexer::{Collector, Lexer};

/// Monaco colors no line of this length or more.
const LONGEST_LINE: usize = 20_000;

/// What has been loaded. Monaco loads its JSON tokenizer when a JSON file is opened, so JSON inside another language
/// has no colors before that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub json: bool,
}

/// A piece of a line. It ends where the next one starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// In UTF-16 units.
    pub offset: u32,
    /// `keyword.flow.ts`, for example. Empty for text that is nothing special.
    pub kind: Arc<str>,
    pub language: LanguageId,
    /// Whether its brackets take part in the colors of bracket pairs.
    pub brackets_count: bool,
    /// Whether it is drawn by itself even when the one before looks the same.
    pub starts_run: bool,
}

/// What the lines before a line leave open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineState {
    /// In a language with no colors.
    Plain,
    Grammar(Stack),
    Json(JsonState),
}

impl LineState {
    /// The state of a language's first line.
    #[must_use]
    pub fn start(known: Known, language: LanguageId) -> Self {
        match support(known, language) {
            Some(Support::Grammar(grammar)) => Self::Grammar(Stack::start(grammar)),
            Some(Support::Json) => Self::Json(JsonState::default()),
            None => Self::Plain,
        }
    }
}

fn support(known: Known, language: LanguageId) -> Option<Support> {
    language
        .support()
        .filter(|support| known.json || !matches!(support, Support::Json))
}

/// The UTF-16 offset of each byte of a line.
enum Offsets {
    /// Both count the same.
    Ascii,
    Table(Vec<u32>),
}

impl Offsets {
    fn new(line: &str) -> Self {
        if line.is_ascii() {
            return Self::Ascii;
        }
        let mut table = Vec::with_capacity(line.len() + 1);
        let mut units = 0;
        for character in line.chars() {
            table.extend(std::iter::repeat_n(units, character.len_utf8()));
            units += if character.len_utf16() == 2 { 2 } else { 1 };
        }
        table.push(units);
        Self::Table(table)
    }

    fn at(&self, byte: usize) -> u32 {
        match self {
            Self::Ascii => u32::try_from(byte).unwrap_or(u32::MAX),
            Self::Table(table) => table.get(byte).or(table.last()).copied().unwrap_or(0),
        }
    }
}

/// Reads one line. A line the grammar gives up on has one plain token, and leaves the state as it was.
#[must_use]
pub fn tokenize_line(
    known: Known,
    language: LanguageId,
    line: &str,
    state: &LineState,
) -> (Vec<Token>, LineState) {
    try_tokenize_line(known, language, line, state)
        .unwrap_or_else(|Stuck| (vec![uncolored(language)], state.clone()))
}

/// Reads one line, or says that the grammar gave up on it.
///
/// # Errors
/// [`Stuck`] where monaco's own lexer throws.
pub fn try_tokenize_line(
    known: Known,
    language: LanguageId,
    line: &str,
    state: &LineState,
) -> Result<(Vec<Token>, LineState), Stuck> {
    let is_too_long = || line.len() >= LONGEST_LINE && line.encode_utf16().count() >= LONGEST_LINE;
    let is_uncolored = match support(known, language) {
        Some(Support::Grammar(_)) => is_too_long(),
        Some(Support::Json) => false,
        None => true,
    };
    if is_uncolored {
        return Ok((vec![uncolored(language)], state.clone()));
    }
    let mut collector = Collector::default();
    let offsets = Offsets::new(line);
    let state = tokenize_part(
        known,
        language,
        line,
        0,
        true,
        state,
        &offsets,
        &mut collector,
    )?;
    Ok((collector.tokens, state))
}

fn plain_token(language: LanguageId) -> Token {
    Token {
        offset: 0,
        kind: Arc::from(""),
        language,
        brackets_count: false,
        starts_run: true,
    }
}

/// The one token of a line with no colors. Its brackets count, unlike those of a language inside another one that has
/// no colors.
fn uncolored(language: LanguageId) -> Token {
    Token {
        brackets_count: true,
        ..plain_token(language)
    }
}

/// Reads a line, or the part of it from `base` on that is in another language.
#[expect(
    clippy::too_many_arguments,
    reason = "a language inside another one needs all that the outer one has"
)]
fn tokenize_part(
    known: Known,
    language: LanguageId,
    text: &str,
    base: usize,
    has_end_of_line: bool,
    state: &LineState,
    offsets: &Offsets,
    collector: &mut Collector,
) -> Result<LineState, Stuck> {
    let plain = |collector: &mut Collector| {
        let mut token = plain_token(language);
        token.offset = offsets.at(base);
        collector.tokens.push(token);
        Ok(state.clone())
    };
    match (support(known, language), state) {
        (Some(Support::Json), LineState::Json(state)) => {
            let (tokens, state) = json::tokenize(text, state);
            for (index, (start, kind)) in tokens.into_iter().enumerate() {
                collector.tokens.push(Token {
                    offset: offsets.at(base + start),
                    kind,
                    language,
                    brackets_count: true,
                    starts_run: index == 0,
                });
            }
            Ok(LineState::Json(state))
        }
        (Some(Support::Grammar(grammar)), LineState::Grammar(stack)) => {
            if text.len() >= LONGEST_LINE && text.encode_utf16().count() >= LONGEST_LINE {
                return plain(collector);
            }
            let mut lexer = Lexer {
                known,
                language,
                grammar,
                offsets,
                collector,
            };
            let stack = lexer.read(text, base, has_end_of_line, stack.clone())?;
            Ok(LineState::Grammar(stack))
        }
        _ => plain(collector),
    }
}
