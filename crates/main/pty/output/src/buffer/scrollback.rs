//! Where a terminal's output may be cut without leaving half an escape code at the start.

use std::borrow::Cow;
use std::ops::ControlFlow;

use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::skip_truncated_string_sequence;

use crate::text::CountedText;

/// How far a cut code is looked for.
const SCAN_LIMIT: usize = 32;

const fn is_final(byte: u8) -> bool {
    matches!(byte, 0x40..=0x7E)
}

const fn is_parameter_or_intermediate(byte: u8) -> bool {
    matches!(byte, 0x20..=0x3F)
}

/// The first byte of `data` that is not the rest of an escape code cut before it.
///
/// Kept from the original: it cannot tell such a rest from plain text, so a text that starts with a letter
/// loses that letter, and one that starts with digits and spaces loses them and the next letter.
#[must_use]
pub fn find_safe_start(data: &str) -> usize {
    if data.starts_with('\x1b') {
        return 0;
    }
    let past_string_sequence = skip_truncated_string_sequence(data);
    if past_string_sequence > 0 {
        return past_string_sequence;
    }
    let found = data
        .bytes()
        .take(SCAN_LIMIT)
        .enumerate()
        .try_for_each(|(index, byte)| {
            if is_final(byte) {
                ControlFlow::Break(index + 1)
            } else if is_parameter_or_intermediate(byte) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(index)
            }
        });
    found.break_value().unwrap_or(0)
}

/// The last `keep` UTF-16 units of `text`, which has `units` of them, from a safe start on. A text that is no longer
/// than that stays as it is.
pub(super) fn last_part(text: &str, units: usize, keep: usize) -> Cow<'_, str> {
    let to_skip = units.saturating_sub(keep);
    if to_skip == 0 {
        return Cow::Borrowed(text);
    }
    let skipped = js::first_units(text, to_skip);
    let rest = &text[skipped.len()..];
    if js::length(skipped) == to_skip {
        return Cow::Borrowed(&rest[find_safe_start(rest)..]);
    }
    // JavaScript cuts an emoji in two and keeps its second half.
    let mut characters = rest.chars();
    characters.next();
    let mut kept = format!("\u{FFFD}{}", characters.as_str());
    kept.drain(..find_safe_start(&kept));
    Cow::Owned(kept)
}

/// Leaves only [`last_part`] of `text`.
pub(super) fn keep_last(text: &mut CountedText, keep: usize) {
    let whole = text.as_str();
    match last_part(whole, text.units(), keep) {
        Cow::Borrowed(part) => {
            let bytes = whole.len() - part.len();
            let units = js::length(&whole[..bytes]);
            text.drop_front(bytes, units);
        }
        Cow::Owned(part) => *text = part.into(),
    }
}

#[cfg(test)]
mod cut_tests {
    use super::{keep_last, last_part};
    use crate::text::CountedText;

    #[test]
    fn a_scrollback_cut_through_an_emoji_keeps_a_mark_for_its_second_half() {
        assert_eq!(last_part("a\u{1F600}b", 4, 3), "\u{1F600}b");
        assert_eq!(last_part("a\u{1F600}b", 4, 2), "\u{FFFD}b");
        assert_eq!(last_part("old text", 8, 8), "old text");
        assert_eq!(last_part("old text", 8, 9), "old text");
        let mut text = CountedText::from("a\u{1F600}b".to_owned());
        keep_last(&mut text, 2);
        assert_eq!(text.as_str(), "\u{FFFD}b");
        assert_eq!(text.units(), 2);
    }
}
