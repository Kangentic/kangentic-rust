//! How long something took and what it cost, as the screens write it.
//!
//! Every time is in milliseconds and is an `f64`, as in the original, because a difference of two clock
//! readings can be negative or not a number.

use kangentic_i18n::{Locale, format_decimals, t};
use kangentic_shared_types::Number;

use crate::js;

const SECOND_MS: f64 = 1000.0;
const MINUTE_MS: f64 = 60.0 * SECOND_MS;
const HOUR_MS: f64 = 60.0 * MINUTE_MS;
const DAY_MS: f64 = 24.0 * HOUR_MS;

/// `1h 30m`, `1m 30s` or `5s`, in the language of the app.
#[must_use]
pub fn format_duration(milliseconds: f64) -> String {
    let total_seconds = js::round(milliseconds / SECOND_MS);
    let hours = (total_seconds / 3600.0).floor();
    let minutes = ((total_seconds % 3600.0) / 60.0).floor();
    let seconds = total_seconds % 60.0;
    if hours > 0.0 {
        t!("{hours}h {minutes}m", hours = hours, minutes = minutes)
    } else if minutes > 0.0 {
        t!(
            "{minutes}m {seconds}s",
            minutes = minutes,
            seconds = seconds
        )
    } else {
        t!("{seconds}s", seconds = seconds)
    }
}

/// The largest unit alone, `5m`, or `None` under a minute.
#[must_use]
pub fn format_coarse_duration(milliseconds: f64) -> Option<String> {
    if milliseconds.is_nan() || milliseconds < MINUTE_MS {
        return None;
    }
    Some(if milliseconds < HOUR_MS {
        t!("{minutes}m", minutes = (milliseconds / MINUTE_MS).floor())
    } else if milliseconds < DAY_MS {
        t!("{hours}h", hours = (milliseconds / HOUR_MS).floor())
    } else {
        t!("{days}d", days = (milliseconds / DAY_MS).floor())
    })
}

/// The two largest units, `9d 9h`, without the second when it is zero. The same in every language.
#[must_use]
pub fn format_span(milliseconds: f64) -> String {
    let total_seconds = js::max(0.0, js::round(milliseconds / SECOND_MS));
    let days = (total_seconds / 86_400.0).floor();
    let hours = ((total_seconds % 86_400.0) / 3600.0).floor();
    let minutes = ((total_seconds % 3600.0) / 60.0).floor();
    let seconds = total_seconds % 60.0;
    let pair = |first: f64, first_unit: char, second: f64, second_unit: char| {
        let first = format!("{}{first_unit}", Number::new(first));
        if second > 0.0 {
            format!("{first} {}{second_unit}", Number::new(second))
        } else {
            first
        }
    };
    if days > 0.0 {
        pair(days, 'd', hours, 'h')
    } else if hours > 0.0 {
        pair(hours, 'h', minutes, 'm')
    } else if minutes > 0.0 {
        pair(minutes, 'm', seconds, 's')
    } else {
        format!("{}s", Number::new(seconds))
    }
}

/// [`format_span`], rounded to minutes from a minute up and to hours from a day up.
#[must_use]
pub fn format_span_compact(milliseconds: f64) -> String {
    let rounded = if milliseconds >= DAY_MS {
        js::round(milliseconds / HOUR_MS) * HOUR_MS
    } else if milliseconds >= MINUTE_MS {
        js::round(milliseconds / MINUTE_MS) * MINUTE_MS
    } else {
        milliseconds
    };
    format_span(rounded)
}

/// How long one call took: `2.4s` under a minute, then [`format_span`].
#[must_use]
pub fn format_call_duration(milliseconds: f64) -> String {
    let tenths = js::round(milliseconds / 100.0);
    if tenths < 600.0 {
        format!("{}s", js::to_fixed_1(tenths / 10.0))
    } else {
        format_span(milliseconds)
    }
}

/// `$1,495.17`. The same in every language.
#[must_use]
pub fn format_cost(usd: f64) -> String {
    if !usd.is_finite() || usd <= 0.0 {
        "$0.00".to_owned()
    } else if usd < 0.01 {
        "<$0.01".to_owned()
    } else {
        format!("${}", format_decimals(Locale::En, usd, 2, 2))
    }
}
