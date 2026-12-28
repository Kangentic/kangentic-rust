//! Relative times, as `Intl.RelativeTimeFormat` writes them with `numeric: 'auto'`.
//!
//! `icu4x` has these only in its experimental crate, so the words are Electron's own, taken apart by
//! `fixtures/record-electron.mjs`.

use crate::Locale;
use crate::browser_data::RELATIVE_TIMES;
use crate::numbers::{format_number, plural_form};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelativeStyle {
    /// `16 minutes ago`
    Long,
    /// `16m ago`
    Narrow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelativeUnit {
    Year,
    Month,
    Week,
    Day,
    Hour,
    Minute,
    Second,
}

pub(crate) struct RelativePattern {
    /// The counts with a word of their own, such as `yesterday`.
    pub(crate) words: &'static [(i64, &'static str)],
    /// By plural form, with `{0}` for the number.
    pub(crate) past: &'static [(&'static str, &'static str)],
    pub(crate) future: &'static [(&'static str, &'static str)],
}

/// Writes how far a moment is from now. Below zero is in the past, above it in the future.
#[must_use]
pub fn format_relative_time(
    locale: Locale,
    style: RelativeStyle,
    count: i64,
    unit: RelativeUnit,
) -> String {
    let RelativePattern {
        words,
        past,
        future,
    } = &RELATIVE_TIMES[locale as usize][style as usize][unit as usize];
    if let Some((_, word)) = words.iter().find(|(at, _)| *at == count) {
        return (*word).to_owned();
    }
    let patterns = if count < 0 { past } else { future };
    let size = count.unsigned_abs() as f64;
    let form = plural_form(locale, size);
    let pattern_for = |form: &str| {
        patterns
            .iter()
            .find(|(name, _)| *name == form)
            .map(|(_, pattern)| *pattern)
    };
    pattern_for(form)
        .or_else(|| pattern_for("other"))
        .unwrap_or("{0}")
        .replace("{0}", &format_number(locale, size))
}
