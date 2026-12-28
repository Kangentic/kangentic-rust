//! Small cuts of a text.

/// The text without the byte order mark some Windows editors put before it.
#[must_use]
pub fn without_byte_order_mark(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// The first `max_chars` UTF-16 units of a text. An emoji the cut would split is left out whole. Below 0 is 0.
#[must_use]
pub fn slice_keeping_pairs(text: &str, max_chars: isize) -> &str {
    let units = usize::try_from(max_chars).unwrap_or(0);
    kangentic_shared_domain::js::first_units(text, units)
}
