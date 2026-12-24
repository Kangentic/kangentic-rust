//! JavaScript's `Date`, as far as the usage totals need it: local days and hours, and ISO text.
//!
//! A moment is an `f64` of milliseconds since 1970, and `NaN` is an invalid `Date`. Moments before the
//! year -9999 or after the year 9999 are invalid here, where JavaScript goes on to the year 275760.

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

/// What `toISOString()` throws for an invalid `Date`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Invalid time value")]
pub struct InvalidTime;

fn timestamp(epoch_ms: f64) -> Option<Timestamp> {
    if !epoch_ms.is_finite() || epoch_ms.abs() > 8.64e15 {
        return None;
    }
    #[expect(clippy::cast_possible_truncation, reason = "a Date drops the fraction too")]
    Timestamp::from_millisecond(epoch_ms as i64).ok()
}

#[expect(clippy::cast_precision_loss, reason = "a moment is within 2^53")]
fn epoch_ms(moment: Timestamp) -> f64 {
    moment.as_millisecond() as f64
}

/// `new Date(epochMs).toISOString()`.
///
/// # Errors
/// When the moment is not a valid `Date`.
pub fn iso_text(epoch_ms: f64) -> Result<String, InvalidTime> {
    let moment = timestamp(epoch_ms).ok_or(InvalidTime)?;
    let moment = TimeZone::UTC.to_datetime(moment);
    let year = moment.year();
    let year = if year < 0 {
        format!("-{:06}", year.unsigned_abs())
    } else {
        format!("{year:04}")
    };
    Ok(format!("{year}{}", moment.strftime("-%m-%dT%H:%M:%S%.3fZ")))
}

/// `Date.parse(text)`, for a date, or a date and a time, as a database row holds it. A time with no zone is
/// local, a date alone is UTC, and any other text is `NaN`. JavaScript reads more forms than these.
#[must_use]
pub fn parse_date(text: &str, zone: &TimeZone) -> f64 {
    let read = || -> Option<f64> {
        if let Ok(moment) = text.parse::<Timestamp>() {
            return Some(epoch_ms(moment));
        }
        if text.len() == "2026-01-01".len() {
            let date: Date = text.parse().ok()?;
            return Some(local_moment(date.at(0, 0, 0, 0), &TimeZone::UTC));
        }
        Some(local_moment(text.parse().ok()?, zone))
    };
    read().unwrap_or(f64::NAN)
}

/// A clock change skips an hour or has it twice. JavaScript then takes the offset from before the change
/// for the first, and the earlier of the two moments for the second, and so does jiff.
fn local_moment(local: DateTime, zone: &TimeZone) -> f64 {
    zone.to_ambiguous_timestamp(local)
        .compatible()
        .map_or(f64::NAN, epoch_ms)
}

/// A `Date` in local time: `getFullYear()`, `getMonth()`, `getDate()`, `getHours()`.
#[derive(Debug, Clone)]
pub struct LocalTime {
    start_of_hour: DateTime,
    zone: TimeZone,
}

impl LocalTime {
    /// The moment in `zone`, or `None` for an invalid `Date`.
    #[must_use]
    pub fn new(epoch_ms: f64, zone: &TimeZone) -> Option<Self> {
        let local = zone.to_datetime(timestamp(epoch_ms)?);
        Some(Self {
            start_of_hour: local.date().at(local.hour(), 0, 0, 0),
            zone: zone.clone(),
        })
    }

    /// How many days the week's Monday lies back.
    #[must_use]
    pub fn days_from_monday(&self) -> i64 {
        i64::from(self.start_of_hour.weekday().to_monday_zero_offset())
    }

    /// The hour `hours` after this one began: `new Date(year, month, day, hour + hours)`.
    #[must_use]
    pub fn hour_plus(&self, hours: i64) -> f64 {
        self.moment(self.start_of_hour.checked_add(hours.hours()).ok())
    }

    /// Midnight `days` after this day: `new Date(year, month, day + days)`.
    #[must_use]
    pub fn day_plus(&self, days: i64) -> f64 {
        self.moment(
            self.midnight(self.start_of_hour.date())
                .checked_add(days.days())
                .ok(),
        )
    }

    /// Midnight on the first of the month, `months` after this one: `new Date(year, month + months, 1)`.
    #[must_use]
    pub fn month_plus(&self, months: i64) -> f64 {
        let first = self.midnight(self.start_of_hour.date().first_of_month());
        self.moment(first.checked_add(months.months()).ok())
    }

    #[expect(clippy::unused_self, reason = "reads as a part of the calls above")]
    fn midnight(&self, date: Date) -> DateTime {
        date.at(0, 0, 0, 0)
    }

    fn moment(&self, local: Option<DateTime>) -> f64 {
        local.map_or(f64::NAN, |local| local_moment(local, &self.zone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invalid_date_is_nan_and_has_no_text() {
        for moment in [f64::NAN, f64::INFINITY, 9e15] {
            assert_eq!(iso_text(moment), Err(InvalidTime));
            assert!(LocalTime::new(moment, &TimeZone::UTC).is_none());
        }
        assert_eq!(InvalidTime.to_string(), "Invalid time value");
        assert!(parse_date("soon", &TimeZone::UTC).is_nan());
    }
}
