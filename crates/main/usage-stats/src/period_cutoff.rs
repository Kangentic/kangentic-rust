//! When a period of the usage page began.

use jiff::tz::TimeZone;
use kangentic_shared_types::UsageTimePeriod;

use kangentic_activity_tracking::local_time::{LocalTime, iso_text};

/// The local midnight the period began at, as ISO text: today, this week's Monday or the first of the
/// month. `None` for the live view and for all time, which have no such start.
///
/// `now_ms` is the computer's clock. The original reads it here even where its caller works with
/// another time.
#[must_use]
pub fn compute_period_cutoff(
    period: UsageTimePeriod,
    now_ms: f64,
    zone: &TimeZone,
) -> Option<String> {
    let now = LocalTime::new(now_ms, zone)?;
    let start_ms = match period {
        UsageTimePeriod::Live | UsageTimePeriod::All => return None,
        UsageTimePeriod::Today => now.day_plus(0),
        UsageTimePeriod::Week => now.day_plus(-now.days_from_monday()),
        UsageTimePeriod::Month => now.month_plus(0),
    };
    iso_text(start_ms).ok()
}
