//! A stylesheet as the pieces a page is packed from: text, strings, comments and addresses.

use serde::{Deserialize, Serialize};

use crate::js::{self, Pattern};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum CssPiece {
    Text { text: String },
    String { text: String },
    Comment,
    Url { address: String },
}

/// The place after the string that starts at `start`.
fn string_end(css: &[char], start: usize) -> usize {
    let quote = css[start];
    let mut index = start + 1;
    while let Some(character) = css.get(index) {
        match character {
            '\\' => index += 2,
            character if *character == quote => return index + 1,
            _ => index += 1,
        }
    }
    css.len()
}

fn unescape_css(text: &str) -> String {
    static ESCAPE: Pattern = Pattern::with_flags(r"\\(?:([0-9a-f]{1,6})\s?|(\r\n|[\s\S]))", "i");
    if !text.contains('\\') {
        return text.to_owned();
    }
    // In UTF-16, because two escapes may each stand for half of one character.
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut start = 0;
    for found in ESCAPE.find_all(text) {
        units.extend(text[start..found.start()].encode_utf16());
        start = found.end();
        if let Some(code) = found.group(1) {
            let point = u32::from_str_radix(&text[code], 16).unwrap_or(0);
            match (u16::try_from(point), char::from_u32(point)) {
                (Ok(0), _) | (Err(_), None) => units.push(0xfffd),
                (Ok(unit), _) => units.push(unit),
                (Err(_), Some(character)) => {
                    units.extend(character.encode_utf16(&mut [0; 2]).iter())
                }
            }
            continue;
        }
        let character = found.group(2).map_or("", |range| &text[range]);
        if !character.starts_with(['\r', '\n']) {
            units.extend(character.encode_utf16());
        }
    }
    units.extend(text[start..].encode_utf16());
    String::from_utf16_lossy(&units)
}

fn opens_url(css: &[char], index: usize) -> bool {
    let is_url = css
        .get(index..index + 4)
        .is_some_and(|word| word.iter().collect::<String>().eq_ignore_ascii_case("url("));
    let before = index.checked_sub(1).map(|before| css[before]);
    is_url
        && !before
            .is_some_and(|before| before.is_ascii_alphanumeric() || matches!(before, '_' | '-'))
}

/// The pieces of a stylesheet, in order. A string or an address with no end is text.
#[must_use]
pub fn css_pieces(css: &str) -> Vec<CssPiece> {
    let css: Vec<char> = css.chars().collect();
    let part = |start: usize, end: usize| {
        css.get(start..end)
            .unwrap_or_default()
            .iter()
            .collect::<String>()
    };
    let mut pieces = Vec::new();
    let close_text = |pieces: &mut Vec<CssPiece>, start: usize, end: usize| {
        if end > start {
            pieces.push(CssPiece::Text {
                text: part(start, end),
            });
        }
    };
    let mut text_start = 0;
    let mut index = 0;
    while let Some(character) = css.get(index) {
        match character {
            '\\' => {
                index += 2;
                continue;
            }
            '/' if css.get(index + 1) == Some(&'*') => {
                close_text(&mut pieces, text_start, index);
                let end = css[index + 2..]
                    .windows(2)
                    .position(|pair| pair == ['*', '/']);
                index = end.map_or(css.len(), |end| index + 2 + end + 2);
                pieces.push(CssPiece::Comment);
                text_start = index;
            }
            '"' | '\'' => {
                close_text(&mut pieces, text_start, index);
                let end = string_end(&css, index);
                pieces.push(CssPiece::String {
                    text: part(index, end),
                });
                index = end;
                text_start = index;
            }
            'u' | 'U' if opens_url(&css, index) => {
                let mut start = index + 4;
                while css
                    .get(start)
                    .is_some_and(|character| js::is_space(*character))
                {
                    start += 1;
                }
                let quoted = matches!(css.get(start), Some('"' | '\''));
                let (address_end, close) = if quoted {
                    let end = string_end(&css, start);
                    let after = css[end..].iter().position(|character| *character == ')');
                    (end - 1, after.map(|after| end + after))
                } else {
                    let mut close = start;
                    while let Some(character) =
                        css.get(close).filter(|character| **character != ')')
                    {
                        close += if *character == '\\' { 2 } else { 1 };
                    }
                    (close, Some(close).filter(|close| *close < css.len()))
                };
                let Some(close) = close else { break };
                close_text(&mut pieces, text_start, index);
                let address = part(start + usize::from(quoted), address_end);
                pieces.push(CssPiece::Url {
                    address: unescape_css(js::trim(&address)),
                });
                index = close + 1;
                text_start = index;
            }
            _ => index += 1,
        }
    }
    close_text(&mut pieces, text_start, css.len());
    pieces
}

fn css_url(address: &str) -> String {
    let mut written = String::from("url(\"");
    for character in address.chars() {
        if matches!(character, '"' | '\\' | '\n' | '\r') {
            written.push_str(&format!("\\{:x} ", u32::from(character)));
        } else {
            written.push(character);
        }
    }
    written + "\")"
}

/// The pieces as a stylesheet again. A comment keeps only its marks.
#[must_use]
pub fn css_text(pieces: &[CssPiece]) -> String {
    let written = pieces.iter().map(|piece| match piece {
        CssPiece::Comment => "/**/".to_owned(),
        CssPiece::Url { address } => css_url(address),
        CssPiece::Text { text } | CssPiece::String { text } => text.clone(),
    });
    written.collect()
}

/// [`css_text`] with every block that was left open closed.
#[must_use]
pub fn closed_css_text(pieces: &[CssPiece]) -> String {
    let mut open: usize = 0;
    for piece in pieces {
        let CssPiece::Text { text } = piece else {
            continue;
        };
        for character in text.chars() {
            match character {
                '{' => open += 1,
                '}' => open = open.saturating_sub(1),
                _ => {}
            }
        }
    }
    css_text(pieces) + &"}".repeat(open)
}

/// The sheet with each `@import` replaced by what `read` gives for its address and its condition, and with no
/// `@charset`.
///
/// # Errors
/// The first error of `read`.
pub async fn with_imports_read<Failure>(
    sheet: &[CssPiece],
    mut read: impl AsyncFnMut(&str, &str) -> Result<String, Failure>,
) -> Result<Vec<CssPiece>, Failure> {
    static OPENS_IMPORT: Pattern = Pattern::with_flags(r"@import\s*$", "i");
    // Spelled out, because `regress` takes a long s for an `s` under the flag `i`, and JavaScript does not.
    static OPENS_CHARSET: Pattern = Pattern::new(r"@[cC][hH][aA][rR][sS][eE][tT]\s*$");
    let mut pieces = sheet.to_vec();
    let mut written = Vec::new();
    let mut index = 0;
    while let Some(piece) = pieces.get(index).cloned() {
        index += 1;
        let next = pieces.get(index).cloned();
        let opening = match (&piece, &next) {
            (CssPiece::Text { text }, Some(CssPiece::String { .. } | CssPiece::Url { .. })) => {
                let import = OPENS_IMPORT
                    .find(text)
                    .map(|found| (text, found.start(), true));
                let is_string = matches!(next, Some(CssPiece::String { .. }));
                let charset = || OPENS_CHARSET.find(text).filter(|_| is_string);
                import.or_else(|| charset().map(|found| (text, found.start(), false)))
            }
            _ => None,
        };
        let (Some((text, start, is_import)), Some(next)) = (opening, next) else {
            written.push(piece);
            continue;
        };
        let mut tail = String::new();
        let mut condition_end = None;
        if let Some(CssPiece::Text { text }) = pieces.get_mut(index + 1) {
            condition_end = text.find(';');
            let left = condition_end.map_or_else(String::new, |end| text[end + 1..].to_owned());
            tail = std::mem::replace(text, left);
        }
        index += 1;
        written.push(CssPiece::Text {
            text: text[..start].to_owned(),
        });
        if !is_import {
            continue;
        }
        let source = match &next {
            CssPiece::String { text } => css_pieces(&format!("url({text})")).into_iter().next(),
            other => Some(other.clone()),
        };
        let condition = js::trim(&tail[..condition_end.unwrap_or(tail.len())]);
        let text = match source {
            Some(CssPiece::Url { address }) => format!("{}\n", read(&address, condition).await?),
            _ => "\n".to_owned(),
        };
        written.push(CssPiece::Text { text });
    }
    Ok(written)
}
