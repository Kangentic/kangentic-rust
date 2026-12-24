//! Where a terminal's output may be cut without leaving half an escape code at the start.

use std::ops::ControlFlow;

use kangentic_shared_domain::terminal::skip_truncated_string_sequence;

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

/// The last `keep` UTF-16 units of `text`, which has `units` of them, from a safe start on.
pub(super) fn keep_last(text: &str, units: usize, keep: usize) -> String {
    let mut to_skip = units.saturating_sub(keep);
    let mut characters = text.chars();
    let mut has_half = false;
    while to_skip > 0 {
        let Some(character) = characters.next() else { break };
        // JavaScript cuts an emoji in two and keeps its second half.
        has_half = character.len_utf16() > to_skip;
        to_skip = to_skip.saturating_sub(character.len_utf16());
    }
    let half = if has_half { "\u{FFFD}" } else { "" };
    let mut kept = format!("{half}{}", characters.as_str());
    kept.drain(..find_safe_start(&kept));
    kept
}
