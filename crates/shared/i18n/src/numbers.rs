//! Numbers, plural forms and lists, as `Intl` writes them. `icu4x` has the rules and the data.

use std::sync::OnceLock;

use fixed_decimal::{Decimal, FloatPrecision, SignedRoundingMode, UnsignedRoundingMode};
use icu_decimal::DecimalFormatter;
use icu_list::ListFormatter;
use icu_list::options::{ListFormatterOptions, ListLength};
use icu_plurals::{PluralCategory, PluralRules};

use crate::Locale;
use crate::browser_data::{NOT_A_NUMBER, PERCENTS};

/// `Intl.NumberFormat(locale).format(value)`, and `value.toLocaleString(locale)`: grouped digits,
/// and up to three decimals.
#[must_use]
pub fn format_number(locale: Locale, value: f64) -> String {
    format_decimals(locale, value, 0, 3)
}

/// The same with `minimumFractionDigits` and `maximumFractionDigits`. An amount of money has 2 and 2.
///
/// `at_least` is never above `at_most`. `Intl` throws there, and this writes `at_least` decimals.
#[must_use]
pub fn format_decimals(locale: Locale, value: f64, at_least: u8, at_most: u8) -> String {
    write_number(locale, value, 0, at_least, at_most)
}

/// `Intl.NumberFormat(locale, { style: 'percent' })` and Lingui's `i18n.number` with that style: 0.8 is
/// `80%`, with no decimals.
#[must_use]
pub fn format_percent(locale: Locale, value: f64) -> String {
    let (positive, negative) = PERCENTS[locale as usize];
    let pattern = if value.is_sign_negative() && !value.is_nan() {
        negative
    } else {
        positive
    };
    pattern.replace("{0}", &write_number(locale, value.abs(), 2, 0, 0))
}

/// `value` times ten to the power `shift`, moved in decimal so that no digit changes.
fn write_number(locale: Locale, value: f64, shift: i16, at_least: u8, at_most: u8) -> String {
    let Some(decimal) = rounded(value, shift, at_least, at_most) else {
        let sign = if value < 0.0 { "-" } else { "" };
        let word = if value.is_nan() {
            NOT_A_NUMBER[locale as usize]
        } else {
            "\u{221e}"
        };
        return format!("{sign}{word}");
    };
    number_formatter(locale).format(&decimal).to_string()
}

/// The number as `Intl` rounds it: half away from zero, on its shortest decimal form. `None` for NaN
/// and the infinities.
fn rounded(value: f64, shift: i16, at_least: u8, at_most: u8) -> Option<Decimal> {
    let mut decimal = Decimal::try_from_f64(value, FloatPrecision::RoundTrip).ok()?;
    decimal.absolute.multiply_pow10(shift);
    decimal.absolute.trim_start();
    decimal.round_with_mode(
        -i16::from(at_most),
        SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand),
    );
    decimal.absolute.trim_end();
    decimal.absolute.pad_end(-i16::from(at_least));
    Some(decimal)
}

/// The plural form a count takes: `one`, `few`, `other`.
///
/// Can differ from the browser above 2^53, where ICU does not read every digit. Nothing the app counts
/// gets there.
pub(crate) fn plural_form(locale: Locale, count: f64) -> &'static str {
    let Some(decimal) = rounded(count, 0, 0, 3) else {
        return "other";
    };
    match plural_rules(locale).category_for(&decimal) {
        PluralCategory::One => "one",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        // No language of the app has `zero` or `two`. A test compares the forms of each with the browser's.
        PluralCategory::Zero | PluralCategory::Two | PluralCategory::Other => "other",
    }
}

/// How the items of a list are joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListForm {
    /// `A, B, and C`: `{ type: 'conjunction', style: 'long' }`.
    And,
    /// `A, B, or C`: `{ type: 'disjunction', style: 'long' }`.
    Or,
    /// `A, B, C`: `{ type: 'unit', style: 'short' }`.
    Short,
}

/// `Intl.ListFormat(locale, ...).format(items)`.
#[must_use]
pub fn join_list<Item: AsRef<str>>(locale: Locale, form: ListForm, items: &[Item]) -> String {
    list_formatter(locale, form)
        .format(items.iter().map(AsRef::as_ref))
        .to_string()
}

/// One of something for each language, made when it is first asked for. Making one costs more than using it.
type ByLocale<Made> = [OnceLock<Made>; Locale::COUNT];

// The data for every language is compiled in, so none of these three can fail.

#[expect(clippy::expect_used, reason = "the data is compiled in")]
fn number_formatter(locale: Locale) -> &'static DecimalFormatter {
    static MADE: ByLocale<DecimalFormatter> = [const { OnceLock::new() }; Locale::COUNT];
    MADE[locale as usize].get_or_init(|| {
        DecimalFormatter::try_new(icu_locale(locale).into(), Default::default())
            .expect("number data")
    })
}

#[expect(clippy::expect_used, reason = "the data is compiled in")]
fn plural_rules(locale: Locale) -> &'static PluralRules {
    static MADE: ByLocale<PluralRules> = [const { OnceLock::new() }; Locale::COUNT];
    MADE[locale as usize].get_or_init(|| {
        PluralRules::try_new_cardinal(icu_locale(locale).into()).expect("plural data")
    })
}

#[expect(clippy::expect_used, reason = "the data is compiled in")]
fn list_formatter(locale: Locale, form: ListForm) -> &'static ListFormatter {
    static MADE: [ByLocale<ListFormatter>; 3] =
        [const { [const { OnceLock::new() }; Locale::COUNT] }; 3];
    MADE[form as usize][locale as usize].get_or_init(|| {
        let preferences = icu_locale(locale).into();
        match form {
            ListForm::And => {
                ListFormatter::try_new_and(preferences, ListFormatterOptions::default())
            }
            ListForm::Or => ListFormatter::try_new_or(preferences, ListFormatterOptions::default()),
            ListForm::Short => ListFormatter::try_new_unit(
                preferences,
                ListFormatterOptions::default().with_length(ListLength::Short),
            ),
        }
        .expect("list data")
    })
}

#[expect(clippy::expect_used, reason = "every code is a valid tag")]
fn icu_locale(locale: Locale) -> icu_locale_core::Locale {
    locale.code().parse().expect("a language tag")
}

/// `String(value)`: the shortest digits that read back as the same number.
pub(crate) fn js_number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    let size = value.abs();
    if size != 0.0 && !(1e-6..1e21).contains(&size) {
        let text = format!("{value:e}");
        return if text.contains("e-") {
            text
        } else {
            text.replace('e', "e+")
        };
    }
    // Zero has no sign in JavaScript text.
    format!("{}", if value == 0.0 { 0.0 } else { value })
}
