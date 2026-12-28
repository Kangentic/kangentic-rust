//! JSON read and written the way the original's `JSON.parse` and `JSON.stringify` do.
//!
//! The original also checks at run time that a value is JSON. Here the type says so: a present
//! [`Value`] always is, and only a missing one is not.

use std::borrow::Cow;
use std::io;

use serde::Serialize;
use serde_json::Value;
use serde_json::ser::Formatter;

const REPLACEMENT_ESCAPE: &str = "\\ufffd";

/// Reads JSON text.
///
/// Half an emoji written as an escape becomes U+FFFD, since Rust text cannot hold it.
///
/// # Errors
/// When the text is not JSON. The wording is not the original's, which is its JavaScript engine's own.
/// Two things the original reads are refused: nesting past 128 levels, and a number too large for an
/// `f64`. `JSON.stringify` writes neither from what the app sends.
pub fn parse_json(text: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str(&replace_half_emoji_escapes(text))
}

/// Reads JSON from bytes as the original's `TextDecoder` does: a leading byte order mark is dropped, and
/// a bad byte becomes U+FFFD.
///
/// # Errors
/// As [`parse_json`].
pub fn parse_json_bytes(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    parse_json(&decode_text(bytes))
}

/// Bytes as text, the way `TextDecoder` reads them.
#[must_use]
pub fn decode_text(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
}

/// The value of the four hex digits of a `\uXXXX` escape at `at`, where the backslash is.
fn escaped_unit(bytes: &[u8], at: usize) -> Option<u32> {
    if bytes.get(at..at + 2)? != b"\\u" {
        return None;
    }
    let digits = bytes.get(at + 2..at + 6)?;
    digits.iter().try_fold(0, |unit, digit| {
        Some(unit * 16 + char::from(*digit).to_digit(16)?)
    })
}

fn replace_half_emoji_escapes(text: &str) -> Cow<'_, str> {
    if !text.contains("\\ud") && !text.contains("\\uD") {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut replaced = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'\\' {
            at += 1;
            continue;
        }
        match escaped_unit(bytes, at) {
            Some(0xD800..=0xDBFF)
                if matches!(escaped_unit(bytes, at + 6), Some(0xDC00..=0xDFFF)) =>
            {
                at += 12
            }
            Some(0xD800..=0xDFFF) => {
                replaced.push_str(&text[copied..at]);
                replaced.push_str(REPLACEMENT_ESCAPE);
                at += 6;
                copied = at;
            }
            Some(_) => at += 6,
            // Another escape. Its second byte can be a backslash, which starts nothing.
            None => at += 2,
        }
    }
    replaced.push_str(&text[copied..]);
    Cow::Owned(replaced)
}

/// Writes `value` as `JSON.stringify` does: no white space, members in order, and numbers in JavaScript's
/// own form, so `1.0` is `1`.
///
/// One difference is left. JavaScript moves a member whose name is a whole number to the front.
///
/// # Errors
/// When `value` does not serialize, which no type in this crate does.
pub fn to_json_bytes<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    let mut written = Vec::new();
    value.serialize(&mut serde_json::Serializer::with_formatter(
        &mut written,
        JavaScriptNumbers,
    ))?;
    Ok(written)
}

struct JavaScriptNumbers;

impl Formatter for JavaScriptNumbers {
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(javascript_number(value).as_bytes())
    }

    // Every number is an f64 in the original, so an integer past 2^53 is rounded.
    #[expect(clippy::cast_precision_loss, reason = "the original loses it too")]
    fn write_u64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: u64) -> io::Result<()> {
        writer.write_all(javascript_number(value as f64).as_bytes())
    }

    #[expect(clippy::cast_precision_loss, reason = "the original loses it too")]
    fn write_i64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: i64) -> io::Result<()> {
        writer.write_all(javascript_number(value as f64).as_bytes())
    }
}

/// A finite number as JavaScript writes it (`Number::toString` in the language standard). Both languages
/// pick the shortest digits that read back the same. They differ in when they use an exponent.
#[must_use]
pub fn javascript_number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits = mantissa.replace('.', "");
    let exponent: i32 = exponent.parse().unwrap_or(0);
    match (usize::try_from(exponent), usize::try_from(-exponent)) {
        (Ok(whole), _) if whole < 21 => {
            if digits.len() <= whole + 1 {
                format!("{sign}{digits:0<width$}", width = whole + 1)
            } else {
                format!("{sign}{}.{}", &digits[..=whole], &digits[whole + 1..])
            }
        }
        (_, Ok(zeros)) if (1..=6).contains(&zeros) => {
            format!("{sign}0.{}{digits}", "0".repeat(zeros - 1))
        }
        _ => {
            let direction = if exponent < 0 { "-" } else { "+" };
            format!("{sign}{mantissa}e{direction}{}", exponent.abs())
        }
    }
}
