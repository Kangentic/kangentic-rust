//! Compares with what Electron and the app's own Lingui answered (`fixtures/record-electron.mjs`).

use std::cmp::Ordering;
use std::collections::BTreeSet;

use kangentic_port_fixtures::{Case, load};
use proptest::prelude::*;
use serde_json::{Map, Value as Json};

use crate::numbers::plural_form;
use crate::text::fill;
use crate::{
    DateForm, ListForm, Locale, Message, Piece, RelativeStyle, RelativeUnit, Value, compare_text,
    format_date, format_decimals, format_number, format_percent, format_relative_time, join_list, language,
    language_changes, pieces, set_language, uppercase,
};

fn recorded(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn in_every_language(write: impl Fn(Locale) -> String) -> Vec<String> {
    Locale::ALL.into_iter().map(write).collect()
}

fn value(json: &Json) -> Value {
    match json {
        Json::Number(number) => Value::Number(number.as_f64().unwrap()),
        Json::String(text) => text.as_str().into(),
        other => panic!("no sample is {other}"),
    }
}

fn message(case: &Case) -> Message {
    let english: String = case.argument(0);
    let context: Option<String> = case.argument(1);
    Message::find(&english, &context.unwrap_or_default()).unwrap_or_else(|| panic!("no message {english:?}"))
}

#[test]
fn every_message_has_the_id_lingui_gives_it() {
    let cases = recorded("ids");
    let found: BTreeSet<&str> = cases
        .iter()
        .map(|case| {
            let message = message(case);
            case.assert_returns(&message.id());
            assert_eq!(Message::from_id(message.id()), Some(message));
            message.id()
        })
        .collect();
    // The recording has every message, and the catalog has no other.
    assert_eq!(found.len(), cases.len());
    assert_eq!(found.len(), crate::catalog::message_count());
    assert_eq!(Message::from_id("nosuch"), None);
}

#[test]
fn every_text_reads_the_same_in_every_language() {
    let mut seen = BTreeSet::new();
    for case in recorded("texts") {
        let message = message(&case);
        seen.insert(message.id());
        let samples: Option<Map<String, Json>> = case.argument(2);
        let samples = samples.unwrap_or_default();
        let mut names: Vec<&str> = samples.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(message.placeholders().collect::<Vec<_>>(), names);
        let values: Vec<(&str, Value)> = samples
            .iter()
            .map(|(name, sample)| (name.as_str(), value(sample)))
            .collect();
        case.assert_returns(&in_every_language(|locale| {
            fill(message.pattern(locale), locale, &values)
        }));
    }
    assert_eq!(seen.len(), crate::catalog::message_count());
}

#[test]
fn fills_odd_values_as_lingui_does() {
    for case in recorded("engine") {
        let (pattern, kind, given): (String, String, String) =
            (case.argument(0), case.argument(1), case.argument(2));
        let value = match kind.as_str() {
            "number" => Value::Number(given.parse().unwrap()),
            "string" => given.into(),
            _ => Value::Missing,
        };
        if value == Value::Number(1e21) && pattern.contains("plural") {
            // From here up the plural form differs, see `plural_form`.
            continue;
        }
        let values = [("value", value)];
        let locales = [Locale::En, Locale::Ru, Locale::Es, Locale::De];
        case.assert_returns(&locales.map(|locale| fill(&pattern, locale, &values)));
    }
}

#[test]
fn splits_a_text_at_its_tags() {
    fn plain(pieces: Vec<Piece>) -> Vec<Json> {
        pieces
            .into_iter()
            .flat_map(|piece| match piece {
                Piece::Text(text) => vec![Json::String(text)],
                // The recording gave Lingui elements for 0 to 9, so any other name has none.
                Piece::Element { name, inside } if name.parse::<u8>().is_err() => plain(inside),
                Piece::Element { name, inside } => {
                    vec![serde_json::json!({ "element": name, "children": plain(inside) })]
                }
            })
            .collect()
    }
    for case in recorded("rich-text") {
        let given: Map<String, Json> = case.argument(1);
        let values: Vec<(&str, Value)> = given
            .iter()
            .map(|(name, sample)| (name.as_str(), value(sample)))
            .collect();
        let shown = fill(&case.argument::<String>(0), Locale::En, &values);
        case.assert_returns(&plain(pieces(&shown)));
    }
}

#[test]
fn writes_numbers_as_the_browser_does() {
    for case in recorded("numbers") {
        let value: f64 = case.argument::<String>(0).parse().unwrap();
        let (at_least, at_most) = (case.argument(1), case.argument(2));
        case.assert_returns(&in_every_language(|locale| {
            format_decimals(locale, value, at_least, at_most)
        }));
    }
}

#[test]
fn writes_percentages_as_the_browser_does() {
    for case in recorded("percents") {
        let value: f64 = case.argument::<String>(0).parse().unwrap();
        case.assert_returns(&in_every_language(|locale| format_percent(locale, value)));
    }
}

#[test]
fn picks_the_plural_form_the_browser_does() {
    for case in recorded("plurals") {
        let count = case.argument(0);
        case.assert_returns(&in_every_language(|locale| plural_form(locale, count).to_owned()));
    }
}

#[test]
fn joins_lists_as_the_browser_does() {
    for case in recorded("lists") {
        let form = match case.argument::<String>(0).as_str() {
            "and" => ListForm::And,
            "or" => ListForm::Or,
            _ => ListForm::Short,
        };
        let items: Vec<String> = case.argument(1);
        case.assert_returns(&in_every_language(|locale| join_list(locale, form, &items)));
    }
}

#[test]
fn orders_names_as_the_browser_does() {
    let cases = recorded("order");
    let names: Vec<String> = cases.iter().map(|case| case.argument(0)).collect();
    for (case, left) in cases.iter().zip(&names) {
        let signs: String = names
            .iter()
            .map(|right| match compare_text(left, right) {
                Ordering::Less => '<',
                Ordering::Equal => '=',
                Ordering::Greater => '>',
            })
            .collect();
        case.assert_returns(&signs);
    }
}

#[test]
fn writes_capitals_as_the_browser_does() {
    for case in recorded("capitals") {
        let text: String = case.argument(0);
        case.assert_returns(&in_every_language(|locale| uppercase(locale, &text)));
    }
}

#[test]
fn writes_dates_as_the_browser_does() {
    let forms = [
        DateForm::MediumDateTime,
        DateForm::ShortDateTime,
        DateForm::MediumDate,
        DateForm::MediumTime,
        DateForm::ShortTime,
        DateForm::NumericDate,
        DateForm::MonthDay,
        DateForm::YearMonthDay,
        DateForm::MonthDayTime,
        DateForm::YearMonthDayTime,
        DateForm::WeekdayMonthDay,
        DateForm::YearMonth,
        DateForm::Month,
        DateForm::TwoDigitTime,
        DateForm::YearMonthDayTwoDigitTime,
    ];
    let mut seen = BTreeSet::new();
    for case in recorded("dates") {
        let name: String = case.argument(0);
        let form = *forms.iter().find(|form| format!("{form:?}") == name).unwrap();
        let moment = case.argument::<String>(1).parse().unwrap();
        case.assert_returns(&in_every_language(|locale| format_date(locale, form, moment)));
        seen.insert(name);
    }
    assert_eq!(seen.len(), forms.len());
}

#[test]
fn writes_relative_times_as_the_browser_does() {
    for case in recorded("relative-times") {
        let style = match case.argument::<String>(0).as_str() {
            "long" => RelativeStyle::Long,
            _ => RelativeStyle::Narrow,
        };
        let unit = match case.argument::<String>(1).as_str() {
            "year" => RelativeUnit::Year,
            "month" => RelativeUnit::Month,
            "week" => RelativeUnit::Week,
            "day" => RelativeUnit::Day,
            "hour" => RelativeUnit::Hour,
            "minute" => RelativeUnit::Minute,
            _ => RelativeUnit::Second,
        };
        let count = case.argument(2);
        case.assert_returns(&in_every_language(|locale| {
            format_relative_time(locale, style, count, unit)
        }));
    }
}

/// One test, because the language belongs to the whole process.
#[test]
fn shows_a_text_in_the_language_the_app_changed_to() {
    let label = crate::msg!("Cancel");
    let question =
        crate::text!("Switch to {language}?", context: "Display language prompt", language = "Deutsch");
    let before = language_changes();
    assert_eq!((language(), label.show()), (Locale::En, "Cancel".to_owned()));

    set_language(Locale::De);
    assert_eq!(language_changes(), before + 1);
    assert_eq!((language(), label.show()), (Locale::De, "Abbrechen".to_owned()));
    assert_eq!(question.show(), question.in_language(Locale::De));
    assert_ne!(question.show(), question.english());
    assert_eq!(crate::t!("Cancel"), "Abbrechen");

    set_language(Locale::En);
    assert_eq!(crate::t!("Cancel"), "Cancel");
}

#[test]
fn a_text_with_no_translation_shows_its_english() {
    // Every language lacks this one (`msgstr ""` in dialogs.po).
    let message = crate::msg!("Profiles haven't loaded yet");
    assert_eq!(
        in_every_language(|locale| message.in_language(locale)),
        vec![message.english(); Locale::COUNT]
    );
}

#[test]
fn finds_a_language_by_its_exact_code() {
    for locale in Locale::ALL {
        assert_eq!(Locale::from_code(locale.code()), Some(locale));
        assert_eq!(Locale::ALL[locale as usize], locale);
    }
    assert_eq!(Locale::from_code("zh-cn"), None);
}

proptest! {
    /// A value lands in the text as it is, whatever it holds.
    #[test]
    fn a_value_is_never_read_as_part_of_the_message(value in ".*") {
        let filled = fill("[{value}]", Locale::En, &[("value", value.as_str().into())]);
        prop_assert_eq!(filled, format!("[{value}]"));
    }

    /// Neither the parser nor the tag splitter panics, on any text.
    #[test]
    fn any_text_can_be_filled_and_split(pattern in "[a-z{}<>/0,#' =é]{0,40}", count in any::<f64>()) {
        let filled = fill(&pattern, Locale::Pl, &[("a", count.into())]);
        let _ = pieces(&filled);
        let _ = format_number(Locale::Pl, count);
    }
}
