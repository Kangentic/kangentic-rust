//! What the records of every kind share: a list of texts as passages of the index.

use std::borrow::Cow;

use kangentic_retrieval_index::search::query_text::estimate_tokens;
use kangentic_retrieval_index::types::ChunkInput;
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
    let digit = |half: u8| {
        char::from(if half < 10 {
            b'0' + half
        } else {
            b'a' - 10 + half
        })
    };
    let mut digits = String::with_capacity(40);
    for byte in Sha1::digest(text) {
        digits.push(digit(byte >> 4));
        digits.push(digit(byte & 0x0f));
    }
    digits
}

/// `text.slice(start, start + size)` for each start, the next one `overlap` before the end of the last.
///
/// A cut through an emoji leaves half of it on each side. The hash and the index get U+FFFD for each half in
/// the original, so it is here from the start.
pub(crate) fn windows(text: &str, size: usize, overlap: usize) -> Vec<Cow<'_, str>> {
    if text.is_ascii() {
        // A byte is a unit then.
        return cuts(text.len(), size, overlap)
            .map(|(start, end)| text[start..end].into())
            .collect();
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    cuts(units.len(), size, overlap)
        .map(|(start, end)| String::from_utf16_lossy(&units[start..end]).into())
        .collect()
}

/// Where each window starts and ends in a text of this length.
fn cuts(length: usize, size: usize, overlap: usize) -> impl Iterator<Item = (usize, usize)> {
    let end_of = move |start: usize| length.min(start + size);
    let first = (length > 0).then(|| (0, end_of(0)));
    std::iter::successors(first, move |(_, end)| {
        (*end < length).then(|| {
            let start = end - overlap;
            (start, end_of(start))
        })
    })
}
