//! Narrows a search to what changed lately: `jql.ts`.

use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_shared_domain::js::{parse_date, trim};
use regex::Regex;

use crate::js::{ANY, pattern};

/// How far back a search goes again, for changes that came while the last one ran.
const SINCE_OVERLAP_MS: i64 = 5 * 60 * 1000;

/// `splitOrderBy`: the condition of a search, and its `ORDER BY`.
pub(super) fn split_order_by(jql: &str) -> (&str, &str) {
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| pattern(&format!(r#""(?:[^"\\]|\\{ANY})*"|'(?:[^'\\]|\\{ANY})*'"#)));
    static ORDER_BY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?-u:\b)(?i-u:ORDER)[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]+(?i-u:BY)(?-u:\b)",
        )
    });
    // The words count only outside quotes. The mask keeps every other place where it was.
    let masked = QUOTED.replace_all(jql, |quoted: &regex::Captures<'_>| "x".repeat(quoted[0].len()));
    match ORDER_BY.find(&masked) {
        Some(found) => (trim(&jql[..found.start()]), trim(&jql[found.start()..])),
        None => (trim(jql), ""),
    }
}

/// `formatJqlInstant`: a moment as Jira reads it, in the user's zone. UTC when nobody knows the zone.
fn format_instant(instant: Timestamp, zone: Option<&str>) -> String {
    let zone = zone.filter(|zone| !zone.is_empty()).unwrap_or("UTC");
    let zone = TimeZone::get(zone).unwrap_or(TimeZone::UTC);
    zone.to_datetime(instant).strftime("%Y/%m/%d %H:%M").to_string()
}

/// `withUpdatedSince`
pub(super) fn with_updated_since(jql: &str, since: Option<&str>, zone: Option<&str>) -> String {
    // The app writes the moment in UTC.
    let since = since.and_then(|since| parse_date(since, &TimeZone::UTC));
    let since = since.and_then(|since| Timestamp::from_millisecond(since - SINCE_OVERLAP_MS).ok());
    let Some(since) = since else {
        return jql.to_owned();
    };
    let clause = format!("updated >= \"{}\"", format_instant(since, zone));
    let (condition, order_by) = split_order_by(jql);
    let narrowed = if condition.is_empty() {
        clause
    } else {
        format!("({condition}) AND {clause}")
    };
    if order_by.is_empty() {
        narrowed
    } else {
        format!("{narrowed} {order_by}")
    }
}
