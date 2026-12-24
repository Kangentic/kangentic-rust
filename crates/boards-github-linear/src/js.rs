//! What JavaScript does and Rust does not, where an answer here depends on it.
//!
//! `shared-domain` has most of this too, and is not on `main` yet. What it has goes once it is.

use std::sync::LazyLock;

use base64::Engine as _;
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::{DecodePaddingMode, general_purpose::URL_SAFE_NO_PAD};
use jiff::civil::Date;
use jiff::tz::{Offset, TimeZone};
use jiff::{Timestamp, ToSpan as _};
use regex::Regex;

/// JavaScript's `\s` as a character class.
pub(crate) const SPACE: &str =
    r"[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";

/// JavaScript's `\S`.
pub(crate) const NOT_SPACE: &str =
    r"[^\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";

pub(crate) const fn is_space(character: char) -> bool {
    matches!(
        character,
        '\t'..='\r'
            | ' '
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

/// `text.trim()`
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.length`
pub(crate) fn length(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// `Number.parseInt(text, 10)`. `None` for `NaN`.
pub(crate) fn parse_int(text: &str) -> Option<f64> {
    let text = text.trim_start_matches(is_space);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1.0, digits),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(digits.len());
    let number: f64 = digits[..end].parse().ok()?;
    Some(sign * number)
}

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

/// `Date.parse(text)`, as milliseconds since 1970. `None` for `NaN`.
///
/// It reads the forms the services here send: ISO 8601 with fewer digits or an offset without its colon,
/// and the date of an HTTP header. A time with no offset is one on the reader's own clock, `zone`.
/// JavaScript also reads forms such as `Aug 1 2026`, which nothing here is sent.
pub(crate) fn parse_date(text: &str, zone: &TimeZone) -> Option<i64> {
    static ISO: LazyLock<Regex> = LazyLock::new(|| {
        pattern(concat!(
            r"^([0-9]{4})(?:-(0[1-9]|1[0-2])(?:-(0[1-9]|[12][0-9]|3[01]))?)?",
            r"(?:[T ]([01][0-9]|2[0-4]):([0-5][0-9])(?::([0-5][0-9])(?:\.([0-9]+))?)?",
            r"(?:(Z)|([+-])([01][0-9]|2[0-3]):?([0-5][0-9]))?)?$",
        ))
    });
    let Some(parts) = ISO.captures(text) else {
        return jiff::fmt::rfc2822::parse(text)
            .ok()
            .map(|moment| moment.timestamp().as_millisecond());
    };
    let number = |group: usize, missing: i64| {
        parts
            .get(group)
            .map_or(Some(missing), |part| part.as_str().parse::<i64>().ok())
    };
    let (hour, minute, second) = (number(4, 0)?, number(5, 0)?, number(6, 0)?);
    // Milliseconds are the most JavaScript keeps.
    let fraction = parts.get(7).map_or("", |part| part.as_str());
    let millisecond: i64 = format!("{:0<3}", &fraction[..fraction.len().min(3)])
        .parse()
        .ok()?;
    if hour == 24 && (minute != 0 || second != 0 || fraction.bytes().any(|digit| digit != b'0')) {
        return None;
    }
    let first_of_month = Date::new(number(1, 0)?.try_into().ok()?, number(2, 1)?.try_into().ok()?, 1).ok()?;
    // Counted from the start of the month, because JavaScript reads 30 February as 2 March.
    let day = first_of_month.checked_add((number(3, 1)? - 1).days()).ok()?;
    let clock = day
        .at(0, 0, 0, 0)
        .checked_add(
            hour.hours()
                .minutes(minute)
                .seconds(second)
                .milliseconds(millisecond),
        )
        .ok()?;
    let has_time = parts.get(4).is_some();
    let moment = if let Some(sign) = parts.get(9) {
        let seconds = (number(10, 0)? * 60 + number(11, 0)?) * 60;
        let seconds = if sign.as_str() == "-" { -seconds } else { seconds };
        Offset::from_seconds(seconds.try_into().ok()?)
            .ok()?
            .to_timestamp(clock)
            .ok()?
    } else if parts.get(8).is_some() || !has_time {
        Offset::UTC.to_timestamp(clock).ok()?
    } else {
        zone.to_timestamp(clock).ok()?
    };
    Some(moment.as_millisecond())
}

/// `new Date(milliseconds).toISOString()`. `None` past the year 9999, which no service sends.
pub(crate) fn to_iso_string(milliseconds: i64) -> Option<String> {
    let moment = Timestamp::from_millisecond(milliseconds).ok()?;
    Some(format!("{moment:.3}"))
}

/// `encodeURIComponent(text)`
pub(crate) fn encode_uri_component(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// `decodeURIComponent(text)`. `None` where it throws.
pub(crate) fn decode_uri_component(text: &str) -> Option<String> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut parts = text.split('%');
    decoded.extend_from_slice(parts.next()?.as_bytes());
    for part in parts {
        let (digits, rest) = part.split_at_checked(2)?;
        // `from_str_radix` takes a sign.
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        decoded.push(u8::from_str_radix(digits, 16).ok()?);
        decoded.extend_from_slice(rest.as_bytes());
    }
    String::from_utf8(decoded).ok()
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
