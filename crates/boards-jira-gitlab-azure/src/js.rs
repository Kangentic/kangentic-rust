//! What JavaScript does and Rust does not, beyond what `shared-domain` has.

use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use kangentic_boards_github_linear::error::{BoardError, DefectKind};
use kangentic_shared_domain::js;
use regex::Regex;

/// `new Date(0).toISOString()`
pub(crate) const EPOCH: &str = "1970-01-01T00:00:00.000Z";

/// JavaScript's `.`, which stops at every end of a line.
pub(crate) const ANY: &str = r"[^\n\r\u{2028}\u{2029}]";

/// `Number(text)`. `None` for `NaN`.
pub(crate) fn to_number(text: &str) -> Option<f64> {
    static DECIMAL: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$"));
    let text = js::trim(text);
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

/// `new Date(milliseconds).toISOString()`. `None` for a date past the last one JavaScript has.
///
/// `jiff` ends with the year 9999. The calendar repeats every 400 years, so another year is written as one
/// it knows.
pub(crate) fn to_iso_string(milliseconds: i64) -> Option<String> {
    const LAST_MS: u64 = 8_640_000_000_000_000;
    const CYCLE_MS: i64 = 146_097 * 24 * 60 * 60 * 1000;
    const YEAR_2000_MS: i64 = 946_684_800_000;
    if milliseconds.unsigned_abs() > LAST_MS {
        return None;
    }
    let cycles = (milliseconds - YEAR_2000_MS).div_euclid(CYCLE_MS);
    let written = js::to_iso_string(Timestamp::from_millisecond(milliseconds - cycles * CYCLE_MS).ok()?);
    let (year, rest) = written.split_at(4);
    Some(match year.parse::<i64>().ok()? + cycles * 400 {
        year @ 0..=9999 => format!("{year:04}{rest}"),
        year => format!("{year:+07}{rest}"),
    })
}

/// What `toISOString()` throws for a date that is none.
pub(crate) fn invalid_time() -> BoardError {
    BoardError::Defect {
        kind: DefectKind::Range,
        message: "Invalid time value".to_owned(),
    }
}

/// A pattern of the original, which is a constant.
pub(crate) fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    Regex::new(source).expect("a pattern in the source is valid")
}

/// Locks, also after a thread panicked while it held the lock.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
