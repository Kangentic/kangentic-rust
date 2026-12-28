//! Dates and times, as `Intl.DateTimeFormat` writes them.
//!
//! `icu4x` has its own idea of a medium date. Against Electron it wrote 568 of 2,288 dates another
//! way. So the patterns here are Electron's own, taken apart by `fixtures/record-electron.mjs`.

use std::fmt::Write as _;

use jiff::civil::DateTime;

use crate::Locale;
use crate::browser_data::DATES;

/// Every set of options the app formats a date with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateForm {
    /// `Jan 2, 2026, 3:04:05 AM`: `{ dateStyle: 'medium', timeStyle: 'medium' }`.
    MediumDateTime,
    /// `1/2/26, 3:04 AM`: `{ dateStyle: 'short', timeStyle: 'short' }`.
    ShortDateTime,
    /// `Jan 2, 2026`, in some languages in digits: `{ dateStyle: 'medium' }`.
    MediumDate,
    /// `3:04:05 AM`: `{ timeStyle: 'medium' }`.
    MediumTime,
    /// `3:04 AM`: `{ timeStyle: 'short' }`.
    ShortTime,
    /// `1/2/2026`: no options.
    NumericDate,
    /// `Jan 2`: `{ month: 'short', day: 'numeric' }`.
    MonthDay,
    /// `Jan 2, 2026`: `{ year: 'numeric', month: 'short', day: 'numeric' }`.
    YearMonthDay,
    /// `Jan 2, 3:04 AM`: the month and day with `{ hour: 'numeric', minute: '2-digit' }`.
    MonthDayTime,
    /// `Jan 2, 2026, 3:04 AM`: the same with the year.
    YearMonthDayTime,
    /// `Fri, Jan 2`: `{ weekday: 'short', month: 'short', day: 'numeric' }`.
    WeekdayMonthDay,
    /// `Jan 2026`: `{ year: 'numeric', month: 'short' }`.
    YearMonth,
    /// `Jan`: `{ month: 'short' }`.
    Month,
    /// `03:04 AM`: `{ hour: '2-digit', minute: '2-digit' }`.
    TwoDigitTime,
    /// `Jan 2, 2026, 03:04 AM`: the year, month and day with `{ hour: '2-digit', minute: '2-digit' }`.
    YearMonthDayTwoDigitTime,
}

/// One form in one language. The name lists are empty where the pattern does not use them.
pub(crate) struct DatePattern {
    pub(crate) pattern: &'static str,
    pub(crate) months: &'static [&'static str],
    /// From Sunday.
    pub(crate) weekdays: &'static [&'static str],
    /// By hour, because Traditional Chinese has more than two.
    pub(crate) day_periods: &'static [&'static str],
}

/// Writes a moment, given as the date and time on the reader's own clock.
#[must_use]
pub fn format_date(locale: Locale, form: DateForm, moment: DateTime) -> String {
    let DatePattern {
        pattern,
        months,
        weekdays,
        day_periods,
    } = &DATES[locale as usize][form as usize];
    let name = |names: &[&'static str], index: i8| {
        usize::try_from(index)
            .ok()
            .and_then(|index| names.get(index))
            .copied()
            .unwrap_or_default()
    };
    let twelve = match moment.hour() % 12 {
        0 => 12,
        hour => hour,
    };
    let mut written = String::with_capacity(pattern.len());
    let mut rest = *pattern;
    while let Some((before, field_and_rest)) = rest.split_once('{') {
        let (field, after) = field_and_rest
            .split_once('}')
            .unwrap_or((field_and_rest, ""));
        written.push_str(before);
        rest = after;
        // Writing to a `String` cannot fail.
        let _ = match field {
            "y" => write!(written, "{}", moment.year()),
            "yy" => write!(written, "{:02}", moment.year().rem_euclid(100)),
            "M" => write!(written, "{}", moment.month()),
            "MM" => write!(written, "{:02}", moment.month()),
            "MMM" => written.write_str(name(months, moment.month() - 1)),
            "d" => write!(written, "{}", moment.day()),
            "dd" => write!(written, "{:02}", moment.day()),
            "E" => written.write_str(name(
                weekdays,
                moment.date().weekday().to_sunday_zero_offset(),
            )),
            "H" => write!(written, "{}", moment.hour()),
            "HH" => write!(written, "{:02}", moment.hour()),
            "h" => write!(written, "{twelve}"),
            "hh" => write!(written, "{twelve:02}"),
            "mm" => write!(written, "{:02}", moment.minute()),
            "ss" => write!(written, "{:02}", moment.second()),
            "a" => written.write_str(name(day_periods, moment.hour())),
            // The tables have no other field.
            _ => Ok(()),
        };
    }
    written.push_str(rest);
    written
}
