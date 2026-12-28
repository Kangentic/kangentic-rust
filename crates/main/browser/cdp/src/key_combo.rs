//! The key chords an agent can press, parsed with no page in reach.
//!
//! A module of its own so a caller can refuse a chord it cannot parse before it touches the page: the
//! keypress tool clicks its selector first, and a typo in the keys must not cost the user a stray click.

use serde::Serialize;

use crate::js;

pub const ALT: u8 = 1;
pub const CTRL: u8 = 2;
pub const META: u8 = 4;
pub const SHIFT: u8 = 8;

/// The modifiers a chord can name, with the bit Chromium gives each. `Cmd` is another name for `Meta`.
const MODIFIER_FLAGS: [(&str, u8); 5] = [
    ("Alt", ALT),
    ("Ctrl", CTRL),
    ("Meta", META),
    ("Shift", SHIFT),
    ("Cmd", META),
];

/// A named key, and the text it produces when it produces any.
///
/// Only Enter has text. Space has none on purpose: carrying `" "` would scroll the page, which would
/// break the tool's promise that a key's own browser action is not performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SpecialKey {
    pub code: &'static str,
    pub key: &'static str,
    pub vk: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<&'static str>,
}

const fn named(code: &'static str, vk: u32) -> SpecialKey {
    SpecialKey {
        code,
        key: code,
        vk,
        text: None,
    }
}

/// The page-navigation keys deliver the key to the page and do not scroll it: two `PageDown`s on a
/// focused document left it where it was. They serve a page that handles the keys itself.
const SPECIAL_KEYS: [SpecialKey; 14] = [
    SpecialKey {
        text: Some("\r"),
        ..named("Enter", 13)
    },
    named("Escape", 27),
    named("Tab", 9),
    named("Backspace", 8),
    named("ArrowUp", 38),
    named("ArrowDown", 40),
    named("ArrowLeft", 37),
    named("ArrowRight", 39),
    SpecialKey {
        key: " ",
        ..named("Space", 32)
    },
    named("PageUp", 33),
    named("PageDown", 34),
    named("End", 35),
    named("Home", 36),
    named("Delete", 46),
];

/// The physical key behind a character: the UI Events `code`, and the Windows virtual-key code
/// Chromium reports as `keyCode`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct KeyIdentity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vk: Option<u32>,
}

/// The keys a US keyboard types punctuation with, by the character without Shift. xterm reads
/// `keyCode`, and a page that matches a key by its place reads `code`, so both name the real key.
fn us_punctuation_key(character: &str) -> Option<(&'static str, u32)> {
    Some(match character {
        "`" => ("Backquote", 192),
        "-" => ("Minus", 189),
        "=" => ("Equal", 187),
        "[" => ("BracketLeft", 219),
        "]" => ("BracketRight", 221),
        "\\" => ("Backslash", 220),
        ";" => ("Semicolon", 186),
        "'" => ("Quote", 222),
        "," => ("Comma", 188),
        "." => ("Period", 190),
        "/" => ("Slash", 191),
        _ => return None,
    })
}

/// The only character of `text`, when it has exactly one.
fn single(text: &str) -> Option<char> {
    let mut characters = text.chars();
    let first = characters.next()?;
    characters.next().is_none().then_some(first)
}

/// The physical key a chord's character names: `KeyV` and 86 for `v`, `Digit1` and 49 for `1`.
///
/// A character with no key of its own on a US keyboard (a shifted symbol, text outside Latin) gets
/// neither value. An invented `code` is one no keyboard sends, and a character code used as a
/// virtual-key code lands on a navigation key below 48: `Ctrl+(` pressed Down.
#[must_use]
pub fn chord_key_identity(character: &str) -> KeyIdentity {
    let upper = character.to_uppercase();
    if let Some(letter) = single(&upper).filter(char::is_ascii_uppercase) {
        return KeyIdentity {
            code: Some(format!("Key{letter}")),
            vk: Some(u32::from(letter)),
        };
    }
    if let Some(digit) = single(character).filter(char::is_ascii_digit) {
        return KeyIdentity {
            code: Some(format!("Digit{digit}")),
            vk: Some(u32::from(digit)),
        };
    }
    us_punctuation_key(character).map_or_else(KeyIdentity::default, |(code, vk)| KeyIdentity {
        code: Some(code.to_owned()),
        vk: Some(vk),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedKeyCombo {
    pub target: String,
    pub modifier_flags: u8,
    pub special: Option<SpecialKey>,
}

/// Reads a chord like `Ctrl+Shift+P`, or answers `None` for one that cannot be sent: an unknown
/// modifier, or a last part that is neither a named key nor one character.
#[must_use]
pub fn parse_key_combo(combo: &str) -> Option<ParsedKeyCombo> {
    let mut parts: Vec<&str> = combo.split('+').map(js::trim).collect();
    let target = parts.pop()?;
    let mut modifier_flags = 0;
    for modifier in parts {
        let (_, flag) = MODIFIER_FLAGS.iter().find(|(name, _)| *name == modifier)?;
        modifier_flags |= flag;
    }
    let special = SPECIAL_KEYS
        .iter()
        // Every key is named by its `code`, Space included.
        .find(|special| special.code == target)
        .copied();
    if special.is_none() && js::length(target) != 1 {
        return None;
    }
    Some(ParsedKeyCombo {
        target: target.to_owned(),
        modifier_flags,
        special,
    })
}
