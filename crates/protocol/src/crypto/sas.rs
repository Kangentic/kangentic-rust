//! The short code both screens show at the end of pairing.
//!
//! It stands for everything both sides said. Somebody in the middle who spoke to each side would leave
//! two different codes, and the person comparing the screens would see it.

use serde::Serialize;

use super::primitives::derive_labeled_key;

const EMOJI: [&str; 64] = [
    "🐶", "🐱", "🐭", "🐹", "🐰", "🦊", "🐻", "🐼", "🐨", "🐯", "🦁", "🐮", "🐷", "🐸", "🐵",
    "🐔", //
    "🐧", "🐦", "🦄", "🐴", "🐝", "🐢", "🐍", "🐙", "🦀", "🐳", "🐬", "🐠", "🦋", "🐌", "🐞",
    "🦂", //
    "🌵", "🌲", "🌸", "🍀", "🍎", "🍌", "🍉", "🍇", "🍓", "🍒", "🥑", "🌽", "🍕", "🍔", "🍩",
    "🎂", //
    "⚽", "🏀", "🎸", "🎲", "🎯", "🚗", "🚀", "⛵", "🚲", "⌛", "🔑", "💎", "🎈", "🎁", "🔔", "⭐",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortAuthenticationString {
    /// Six digits, with their leading zeros.
    pub digits: String,
    pub emoji: [&'static str; 5],
}

/// The code for a finished pairing's [`handshake_hash`](super::handshake::Handshake::handshake_hash).
#[must_use]
pub fn derive_short_authentication_string(handshake_hash: &[u8]) -> ShortAuthenticationString {
    let [first, second, third, fourth, emoji @ ..]: [u8; 9] =
        derive_labeled_key(handshake_hash, "kangentic-pairing-sas");
    let number = u32::from_be_bytes([first, second, third, fourth]) % 1_000_000;
    ShortAuthenticationString {
        digits: format!("{number:06}"),
        emoji: emoji.map(|byte| EMOJI[usize::from(byte) % EMOJI.len()]),
    }
}
