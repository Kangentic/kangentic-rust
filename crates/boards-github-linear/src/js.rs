//! What JavaScript does and Rust does not, beyond what `shared-domain` has.

use std::sync::LazyLock;

use base64::Engine as _;
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::{DecodePaddingMode, general_purpose::URL_SAFE_NO_PAD};
use jiff::Timestamp;
use kangentic_shared_domain::js;
pub(crate) use kangentic_shared_domain::js::{
    SPACE, decode_uri_component, encode_uri_component, is_space, length, parse_int, trim,
};
use regex::Regex;

use crate::js_date::{CYCLE_MS, LAST_MS};

/// JavaScript's `\S`.
pub(crate) const NOT_SPACE: &str =
    r"[^\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";

/// `Number(text)`. `None` for `NaN`.
pub(crate) fn to_number(text: &str) -> Option<f64> {
    static DECIMAL: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$"));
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
        _ if DECIMAL.is_match(text) => text.parse().ok(),
        _ => None,
    }
}

/// `new Date(milliseconds).toISOString()`. `None` past the last date there is.
pub(crate) fn to_iso_string(milliseconds: i64) -> Option<String> {
    const YEAR_2000_MS: i64 = 946_684_800_000;
    if milliseconds.abs() > LAST_MS {
        return None;
    }
    // Read in the years 2000 to 2399, because `Timestamp` ends before JavaScript does.
    let cycles = (milliseconds - YEAR_2000_MS).div_euclid(CYCLE_MS);
    let written = js::to_iso_string(Timestamp::from_millisecond(milliseconds - cycles * CYCLE_MS).ok()?);
    let (year, rest) = written.split_at(4);
    let year = year.parse::<i64>().ok()? + cycles * 400;
    Some(match year {
        0..=9999 => format!("{year:04}{rest}"),
        _ => format!("{year:+07}{rest}"),
    })
}

/// `Buffer.from(text, 'base64')`: either alphabet, up to the first `=`, passing over anything else.
pub(crate) fn decode_base64(text: &str) -> Vec<u8> {
    let mut digits: String = text
        .chars()
        .take_while(|character| *character != '=')
        .filter_map(|character| match character {
            '-' => Some('+'),
            '_' => Some('/'),
            '+' | '/' => Some(character),
            _ if character.is_ascii_alphanumeric() => Some(character),
            _ => None,
        })
        .collect();
    if digits.len() % 4 == 1 {
        digits.pop();
    }
    FORGIVING.decode(digits).unwrap_or_default()
}

/// Bytes with no padding, whose last digit may carry bits that say nothing.
const FORGIVING: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// `bytes.toString('base64url')`
pub(crate) fn encode_base64_url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// A pattern of the original, which is a constant.
pub(crate) fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    Regex::new(source).expect("a pattern in the source is valid")
}
