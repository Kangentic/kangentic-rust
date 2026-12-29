//! Compares with what Electron and the app's own Lingui answered (`fixtures/record-electron.mjs`).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::BTreeSet;

use kangentic_port_fixtures::{Case, load};
use proptest::prelude::*;
use serde_json::{Map, Value as Json};

use crate::icu_message::{MessageError, Part, parse};
use crate::numbers::plural_form;
use crate::text::fill;
use crate::{
    DateForm, ListForm, Locale, Message, Piece, RelativeStyle, RelativeUnit, Value, compare_text,
    format_date, format_decimals, format_number, format_percent, format_relative_time, join_list,
    language, language_changes, pieces, set_language, uppercase,
};

// A build script runs no tests, so its reader of PO files is tested here.
#[path = "../build/po.rs"]
mod po;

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
    Message::find(&english, &context.unwrap_or_default())
        .unwrap_or_else(|| panic!("no message {english:?}"))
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
        // Every way a caller can hand the value over.
        let ways = match kind.as_str() {
            "number" => {
                let number: f64 = given.parse().unwrap();
                if number.is_finite() && number >= 1e21 && pattern.contains("plural") {
                    // From here up the plural form differs, see `plural_form`.
                    continue;
                }
                vec![number.into(), Some(number).into()]
            }
            "string" => vec![
                given.as_str().into(),
                (&given).into(),
                Cow::from(given.as_str()).into(),
                Some(given.clone()).into(),
                given.into(),
            ],
            _ => vec![Value::Missing, None::<f64>.into(), None::<&str>.into()],
        };
        let locales = [Locale::En, Locale::Ru, Locale::Es, Locale::De];
        for value in ways {
            let values = [("value", value)];
            case.assert_returns(&locales.map(|locale| fill(&pattern, locale, &values)));
        }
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
        if value.is_nan() {
            // JavaScript has one NaN. In Rust a calculation can give one with a sign.
            case.assert_returns(&in_every_language(|locale| format_percent(locale, -value)));
        }
    }
}

#[test]
fn picks_the_plural_form_the_browser_does() {
    for case in recorded("plurals") {
        let count = case.argument(0);
        case.assert_returns(&in_every_language(|locale| {
            plural_form(locale, count).to_owned()
        }));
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
        let form = *forms
            .iter()
            .find(|form| format!("{form:?}") == name)
            .unwrap();
        let moment = case.argument::<String>(1).parse().unwrap();
        case.assert_returns(&in_every_language(|locale| {
            format_date(locale, form, moment)
        }));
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
    let question = crate::text!("Switch to {language}?", context: "Display language prompt", language = "Deutsch");
    let before = language_changes();
    assert_eq!(
        (language(), label.show()),
        (Locale::En, "Cancel".to_owned())
    );

    set_language(Locale::De);
    assert_eq!(language_changes(), before + 1);
    assert_eq!(
        (language(), label.show()),
        (Locale::De, "Abbrechen".to_owned())
    );
    assert_eq!(question.show(), question.in_language(Locale::De));
    assert_ne!(question.show(), question.english());
    assert_eq!(crate::t!("Cancel"), "Abbrechen");

    set_language(Locale::En);
    assert_eq!(crate::t!("Cancel"), "Cancel");
}

/// The values and the answer are a row of `fixtures/texts.json`.
#[test]
fn a_text_takes_a_named_and_a_numbered_value() {
    // The name the macro uses inside. A value may still mean the caller's own.
    const MESSAGE: &str = "it's {odd} # $&";
    let text = crate::text!(
        "Couldn't reach {failedServer}: {0}.",
        failedServer = MESSAGE,
        0 = "C:\\build\\x64"
    );
    let case = recorded("texts")
        .into_iter()
        .find(|case| case.argument::<String>(0) == "Couldn't reach {failedServer}: {0}.")
        .unwrap();
    case.assert_returns(&in_every_language(|locale| text.in_language(locale)));
}

/// What the crate itself refuses, so there is nothing to record.
#[test]
fn refuses_a_message_no_catalog_may_hold() {
    let syntax = |at: &str| MessageError::Syntax(at.to_owned());
    for (message, error) in [
        ("{value", syntax("{value")),
        ("{value, plural, other {a}", MessageError::Unfinished),
        ("{value, plural, other {a", MessageError::Unfinished),
        ("{}", syntax("{}")),
        ("{when, date}", syntax("{when, date}")),
        (
            "{n, selectordinal, other {#}}",
            syntax("{n, selectordinal, other {#}}"),
        ),
        (
            "{n, plural, offset:1 other {#}}",
            MessageError::PluralForm("offset".to_owned()),
        ),
        (
            "{n, plural, = 1 {a} other {b}}",
            syntax("= 1 {a} other {b}}"),
        ),
        (
            "{n, plural, =x {a} other {b}}",
            MessageError::PluralForm("x".to_owned()),
        ),
        ("{n, plural, one a other {b}}", syntax("one a other {b}}")),
        (
            "{n, plural, one {a} one {b} other {c}}",
            MessageError::CaseTwice("one".to_owned()),
        ),
        ("{n, select, one {a}}", MessageError::NoOther),
        ("'#{'", syntax("'#{'")),
        ("\\u0041", MessageError::Escape),
        ("a \\x4f", MessageError::Escape),
    ] {
        assert_eq!(parse(message), Err(error), "{message}");
    }
    // A Windows path is no escape.
    assert_eq!(
        parse("C:\\xyz\\u12"),
        Ok(vec![Part::Text("C:\\xyz\\u12".into())])
    );
}

#[test]
fn reads_the_po_format_lingui_writes() {
    let entries = po::parse(concat!(
        "msgid \"\"\nmsgstr \"\"\n\"Language: de\\n\"\n\n",
        "#. A comment\n#, fuzzy\nmsgctxt \"menu\"\nmsgid \"Open\"\nmsgstr \"\"\r\n\r\n",
        "msgid \"\"\n\"one\\n\"\n\"\\\"two\\\"\\t\\\\\"\nmsgstr \"eins\"\n",
    ))
    .unwrap();
    let read: Vec<(&str, &str, &str)> = entries
        .iter()
        .map(|entry| (&*entry.context, &*entry.message, &*entry.translation))
        .collect();
    assert_eq!(
        read,
        [("menu", "Open", ""), ("", "one\n\"two\"\t\\", "eins")]
    );

    for (bad, problem) in [
        ("msgstr \"a\"", "line 1: a translation with no msgid"),
        ("msgid \"a", "line 1: not a quoted text"),
        ("msgid \"a\"b\"", "line 1: not a quoted text"),
        ("msgid \"a\\q\"", "line 1: not a quoted text"),
        (
            "msgid \"a\"\nmsgid_plural \"b\"",
            "line 2: expected msgctxt, msgid, msgstr or a quoted text",
        ),
    ] {
        assert_eq!(po::parse(bad).unwrap_err().to_string(), problem, "{bad}");
    }
}

#[test]
fn a_language_is_its_code_in_json() {
    for locale in Locale::ALL {
        let json = Json::String(locale.code().to_owned());
        assert_eq!(serde_json::to_value(locale).unwrap(), json);
        assert_eq!(serde_json::from_value::<Locale>(json).unwrap(), locale);
    }
    assert!(serde_json::from_str::<Locale>("\"zh-cn\"").is_err());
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

/// The file `examples/write-texts.rs` writes for Polish, which no other test reads before it is given here.
#[test]
fn a_page_can_hand_over_the_texts_of_a_language() {
    let polish = include_str!(concat!(env!("OUT_DIR"), "/texts-pl.txt"));
    assert!(!crate::give_texts(Locale::Pl, "one text\0".to_owned()));
    assert!(crate::give_texts(Locale::Pl, polish.to_owned()));
    assert!(crate::give_texts(Locale::Pl, polish.to_owned()));
    assert_eq!(crate::msg!("Cancel").in_language(Locale::Pl), "Anuluj");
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

    /// Nor does a plural or a choice, for any count.
    #[test]
    fn any_count_can_be_filled(body in "[a-z#<>/0 =é]{0,20}", count in any::<f64>()) {
        let pattern = format!("{{a, plural, =1 {{{body}}} few {{{body}}} other {{#{body}{{a, select, other {{{body}}}}}}}}}");
        prop_assert!(parse(&pattern).is_ok());
        for locale in Locale::ALL {
            let _ = fill(&pattern, locale, &[("a", count.into())]);
        }
    }
}
