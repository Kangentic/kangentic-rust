//! What JavaScript does to text and Rust does not.

/// `Number(text)`, for a decimal number.
pub(crate) fn number_of(text: &str) -> Option<f64> {
    let text = kangentic_shared_domain::js::trim(text);
    let is_decimal = |byte: u8| byte.is_ascii_digit() || b".+-eE".contains(&byte);
    text.parse().ok().filter(|_| text.bytes().all(is_decimal))
}

/// `text.slice(0, limit)`. Half an emoji at the cut is U+FFFD, which is what an agent or a server was sent for it.
pub(crate) fn first_units(text: &str, limit: usize) -> String {
    let kept: Vec<u16> = text.encode_utf16().take(limit).collect();
    String::from_utf16_lossy(&kept)
}

/// `text.slice(-limit)`, cut the same way.
pub(crate) fn last_units(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16_lossy(&units[units.len().saturating_sub(limit)..])
}
