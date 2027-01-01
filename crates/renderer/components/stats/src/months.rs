//! The months the dashboard can show, on the reader's own calendar. The logic of `StatsCustomRangePicker.tsx`.

use jiff::civil::Date;
use kangentic_i18n::DateForm;
use kangentic_shared_types::{Number, UsageCustomWindow};
use kangentic_ui_hooks::format::datetime::LocalTime;

use super::dates;

/// How many months back the picker goes.
const MONTH_OPTION_COUNT: i32 = 24;

/// A month of a year. January is 0, as in the values of the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Month {
    year: i32,
    index: i32,
}

/// One entry of the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthOption {
    /// `2026-0` for January 2026.
    pub value: String,
    pub label: String,
}

impl Month {
    /// The month a moment is in.
    #[must_use]
    pub fn of(milliseconds: f64, local: &LocalTime) -> Option<Self> {
        let clock = dates::clock(milliseconds, local)?;
        Some(Self {
            year: clock.year().into(),
            index: i32::from(clock.month()) - 1,
        })
    }

    /// So many months later, or earlier for a count below zero.
    #[must_use]
    pub const fn plus(self, months: i32) -> Self {
        let months = self.year * 12 + self.index + months;
        Self {
            year: months.div_euclid(12),
            index: months.rem_euclid(12),
        }
    }

    #[must_use]
    pub fn value(self) -> String {
        format!("{}-{}", self.year, self.index)
    }

    /// Reads [`value`](Self::value).
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let (year, index) = value.rsplit_once('-')?;
        Some(Self {
            year: year.parse().ok()?,
            index: index.parse().ok()?,
        })
    }

    /// When it starts where the reader is.
    #[must_use]
    pub fn start_ms(self, local: &LocalTime) -> Option<f64> {
        let first = Date::new(
            self.year.try_into().ok()?,
            (self.index + 1).try_into().ok()?,
            1,
        )
        .ok()?;
        let start = first.to_datetime(jiff::civil::Time::midnight());
        // A midnight that a clock change skips or repeats is read as JavaScript reads it.
        let start = local.zone.to_ambiguous_timestamp(start).compatible().ok()?;
        Some(start.as_millisecond() as f64)
    }
}

fn month_label(milliseconds: f64, local: &LocalTime) -> String {
    dates::write(milliseconds, DateForm::YearMonth, local)
}

/// This month and the ones before it.
#[must_use]
pub fn build_month_options(local: &LocalTime) -> Vec<MonthOption> {
    let Some(this_month) = Month::of(local.now, local) else {
        return Vec::new();
    };
    let option = |months_back: i32| {
        let month = this_month.plus(-months_back);
        Some(MonthOption {
            value: month.value(),
            label: month_label(month.start_ms(local)?, local),
        })
    };
    (0..MONTH_OPTION_COUNT).filter_map(option).collect()
}

/// The last month of a window, which ends where the next one starts.
#[must_use]
pub fn last_month(custom_window: &UsageCustomWindow, local: &LocalTime) -> Option<Month> {
    Some(Month::of(custom_window.until_ms.get(), local)?.plus(-1))
}

/// `May 2026`, `May - Jul 2026` or `Nov 2025 - Jan 2026`
#[must_use]
pub fn custom_window_label(custom_window: &UsageCustomWindow, local: &LocalTime) -> String {
    let since = custom_window.since_ms.get();
    let last = last_month(custom_window, local);
    let last_start = last.and_then(|last| Some((last, last.start_ms(local)?)));
    let Some((last, last_start)) = last_start.filter(|(_, start)| *start > since) else {
        return month_label(since, local);
    };
    let is_one_year = Month::of(since, local).is_some_and(|first| first.year == last.year);
    let from = if is_one_year {
        dates::write(since, DateForm::Month, local)
    } else {
        month_label(since, local)
    };
    format!("{from} - {}", month_label(last_start, local))
}

/// From the start of the earlier month to the end of the later one, whichever was picked first.
#[must_use]
pub fn window_between(one: Month, other: Month, local: &LocalTime) -> Option<UsageCustomWindow> {
    Some(UsageCustomWindow {
        since_ms: Number::from(one.min(other).start_ms(local)?),
        until_ms: Number::from(one.max(other).plus(1).start_ms(local)?),
    })
}
