//! The app's text in 15 languages, numbers, lists and dates as each language writes them, and the order
//! of names.
//!
//! The texts are the PO files in `src/locales/`, read when this crate is built. English stays in the
//! code, as in the original, and a text that is not in the English files stops the build.
//!
//! # Writing a text
//!
//! Copy the English exactly as `src/locales/en/*.po` has it after `msgid`, and name the values.
//!
//! ```
//! use kangentic_i18n::t;
//!
//! assert_eq!(t!("Cancel"), "Cancel");
//! assert_eq!(t!("{filteredCount, plural, one {# task} other {# tasks}}", filteredCount = 1200), "1,200 tasks");
//! // A text the PO file has a `msgctxt` for needs it here too.
//! let name = "Deutsch";
//! assert_eq!(t!("Switch to {language}?", context: "Display language prompt", language = name), "Switch to Deutsch?");
//! ```
//!
//! | In the original | Here |
//! | --- | --- |
//! | `` t`Cancel` ``, `<Trans>Cancel</Trans>` | `t!("Cancel")` |
//! | `` t`Archive ${columnName}` `` | `t!("Archive {columnName}", columnName = column.name)` |
//! | `{0}` in the PO file | `t!("...{0}...", 0 = value)` |
//! | `msg({ message: 'Done', context: 'column name' })` | `msg!("Done", context: "column name")` |
//! | `<Plural value={count} one="# task" other="# tasks" />` | `t!("{count, plural, one {# task} other {# tasks}}", count = tasks)` |
//! | `<Trans>Read <a>the docs</a></Trans>` | `pieces(&t!("Read <0>the docs</0>"))`, see [`pieces`] |
//! | a `msg` in a list, then `translateText(item.label)` | [`msg!`] in the list, then `item.label.show()` |
//! | `englishText(...)`, for an agent or a log | `.english()` on a [`Message`] or a [`Text`] |
//! | a second `i18n` for one other language | `.in_language(locale)` |
//!
//! - **The build stops** when the English is not in the files, and when the names are not exactly the
//!   text's placeholders. The error points at the text. Search the PO files for a few of its words.
//!   The English there may hold a `<0>`, a plural or a context you cannot see on the screen.
//! - **A `{count}` shows plain digits,** `1234`. Only a plural's `#` groups them. Where the original
//!   hands over `count.toLocaleString()`, hand over `format_number(Locale::En, count as f64)`. That call
//!   shows `1,234` in every language. Only where the original names `i18n.locale` is it
//!   `format_number(language(), ...)`.
//! - **Never keep a shown text in a constant or a cache.** Keep the [`Message`] or the [`Text`] and
//!   show it where it is drawn, so it follows [`set_language`]. Where a cache is needed, build it again
//!   when [`language_changes`] moves.
//! - **Neither has a `Display`.** `format!("{message}")` does not compile, because who reads the text
//!   decides its language.
//!
//! ```
//! use kangentic_i18n::{Locale, Message, msg, text};
//!
//! const STEPS: [Message; 2] = [msg!("Cancel"), msg!("Switch to {language}?", context: "Display language prompt")];
//! assert_eq!(STEPS[0].in_language(Locale::De), "Abbrechen");
//! assert_eq!(STEPS[1].with([("language", "Deutsch".into())]).english(), "Switch to Deutsch?");
//!
//! let question = text!("Switch to {language}?", context: "Display language prompt", language = "Deutsch");
//! assert_eq!(question.english(), "Switch to Deutsch?");
//! ```
//!
//! A text that is not in the files, a missing context, a value too few or too many, and a wrong name do not build:
//!
//! ```compile_fail
//! kangentic_i18n::t!("Cancell");
//! ```
//! ```compile_fail
//! kangentic_i18n::t!("Switch to {language}?", language = "Deutsch");
//! ```
//! ```compile_fail
//! kangentic_i18n::t!("Switch to {language}?", context: "Display language prompt");
//! ```
//! ```compile_fail
//! kangentic_i18n::t!("Switch to {language}?", context: "Display language prompt", name = "Deutsch");
//! ```
//! ```compile_fail
//! kangentic_i18n::t!("Switch to {language}?", context: "Display language prompt", language = "Deutsch", name = "x");
//! ```
//! ```compile_fail
//! kangentic_i18n::t!("Cancel", name = "x");
//! ```
//!
//! # Numbers, lists, dates and order
//!
//! [`format_number`], [`format_decimals`], [`format_percent`], [`join_list`], [`format_date`] and [`format_relative_time`]
//! take the language as their first argument: [`language()`] where the original passes `i18n.locale`,
//! [`Locale::En`] where it passes `'en-US'`. A screen's `toLocaleString()` with no language is English
//! too, because the packaged app ships only Chromium's `en-US`. A date is the reader's own date and
//! time, so change it to their time zone first.
//!
//! [`compare_text`] is `localeCompare`, and [`uppercase`] is `toLocaleUpperCase` with a language. Without
//! one, `toLocaleUpperCase()` and `toLocaleLowerCase()` are Rust's `to_uppercase` and `to_lowercase`.
//!
//! They answer as Electron 45 does, which is not as Node does. `scripts/port-record.mjs` runs in Node,
//! so a recording of code that formats a Korean or a Traditional Chinese time is wrong. Compare such
//! code with this crate instead.

mod browser_data;
mod catalog;
mod dates;
mod icu_message;
mod locale;
mod locale_json;
mod numbers;
mod order;
mod relative;
mod rich_text;
mod text;

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

pub use catalog::Message;
pub use dates::{DateForm, format_date};
pub use locale::Locale;
pub use numbers::{ListForm, format_decimals, format_number, format_percent, join_list};
pub use order::{compare_text, uppercase};
pub use relative::{RelativeStyle, RelativeUnit, format_relative_time};
pub use rich_text::{Piece, pieces};
pub use text::{Text, Value};

/// A place in `Locale::ALL`. English until the app says otherwise.
static LANGUAGE: AtomicU8 = AtomicU8::new(0);
static LANGUAGE_CHANGES: AtomicU32 = AtomicU32::new(0);

/// The language the app runs in.
#[must_use]
pub fn language() -> Locale {
    Locale::ALL[usize::from(LANGUAGE.load(Ordering::Relaxed))]
}

/// Changes the language of this process, or of this page. Every text shown from now on is in it. What
/// is on the screen has to be drawn again, which is up to the screen library.
pub fn set_language(locale: Locale) {
    LANGUAGE.store(locale as u8, Ordering::Relaxed);
    LANGUAGE_CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// How often [`set_language`] was called. Something built from shown texts is out of date once this
/// has moved.
#[must_use]
pub fn language_changes() -> u32 {
    LANGUAGE_CHANGES.load(Ordering::Relaxed)
}

/// A [`Message`]: one text of the app with no values and no language yet. It is a constant, so it can
/// stand in a list. The English has to be in `src/locales/en/`.
#[macro_export]
macro_rules! msg {
    ($english:literal $(,)?) => {
        $crate::msg!($english, context: "")
    };
    ($english:literal, context: $context:literal $(,)?) => {{
        const MESSAGE: $crate::Message = $crate::Message::must_find(
            $english,
            $context,
            concat!("src/locales/en has no such text: ", $english),
            concat!("src/locales/en has this text with another msgctxt, so give it as `context: \"...\"`: ", $english),
        );
        MESSAGE
    }};
}

/// A [`Text`]: a text of the app with its values and no language yet.
#[macro_export]
macro_rules! text {
    ($english:literal, context: $context:literal $(, $name:tt = $value:expr)* $(,)?) => {
        $crate::Text::new(
            // In a block of its own, so that a value may name a constant `MESSAGE` of the caller.
            {
                const MESSAGE: $crate::Message = $crate::msg!($english, context: $context);
                const _: () = MESSAGE.must_take(
                    &[$(stringify!($name)),*],
                    concat!("give exactly the placeholders of this text: ", $english),
                );
                MESSAGE
            },
            ::std::vec![$((stringify!($name), $crate::Value::from($value))),*],
        )
    };
    ($english:literal $(, $name:tt = $value:expr)* $(,)?) => {
        $crate::text!($english, context: "" $(, $name = $value)*)
    };
}

/// A text of the app in the language it runs in, as a `String`.
#[macro_export]
macro_rules! t {
    ($($text:tt)*) => {
        $crate::text!($($text)*).show()
    };
}

#[cfg(test)]
mod tests;
