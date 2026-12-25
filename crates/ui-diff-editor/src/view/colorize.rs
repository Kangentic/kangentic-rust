//! A whole text as markup, for code that is shown outside an editor. A port of `colorizer.js`.

use super::line::{LineInput, draw_line};
use crate::tokens::{Known, LanguageId, LineState, Stuck, StyledToken, Theme, TokenStyle, try_tokenize_line};

const TAB_SIZE: usize = 4;

/// The tokens of a line by where each ends, which is how a line is drawn. `length` is in UTF-16 units.
#[must_use]
pub fn by_end(tokens: &[StyledToken], length: usize) -> Vec<(usize, TokenStyle)> {
    let ends = tokens
        .iter()
        .skip(1)
        .map(|next| next.offset as usize)
        .chain([length]);
    tokens
        .iter()
        .zip(ends)
        .map(|(token, end)| (end, token.style))
        .collect()
}

/// `\r\n`, `\r` and `\n` each end a line.
fn lines_of(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').flat_map(|line| {
        let line = line.strip_suffix('\r').unwrap_or(line);
        line.split('\r')
    })
}

/// `monaco.editor.colorize`: the markup of each line, each followed by `<br/>`.
///
/// # Errors
/// [`Stuck`] where the grammar gives up on a line. The original rejects its promise there.
pub fn colorize(known: Known, theme: Theme, language: LanguageId, text: &str) -> Result<String, Stuck> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut state = LineState::start(known, language);
    let mut html = String::new();
    for line in lines_of(text) {
        let (tokens, next) = try_tokenize_line(known, language, line, &state)?;
        state = next;
        let units: Vec<u16> = line.encode_utf16().collect();
        let drawn = draw_line(LineInput {
            text: &units,
            tokens: &by_end(&theme.styled(&tokens), units.len()),
            decorations: Vec::new(),
            indent: 0,
            tab_size: TAB_SIZE,
            start_visible_column: 0.0,
            longest: None,
            shows_control_characters: false,
            space_signs: None,
            keeps_words: false,
        });
        html.push_str(&drawn.html);
        html.push_str("<br/>");
    }
    Ok(html)
}
