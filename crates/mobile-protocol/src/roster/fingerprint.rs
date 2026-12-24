//! A public key as a few short groups a person can compare.

/// How many groups the app shows.
pub const FINGERPRINT_GROUPS: usize = 4;

/// The first `groups` groups of four characters, joined by a space.
///
/// The phone shows the same text, so the two screens can be held side by side. The case stays as it is,
/// the rest of the key is left out with no mark, and a short key gives empty groups at the end.
#[must_use]
pub fn format_key_fingerprint(public_key_hex: &str, groups: usize) -> String {
    let units: Vec<u16> = public_key_hex.encode_utf16().collect();
    let clusters: Vec<String> = (0..groups)
        .map(|index| {
            let start = units.len().min(index * 4);
            let end = units.len().min(index * 4 + 4);
            String::from_utf16_lossy(&units[start..end])
        })
        .collect();
    clusters.join(" ")
}
