//! Which place a typed line, column or character stands for, and what the box over a text says about it. A port of
//! `parsePosition` in `gotoLineQuickAccess.js`. Monaco translates none of its texts here.

use crate::ranges::Position;
use crate::view::scroll::float;
use crate::view::text::Text;
use crate::view::text::characters::is_space_letter;
use crate::view::text::graphemes::{column_at, visible_column};

/// Where a typed text leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// Whether it counts characters, not lines.
    pub is_offset: bool,
    pub place: Option<Position>,
    pub label: String,
}

/// The whole number a text starts with, as `parseInt` reads it. One too large for a number is endless.
fn number(text: &str) -> Option<f64> {
    let text = text.trim_start_matches(is_space_letter);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1.0, digits),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|sign: char| !sign.is_ascii_digit());
    let digits = &digits[..end.unwrap_or(digits.len())];
    digits.parse::<f64>().ok().map(|number| sign * number)
}

/// A number counted from the start, or from past the end when it is below zero, that is in a text.
fn within(number: f64, count: i64, past_end: i64) -> i64 {
    let number = if number >= 0.0 {
        number
    } else {
        float(past_end) + number
    };
    #[expect(
        clippy::cast_possible_truncation,
        reason = "it is a whole number between two others"
    )]
    let number = number.clamp(1.0, float(count)) as i64;
    number
}

fn signed(number: usize) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

/// What is typed after the first colon.
#[must_use]
pub fn asked(text: &Text, typed: &str, counts_from_zero: bool) -> Asked {
    match typed.strip_prefix(':') {
        Some(offset) => asked_offset(text, offset, counts_from_zero),
        None => asked_line(text, typed),
    }
}

fn asked_offset(text: &Text, typed: &str, counts_from_zero: bool) -> Asked {
    let length = signed(text.length());
    let Some(typed) = number(typed) else {
        let (first, last) = if counts_from_zero {
            (0, length - 1)
        } else {
            (1, length)
        };
        return Asked {
            is_offset: true,
            place: None,
            label: format!("Type a character position to go to (from {first} to {last})."),
        };
    };
    let mut offset = typed;
    if !counts_from_zero && typed != 0.0 {
        offset -= typed.signum();
    }
    if typed < 0.0 {
        offset += float(length);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is a whole number between two others"
    )]
    let place = text.place_at(offset.clamp(0.0, float(length)) as usize);
    let column = visible_column(text.line(place.line), place.column - 1, text.tab_size()) + 1;
    Asked {
        is_offset: true,
        place: Some(place),
        label: format!(
            "Press 'Enter' to go to line {} at column {column}.",
            place.line
        ),
    }
}

fn asked_line(text: &Text, typed: &str) -> Asked {
    let mut parts = typed.split([',', ':', '#']);
    let line = parts.next().and_then(number);
    let count = signed(text.count());
    let Some(line) = line else {
        return Asked {
            is_offset: false,
            place: None,
            label: format!("Type a line number to go to (from 1 to {count})."),
        };
    };
    let line = usize::try_from(within(line, count, count + 1)).unwrap_or(1);
    let units = text.line(line);
    let widest = visible_column(units, units.len(), text.tab_size()) + 1;
    let column = parts.next();
    let Some(column) = column.and_then(number) else {
        let hint = if column.is_some() {
            format!("enter a column number (from 1 to {widest})")
        } else {
            "enter colon : to add a column number".to_owned()
        };
        return Asked {
            is_offset: false,
            place: Some(Position::new(line, 1)),
            label: format!("Press 'Enter' to go to line {line} or {hint}."),
        };
    };
    let column = within(column, widest, widest);
    let offset = column_at(units, column - 1, text.tab_size());
    Asked {
        is_offset: false,
        place: Some(Position::new(line, offset + 1)),
        label: format!("Press 'Enter' to go to line {line} at column {column}."),
    }
}
