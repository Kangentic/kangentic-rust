//! The order of names, and capital letters, as the browser has them.

use std::cmp::Ordering;
use std::sync::LazyLock;

use icu_collator::options::{CollatorOptions, Strength};
use icu_collator::{Collator, CollatorBorrowed};

use crate::Locale;

#[expect(clippy::expect_used, reason = "the data is compiled in")]
fn collator(strength: Strength) -> CollatorBorrowed<'static> {
    let mut options = CollatorOptions::default();
    options.strength = Some(strength);
    Collator::try_new(icu_locale_core::locale!("en").into(), options).expect("order data")
}

static COLLATOR: LazyLock<CollatorBorrowed<'static>> =
    LazyLock::new(|| collator(Strength::Tertiary));

/// The place of each printable ASCII character in the order, from 1. An `a` and an `A` share theirs. The others
/// have 0.
static ASCII_PLACES: LazyLock<[u8; 256]> = LazyLock::new(|| {
    let by_letter = collator(Strength::Primary);
    let text_of = |byte: u8| char::from(byte).to_string();
    let mut printable: Vec<u8> = (b' '..=b'~').collect();
    printable.sort_by(|left, right| by_letter.compare(&text_of(*left), &text_of(*right)));
    let mut places = [0; 256];
    let mut place = 0;
    let mut before = None;
    for byte in printable {
        let is_same = before.is_some_and(|before: u8| {
            by_letter.compare(&text_of(before), &text_of(byte)) == Ordering::Equal
        });
        if !is_same {
            place += 1;
        }
        places[usize::from(byte)] = place;
        before = Some(byte);
    }
    places
});

/// The order of two texts without the collator, as V8 does it. `None` when a character other than printable ASCII
/// comes before the place that decides.
///
/// No two of these characters mean something else together, so the first two with another place decide. Texts with
/// the same letters differ in their capitals alone, and the small letter comes first.
fn compare_ascii(left: &str, right: &str) -> Option<Ordering> {
    let places = &*ASCII_PLACES;
    let (left, right) = (left.as_bytes(), right.as_bytes());
    let mut by_capitals = Ordering::Equal;
    for (left, right) in left.iter().zip(right) {
        let (left_place, right_place) = (places[usize::from(*left)], places[usize::from(*right)]);
        if left_place == 0 || right_place == 0 {
            return None;
        }
        if left_place != right_place {
            return Some(left_place.cmp(&right_place));
        }
        if by_capitals.is_eq() {
            by_capitals = right.cmp(left);
        }
    }
    // A control character at the end counts for nothing, so it does not make a text the longer one. A mark at the
    // end belongs to the letter before it.
    let shared = left.len().min(right.len());
    if left[shared..]
        .iter()
        .chain(&right[shared..])
        .any(|byte| places[usize::from(*byte)] == 0)
    {
        return None;
    }
    Some(left.len().cmp(&right.len()).then(by_capitals))
}

/// `left.localeCompare(right)`: `a` before `B`, `e` before `é` before `f`, and `file10` before `file2`.
///
/// It takes no language because no call in the original gives one. That means the browser's own, and
/// the packaged app has only English. Two texts can be equal here and still differ, such as an `é`
/// written as one character and as two.
#[must_use]
pub fn compare_text(left: &str, right: &str) -> Ordering {
    compare_ascii(left, right).unwrap_or_else(|| COLLATOR.compare(left, right))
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{COLLATOR, compare_ascii, compare_text};

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The recordings prove the collator. This proves that the short way answers the same.
        #[test]
        fn ascii_is_ordered_as_the_collator_orders_it(
            (left, right) in prop_oneof![
                ("[ -~]{0,6}", "[ -~]{0,6}"),
                ("[abAB]{0,5}", "[abAB]{0,5}"),
                ("[aB\\-_ 1\t\u{1}]{0,5}", "[aB\\-_ 1\t\u{1}]{0,5}"),
                ("[aAeé\u{301}]{0,4}", "[aAeé\u{301}]{0,4}"),
                ("[a-zé\u{301}\u{b7}\u{200d}ßÆ中]{0,4}", "[a-zé\u{301}\u{b7}\u{200d}ßÆ中]{0,4}"),
                ("[lL\u{b7}\u{387}m]{0,4}", "[lL\u{b7}\u{387}m]{0,4}"),
            ]
        ) {
            prop_assert_eq!(compare_text(&left, &right), COLLATOR.compare(&left, &right));
        }
    }

    #[test]
    fn every_pair_of_printable_characters_takes_the_short_way() {
        for left in b' '..=b'~' {
            for right in b' '..=b'~' {
                let (left, right) = (char::from(left).to_string(), char::from(right).to_string());
                assert_eq!(
                    compare_ascii(&left, &right),
                    Some(COLLATOR.compare(&left, &right)),
                    "{left} {right}"
                );
            }
        }
    }
}
