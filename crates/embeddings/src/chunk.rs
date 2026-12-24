//! What the records of every kind share: a list of texts as passages of the index.

use kangentic_search_index::query_text::estimate_tokens;
use kangentic_search_index::types::ChunkInput;
use kangentic_shared_types::Number;
use sha1::{Digest, Sha1};

/// The texts as passages in this order. `at` is when what they say was so.
pub(crate) fn passages(texts: Vec<String>, role: &str, at: Option<Number>) -> Vec<ChunkInput> {
    let passage = |(seq, text): (i64, String)| ChunkInput {
        seq,
        content_hash: sha1_hex(&text),
        token_estimate: i64::try_from(estimate_tokens(&text)).unwrap_or(i64::MAX),
        role: role.to_owned(),
        ts_start: at,
        ts_end: at,
        turn_uuid_start: None,
        turn_uuid_end: None,
        text,
    };
    (0..).zip(texts).map(passage).collect()
}

/// A passage is only embedded again when this changes.
pub(crate) fn sha1_hex(text: &str) -> String {
    Sha1::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `text.slice(start, start + size)` for each start, the next one `overlap` before the end of the last.
///
/// A cut through an emoji leaves half of it on each side. The hash and the index get U+FFFD for each half in
/// the original, so it is here from the start.
pub(crate) fn windows(text: &str, size: usize, overlap: usize) -> Vec<String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut windows = Vec::new();
    let mut start = 0;
    while start < units.len() {
        let end = units.len().min(start + size);
        windows.push(String::from_utf16_lossy(&units[start..end]));
        if end == units.len() {
            break;
        }
        start = end - overlap;
    }
    windows
}
