//! Dates and times as the user reads them: `lib/datetime.ts`.

use std::cell::RefCell;
use std::collections::HashSet;

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Unit};
use kangentic_i18n::{
    DateForm, Locale, RelativeStyle, RelativeUnit, format_date, format_relative_time, language, msg,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use kangentic_ui_utils_board::format::format_session::format_duration;

const SECOND_MS: f64 = 1000.0;
const MINUTE_MS: f64 = 60.0 * SECOND_MS;
const HOUR_MS: f64 = 60.0 * MINUTE_MS;
const DAY_MS: f64 = 24.0 * HOUR_MS;
/// The furthest a JavaScript `Date` goes from 1970, either way.
const LAST_DATE_MS: f64 = 8.64e15;

/// The largest first.
const RELATIVE_UNITS: [(RelativeUnit, f64); 7] = [
    (RelativeUnit::Year, 365.0 * DAY_MS),
    (RelativeUnit::Month, 30.0 * DAY_MS),
    (RelativeUnit::Week, 7.0 * DAY_MS),
    (RelativeUnit::Day, DAY_MS),
    (RelativeUnit::Hour, HOUR_MS),
    (RelativeUnit::Minute, MINUTE_MS),
    (RelativeUnit::Second, SECOND_MS),
];

/// A moment as the app's data has it: a text, or milliseconds since 1970. It can be missing or unreadable,
/// and then it shows as an empty text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moment<'a> {
    Text(&'a str),
    Milliseconds(f64),
    Missing,
}

impl<'a> From<&'a str> for Moment<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text)
    }
}

impl<'a> From<&'a String> for Moment<'a> {
    fn from(text: &'a String) -> Self {
        Self::Text(text)
    }
}

impl From<f64> for Moment<'_> {
    fn from(milliseconds: f64) -> Self {
        Self::Milliseconds(milliseconds)
    }
}

impl From<i64> for Moment<'_> {
    fn from(milliseconds: i64) -> Self {
        Self::Milliseconds(milliseconds as f64)
    }
}

impl From<Number> for Moment<'_> {
    fn from(milliseconds: Number) -> Self {
        Self::Milliseconds(milliseconds.get())
    }
}

impl<'a, T: Into<Moment<'a>>> From<Option<T>> for Moment<'a> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Missing, Into::into)
    }
}

/// How long a page goes by the last answer.
const ZONE_HOLDS_MS: f64 = 10.0 * SECOND_MS;

/// `jiff` keeps the answer for five minutes, but in a page it has no steady clock and asks each time. The browser then
/// builds a formatter of dates for it. This is no state of a screen: when it is emptied, the next caller asks again.
fn zone_of_the_computer() -> TimeZone {
    thread_local! {
        static LAST: RefCell<Option<(f64, TimeZone)>> = const { RefCell::new(None) };
    }
    if !cfg!(target_family = "wasm") {
        return TimeZone::system();
    }
    let now = Timestamp::now().as_millisecond() as f64;
    LAST.with_borrow_mut(|last| {
        // The clock can have been set back.
        let holds =
            |(asked, _): &&mut (f64, TimeZone)| (0.0..ZONE_HOLDS_MS).contains(&(now - *asked));
        if let Some((_, zone)) = last.as_mut().filter(holds) {
            return zone.clone();
        }
        last.insert((now, TimeZone::system())).1.clone()
    })
}

/// The time, where the reader is, and the language they read.
///
/// Make one where the text is drawn, and keep none: the time moves on, and the language can change.
#[derive(Debug, Clone)]
pub struct LocalTime {
    /// Milliseconds since 1970.
    pub now: f64,
    pub zone: TimeZone,
    pub locale: Locale,
}

impl LocalTime {
    /// The computer's own time and zone, in the app's language.
    #[must_use]
    pub fn now() -> Self {
        Self::at(Timestamp::now().as_millisecond() as f64)
    }

    /// The same at another time, for a text that several places show for one moment.
    #[must_use]
    pub fn at(now: f64) -> Self {
        Self {
            now,
            zone: zone_of_the_computer(),
            locale: language(),
        }
    }

    /// Milliseconds since 1970, or `None` for a moment that cannot be read.
    fn milliseconds(&self, moment: Moment<'_>) -> Option<f64> {
        match moment {
            Moment::Text(text) => js::parse_date(text, &self.zone).map(|time| time as f64),
            // A `Date` drops what is less than a millisecond.
            Moment::Milliseconds(time) if time.abs() <= LAST_DATE_MS => Some(time.trunc()),
            Moment::Milliseconds(_) | Moment::Missing => None,
        }
    }

    /// The moment on the reader's own clock.
    fn clock(&self, milliseconds: f64) -> Option<DateTime> {
        let moment = Timestamp::from_millisecond(milliseconds as i64).ok()?;
        Some(self.zone.to_datetime(moment))
    }

    fn read(&self, moment: Moment<'_>) -> Option<DateTime> {
        self.clock(self.milliseconds(moment)?)
    }

    fn format(&self, moment: Moment<'_>, form: DateForm) -> String {
        self.read(moment)
            .map_or_else(String::new, |clock| format_date(self.locale, form, clock))
    }

    fn relative(&self, style: RelativeStyle, count: f64, unit: RelativeUnit) -> String {
        format_relative_time(self.locale, style, count as i64, unit)
    }

    /// `Jan 2, 2026, 3:04:05 AM`
    #[must_use]
    pub fn format_date_time<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format(moment.into(), DateForm::MediumDateTime)
    }

    /// `1/2/26, 3:04 AM`
    #[must_use]
    pub fn format_short_date_time<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format(moment.into(), DateForm::ShortDateTime)
    }

    /// `Jan 2, 3:04 AM`, with the year when it is another one than now.
    #[must_use]
    pub fn format_month_day_time<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format_month_day_as(
            moment.into(),
            DateForm::MonthDayTime,
            DateForm::YearMonthDayTime,
        )
    }

    /// `Jan 2`, with the year when it is another one than now.
    #[must_use]
    pub fn format_month_day<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format_month_day_as(moment.into(), DateForm::MonthDay, DateForm::YearMonthDay)
    }

    fn format_month_day_as(
        &self,
        moment: Moment<'_>,
        this_year: DateForm,
        other_year: DateForm,
    ) -> String {
        let Some(clock) = self.read(moment) else {
            return String::new();
        };
        let is_this_year = self
            .clock(self.now)
            .is_some_and(|now| now.year() == clock.year());
        format_date(
            self.locale,
            if is_this_year { this_year } else { other_year },
            clock,
        )
    }

    /// `Jan 2, 2026`
    #[must_use]
    pub fn format_date<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format(moment.into(), DateForm::MediumDate)
    }

    /// `1/2/2026`
    #[must_use]
    pub fn format_numeric_date<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format(moment.into(), DateForm::NumericDate)
    }

    /// `3:04:05 AM`
    #[must_use]
    pub fn format_time<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format(moment.into(), DateForm::MediumTime)
    }

    /// `3:04 AM`
    #[must_use]
    pub fn format_short_time<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format(moment.into(), DateForm::ShortTime)
    }

    /// Whether both are on one day of the reader's calendar. A moment that cannot be read is on none.
    #[must_use]
    pub fn is_same_local_day<'a, 'b>(
        &self,
        first: impl Into<Moment<'a>>,
        second: impl Into<Moment<'b>>,
    ) -> bool {
        match (self.read(first.into()), self.read(second.into())) {
            (Some(first), Some(second)) => first.date() == second.date(),
            _ => false,
        }
    }

    /// How many midnights ago it was. Below zero is in the future.
    fn days_ago(&self, clock: DateTime) -> Option<i32> {
        let today = self.clock(self.now)?.date();
        let days = clock.date().until((Unit::Day, today)).ok()?;
        Some(days.get_days())
    }

    /// The time alone today, "yesterday" and the time the day before, and a short date before that.
    #[must_use]
    pub fn format_clock_time<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        let Some(clock) = self.read(moment.into()) else {
            return String::new();
        };
        let time = || format_date(self.locale, DateForm::ShortTime, clock);
        match self.days_ago(clock) {
            Some(0) => time(),
            Some(1) => {
                let yesterday = self.relative(RelativeStyle::Long, -1.0, RelativeUnit::Day);
                format!("{yesterday} {}", time())
            }
            _ => format_date(self.locale, DateForm::ShortDateTime, clock),
        }
    }

    /// The time alone today, and the month, day and time on another day.
    #[must_use]
    pub fn format_publish_time<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        let moment = moment.into();
        let Some(clock) = self.read(moment) else {
            return String::new();
        };
        if self.days_ago(clock) == Some(0) {
            format_date(self.locale, DateForm::ShortTime, clock)
        } else {
            self.format_month_day_time(moment)
        }
    }

    /// `5 minutes ago` or `in 2 hours`, rounded to the nearest whole unit. The original picks the unit before it
    /// rounds, so 59.6 seconds are "60 seconds ago".
    #[must_use]
    pub fn format_relative_time<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        let Some(time) = self.milliseconds(moment.into()) else {
            return String::new();
        };
        let delta_ms = time - self.now;
        let (unit, unit_ms) = RELATIVE_UNITS
            .into_iter()
            .find(|(_, unit_ms)| delta_ms.abs() >= *unit_ms)
            .unwrap_or((RelativeUnit::Second, SECOND_MS));
        self.relative(RelativeStyle::Long, js::round(delta_ms / unit_ms), unit)
    }

    /// Every text that can be the widest in a column of [`Self::format_relative_time`], to measure the column.
    #[must_use]
    pub fn relative_time_samples(&self) -> Vec<String> {
        const COUNTS: [f64; 12] = [
            1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 11.0, 12.0, 21.0, 23.0, 59.0, 99.0,
        ];
        const MOST_YEARS: f64 = 99.0;
        let mut samples = vec![self.relative(RelativeStyle::Long, 0.0, RelativeUnit::Second)];
        let mut larger_unit_ms = None;
        for (unit, unit_ms) in RELATIVE_UNITS {
            let most = larger_unit_ms.map_or(MOST_YEARS, |larger: f64| js::round(larger / unit_ms));
            larger_unit_ms = Some(unit_ms);
            let mut seen = HashSet::new();
            let counts = COUNTS
                .into_iter()
                .filter(|count| *count <= most)
                .chain([most]);
            samples.extend(
                counts
                    .filter(|count| seen.insert(count.to_bits()))
                    .map(|count| self.relative(RelativeStyle::Long, -count, unit)),
            );
        }
        samples
    }

    /// `16 minutes ago`, rounded down, so a label that changes once a minute never runs ahead. Under a minute,
    /// and for a moment to come, it is "just now".
    #[must_use]
    pub fn format_time_ago<'a>(&self, moment: impl Into<Moment<'a>>) -> String {
        self.format_time_ago_as(moment, RelativeStyle::Long)
    }

    /// The same, as `16m ago` with [`RelativeStyle::Narrow`].
    #[must_use]
    pub fn format_time_ago_as<'a>(
        &self,
        moment: impl Into<Moment<'a>>,
        style: RelativeStyle,
    ) -> String {
        let Some(time) = self.milliseconds(moment.into()) else {
            return String::new();
        };
        let elapsed_ms = self.now - time;
        match RELATIVE_UNITS
            .into_iter()
            .find(|(_, unit_ms)| elapsed_ms >= *unit_ms)
        {
            Some((unit, unit_ms)) if elapsed_ms >= MINUTE_MS => {
                self.relative(style, -(elapsed_ms / unit_ms).floor(), unit)
            }
            _ => msg!("just now").in_language(self.locale),
        }
    }

    /// `1h 30m`, and `0s` when the end is before the start.
    #[must_use]
    pub fn format_duration_between<'a, 'b>(
        &self,
        start: impl Into<Moment<'a>>,
        end: impl Into<Moment<'b>>,
    ) -> String {
        match (
            self.milliseconds(start.into()),
            self.milliseconds(end.into()),
        ) {
            (Some(start), Some(end)) => format_duration((end - start).max(0.0)),
            _ => String::new(),
        }
    }
}
