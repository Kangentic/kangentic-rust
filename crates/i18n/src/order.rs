//! The order of names, and capital letters, as the browser has them.

use std::cmp::Ordering;
use std::sync::LazyLock;

use icu_collator::options::CollatorOptions;
use icu_collator::{Collator, CollatorBorrowed};

use crate::Locale;

#[expect(clippy::expect_used, reason = "the data is compiled in")]
static COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    Collator::try_new(icu_locale_core::locale!("en").into(), CollatorOptions::default()).expect("order data")
});

/// `left.localeCompare(right)`: `a` before `B`, `e` before `é` before `f`, and `file10` before `file2`.
///
/// It takes no language because no call in the original gives one. That means the browser's own, and
/// the packaged app has only English. Two texts can be equal here and still differ, such as an `é`
/// written as one character and as two.
#[must_use]
pub fn compare_text(left: &str, right: &str) -> Ordering {
    COLLATOR.compare(left, right)
}

/// `text.toLocaleUpperCase(locale)`. Turkish has its own capital for `i`: `İ`.
#[must_use]
pub fn uppercase(locale: Locale, text: &str) -> String {
    if locale == Locale::Tr {
        text.replace('i', "İ").to_uppercase()
    } else {
        text.to_uppercase()
    }
}
