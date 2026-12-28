//! What someone takes for one character: an emoji of several parts, or a letter with its accent. Parts of
//! `base/common/strings.js` and `cursorColumns.js`.

mod table;

use super::characters::{TAB, is_full_width};
use table::{CONTROLS, EXTENDS, PICTURES, PREPENDS, SPACING_MARKS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Other,
    Prepend,
    Return,
    LineFeed,
    Control,
    Extend,
    Flag,
    SpacingMark,
    HangulL,
    HangulV,
    HangulT,
    HangulLv,
    HangulLvt,
    Joiner,
    Picture,
}

fn is_in(ranges: &[u32], character: u32) -> bool {
    // Past a start, and not past the end that follows it.
    ranges.partition_point(|edge| *edge <= character) % 2 == 1
}

impl Kind {
    fn of(character: u32) -> Self {
        match character {
            0xA => Self::LineFeed,
            0xD => Self::Return,
            0..=0x1F => Self::Control,
            0x20..=0x7E => Self::Other,
            0x200D => Self::Joiner,
            0x1100..=0x115F | 0xA960..=0xA97C => Self::HangulL,
            0x1160..=0x11A7 | 0xD7B0..=0xD7C6 => Self::HangulV,
            0x11A8..=0x11FF | 0xD7CB..=0xD7FB => Self::HangulT,
            0xAC00..=0xD7A3 if (character - 0xAC00).is_multiple_of(28) => Self::HangulLv,
            0xAC00..=0xD7A3 => Self::HangulLvt,
            0x1F1E6..=0x1F1FF => Self::Flag,
            _ if is_in(&EXTENDS, character) => Self::Extend,
            _ if is_in(&PICTURES, character) => Self::Picture,
            _ if is_in(&SPACING_MARKS, character) => Self::SpacingMark,
            _ if is_in(&CONTROLS, character) => Self::Control,
            _ if is_in(&PREPENDS, character) => Self::Prepend,
            _ => Self::Other,
        }
    }

    /// `breakBetweenGraphemeBreakType`. A joiner after a plain letter is a character of its own, as in the original.
    fn is_apart_from(self, next: Self) -> bool {
        use Kind::{
            Control, Extend, Flag, HangulL, HangulLv, HangulLvt, HangulT, HangulV, Joiner, LineFeed, Other,
            Picture, Prepend, Return, SpacingMark,
        };
        match (self, next) {
            (Other, _) => !matches!(next, Extend | SpacingMark),
            (Control | Return | LineFeed, _) => (self, next) != (Return, LineFeed),
            (_, Control | Return | LineFeed) => true,
            (HangulL, HangulL | HangulV | HangulLv | HangulLvt)
            | (HangulLv | HangulV, HangulV | HangulT)
            | (HangulLvt | HangulT, HangulT)
            | (_, Extend | Joiner | SpacingMark)
            | (Prepend, _)
            | (Joiner, Picture)
            | (Flag, Flag) => false,
            _ => true,
        }
    }
}

/// The character that starts at an offset, and where it is over.
fn next_code_point(text: &[u16], at: usize) -> Option<(u32, usize)> {
    let unit = *text.get(at)?;
    let pair = text.get(at + 1).and_then(|low| joined(unit, *low));
    Some(pair.map_or((u32::from(unit), at + 1), |character| (character, at + 2)))
}

/// The character that is over at an offset, and where it starts.
fn code_point_before(text: &[u16], at: usize) -> Option<(u32, usize)> {
    let unit = *text.get(at.checked_sub(1)?)?;
    let high = at.checked_sub(2).and_then(|index| text.get(index));
    let pair = high.and_then(|high| joined(*high, unit));
    Some(pair.map_or((u32::from(unit), at - 1), |character| (character, at - 2)))
}

fn joined(high: u16, low: u16) -> Option<u32> {
    let is_pair = (0xD800..=0xDBFF).contains(&high) && (0xDC00..=0xDFFF).contains(&low);
    is_pair.then(|| 0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(low) - 0xDC00))
}

/// Where the character that starts at an offset is over: `nextCharLength`.
pub(super) fn after(text: &[u16], at: usize) -> usize {
    let Some((character, mut end)) = next_code_point(text, at) else {
        return at;
    };
    let mut kind = Kind::of(character);
    while let Some((character, next_end)) = next_code_point(text, end) {
        let next = Kind::of(character);
        if kind.is_apart_from(next) {
            break;
        }
        (kind, end) = (next, next_end);
    }
    end
}

/// Where the character that is over at an offset starts: `prevCharLength`.
pub(super) fn before(text: &[u16], at: usize) -> usize {
    let Some((character, mut start)) = code_point_before(text, at) else {
        return at;
    };
    let mut kind = Kind::of(character);
    while let Some((character, earlier_start)) = code_point_before(text, start) {
        let earlier = Kind::of(character);
        if earlier.is_apart_from(kind) {
            break;
        }
        (kind, start) = (earlier, earlier_start);
    }
    start
}

/// `isEmojiImprecise`
fn is_emoji(character: u32) -> bool {
    matches!(
        character,
        0x1F1E6..=0x1F1FF | 8986 | 8987 | 9200 | 9203 | 9728..=10175 | 11088 | 11093 | 127_744..=128_591
        | 128_640..=128_764 | 128_992..=129_008 | 129_280..=129_535 | 129_648..=129_782
    )
}

fn next_visible_column(character: u32, column: i64, tab_size: i64) -> i64 {
    if character == u32::from(TAB) {
        return column + tab_size - column % tab_size;
    }
    let is_wide = u16::try_from(character).is_ok_and(is_full_width) || is_emoji(character);
    column + if is_wide { 2 } else { 1 }
}

fn tab_width(tab_size: usize) -> i64 {
    i64::try_from(tab_size).unwrap_or(1).max(1)
}

/// How many columns are left of an offset: `visibleColumnFromColumn`.
pub(super) fn visible_column(text: &[u16], offset: usize, tab_size: usize) -> i64 {
    let text = &text[..offset.min(text.len())];
    let (mut at, mut column) = (0, 0);
    while let Some((character, _)) = next_code_point(text, at) {
        column = next_visible_column(character, column, tab_width(tab_size));
        at = after(text, at);
    }
    column
}

/// The offset nearest to a column: `columnFromVisibleColumn`.
pub(super) fn column_at(text: &[u16], wanted: i64, tab_size: usize) -> usize {
    if wanted <= 0 {
        return 0;
    }
    let (mut at, mut column) = (0, 0);
    while let Some((character, _)) = next_code_point(text, at) {
        let next_column = next_visible_column(character, column, tab_width(tab_size));
        let next = after(text, at);
        if next_column >= wanted {
            return if next_column - wanted < wanted - column {
                next
            } else {
                at
            };
        }
        (at, column) = (next, next_column);
    }
    text.len()
}
