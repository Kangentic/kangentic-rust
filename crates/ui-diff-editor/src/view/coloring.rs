//! The colors of a whole text, worked out a line at a time so that a long one never keeps the page waiting.

use super::colorize::by_end;
use super::text::Text;
use crate::tokens::{Brackets, Known, LanguageId, LineState, StyledToken, Theme, TokenStyle, tokenize_line};

#[derive(Clone, Debug)]
pub struct Coloring {
    known: Known,
    language: LanguageId,
    theme: Theme,
    /// What the next line starts in.
    state: LineState,
    lines: Vec<Vec<StyledToken>>,
    brackets: Option<Brackets>,
}

impl Coloring {
    #[must_use]
    pub fn new(known: Known, language: LanguageId, theme: Theme) -> Self {
        Self {
            known,
            language,
            theme,
            state: LineState::start(known, language),
            lines: Vec::new(),
            brackets: None,
        }
    }

    /// Nothing colored yet, in another theme.
    #[must_use]
    pub fn in_theme(&self, theme: Theme) -> Self {
        Self::new(self.known, self.language, theme)
    }

    #[must_use]
    pub fn theme(&self) -> Theme {
        self.theme
    }

    #[must_use]
    pub fn language(&self) -> LanguageId {
        self.language
    }

    /// How many lines have their colors.
    #[must_use]
    pub fn count(&self) -> usize {
        self.lines.len()
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.brackets.is_some()
    }

    /// Colors one more line, or finds the brackets once every line has its colors. Returns whether there is more to do.
    pub fn go_on(&mut self, text: &Text) -> bool {
        if self.brackets.is_some() {
            return false;
        }
        if self.lines.len() < text.count() && !text.is_huge() {
            let line = String::from_utf16_lossy(text.line(self.lines.len() + 1));
            let (tokens, state) = tokenize_line(self.known, self.language, &line, &self.state);
            self.state = state;
            self.lines.push(self.theme.styled(&tokens));
            return true;
        }
        let lines = text.lines().iter().zip(&self.lines);
        self.brackets = Some(Brackets::read(
            lines.map(|(units, tokens)| (units.as_slice(), tokens.as_slice())),
        ));
        false
    }

    /// The tokens of a line by where they end. A line whose turn has not come has one, in the color of plain text.
    #[must_use]
    pub fn tokens(&self, text: &Text, line: usize) -> Vec<(usize, TokenStyle)> {
        let length = text.line(line).len();
        match line.checked_sub(1).and_then(|index| self.lines.get(index)) {
            Some(tokens) => by_end(tokens, length),
            None => vec![(length, TokenStyle::PLAIN)],
        }
    }

    #[must_use]
    pub fn brackets(&self) -> Option<&Brackets> {
        self.brackets.as_ref()
    }
}
