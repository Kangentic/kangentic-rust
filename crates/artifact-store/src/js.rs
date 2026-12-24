//! JavaScript's own functions that no crate below has yet.

use std::borrow::Cow;
use std::fmt::Write;

use indexmap::IndexMap;
use kangentic_shared_domain::js::{first_units, length, trim};
use serde::{Deserialize, Deserializer};

/// `encodeURI(text)`
#[must_use]
pub(crate) fn encode_uri(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b";,/?:@&=+$-_.!~*'()#".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// `text.replace(/[^...]/g, "_")` for a class of what stays. A character of two UTF-16 units becomes two marks.
#[must_use]
pub(crate) fn replace_units(text: &str, stays: impl Fn(char) -> bool) -> String {
    let mut replaced = String::with_capacity(text.len());
    for character in text.chars() {
        if stays(character) {
            replaced.push(character);
        } else {
            replaced.extend(std::iter::repeat_n('_', character.len_utf16()));
        }
    }
    replaced
}

/// `text.slice(0, units)` as it is written to a file, where half of a character becomes U+FFFD.
#[must_use]
pub(crate) fn cut(text: &str, units: usize) -> Cow<'_, str> {
    let kept = first_units(text, units);
    if kept.len() < text.len() && length(kept) < units {
        return Cow::Owned(format!("{kept}\u{FFFD}"));
    }
    Cow::Borrowed(kept)
}

/// `Number(text)`. `None` for `NaN`.
#[must_use]
pub(crate) fn to_number(text: &str) -> Option<f64> {
    let text = trim(text);
    if text.is_empty() {
        return Some(0.0);
    }
    for (prefixes, radix) in [(["0x", "0X"], 16), (["0o", "0O"], 8), (["0b", "0B"], 2)] {
        if let Some(digits) = prefixes.iter().find_map(|prefix| text.strip_prefix(prefix)) {
            if digits.is_empty() {
                return None;
            }
            return digits.chars().try_fold(0.0, |number, digit| {
                Some(number * f64::from(radix) + f64::from(digit.to_digit(radix)?))
            });
        }
    }
    match text {
        "Infinity" | "+Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        // Rust also reads "inf" and "nan", which JavaScript does not.
        _ if text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'+' | b'-' | b'e' | b'E')) =>
        {
            text.parse().ok()
        }
        _ => None,
    }
}

/// `count.toLocaleString("en-US")` for a whole number.
#[must_use]
pub(crate) fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut written = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            written.push(',');
        }
        written.push(digit);
    }
    written
}

/// Puts the keys in the order a JavaScript object has them: whole numbers first.
pub(crate) fn in_object_order<T>(members: &mut IndexMap<String, T>) {
    let index = |key: &str| {
        key.parse::<u32>()
            .ok()
            .filter(|index| *index != u32::MAX && index.to_string() == key)
    };
    // Stable, so the others stay as they were added.
    members.sort_by_cached_key(|key, _| index(key).map_or((1, 0), |index| (0, index)));
}

/// A field that may be `null`, and may not be missing.
pub(crate) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    from: D,
) -> std::result::Result<Option<T>, D::Error> {
    Option::deserialize(from)
}
