//! What JavaScript does to text and Rust does not.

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
