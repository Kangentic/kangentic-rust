//! What JavaScript does and Rust does not, beyond what `shared-domain` has.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::Timestamp;
use kangentic_shared_domain::js;
pub use kangentic_shared_domain::js::{
    SPACE, decode_uri_component, encode_uri_component, from_base64 as decode_base64, is_space,
    length, parse_int, to_number, trim,
};
use regex::Regex;

use crate::js_date::{CYCLE_MS, LAST_MS};

/// JavaScript's `\S`.
pub const NOT_SPACE: &str = r"[^\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";

/// `new Date(milliseconds).toISOString()`. `None` past the last date there is.
pub fn to_iso_string(milliseconds: i64) -> Option<String> {
    const YEAR_2000_MS: i64 = 946_684_800_000;
    if milliseconds.abs() > LAST_MS {
        return None;
    }
    // Read in the years 2000 to 2399, because `Timestamp` ends before JavaScript does.
    let cycles = (milliseconds - YEAR_2000_MS).div_euclid(CYCLE_MS);
    let written =
        js::to_iso_string(Timestamp::from_millisecond(milliseconds - cycles * CYCLE_MS).ok()?);
    let (year, rest) = written.split_at(4);
    let year = year.parse::<i64>().ok()? + cycles * 400;
    Some(match year {
        0..=9999 => format!("{year:04}{rest}"),
        _ => format!("{year:+07}{rest}"),
    })
}

/// `bytes.toString('base64url')`
pub fn encode_base64_url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// A pattern of the original, which is a constant.
pub fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    Regex::new(source).expect("a pattern in the source is valid")
}
