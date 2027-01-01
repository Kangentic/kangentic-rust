//! Dates that `lib/datetime.ts` has no function for. The originals call `toLocaleDateString` themselves.

use jiff::Timestamp;
use jiff::civil::DateTime;
use kangentic_i18n::{DateForm, format_date};
use kangentic_ui_hooks::format::datetime::LocalTime;

/// The furthest a JavaScript `Date` goes from 1970, either way.
const LAST_DATE_MS: f64 = 8.64e15;

/// The moment on the reader's own clock. `jiff` ends with the year 9999, and a `Date` with 275760: between them this
/// says there is none, and the original still writes one.
pub(crate) fn clock(milliseconds: f64, local: &LocalTime) -> Option<DateTime> {
    if milliseconds.is_nan() || milliseconds.abs() > LAST_DATE_MS {
        return None;
    }
    let moment = Timestamp::from_millisecond(milliseconds as i64).ok()?;
    Some(local.zone.to_datetime(moment))
}

pub(crate) fn write(milliseconds: f64, form: DateForm, local: &LocalTime) -> String {
    // What a `Date` that is none writes, in every language.
    clock(milliseconds, local).map_or_else(
        || "Invalid Date".to_owned(),
        |clock| format_date(local.locale, form, clock),
    )
}
