//! Compares with what Electron and the app's own Lingui answered (`fixtures/record-electron.mjs`).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use kangentic_port_fixtures::{Case, load};
use proptest::prelude::*;
use serde_json::{Map, Value as Json};

use crate::icu_message::{MessageError, Part, parse};
use crate::numbers::plural_form;
use crate::text::fill;
use crate::{
    DateForm, ListForm, Locale, Message, Piece, RelativeStyle, RelativeUnit, Text, Value,
    compare_text, format_date, format_decimals, format_number, format_percent,
    format_relative_time, join_list, language, language_changes, pieces, set_language, uppercase,
};

// A build script runs no tests, so its reader of PO files is tested here.
#[path = "../build/po.rs"]
mod po;

fn recorded(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

/// Texts of 0.74.0 that the desktop app says in other words since.
const SAID_OTHERWISE: [&str; 4] = [
    "Install new versions on their own while no agent is working.",
    "Open on {otherBoardName}",
    "See update",
    "For a failed git step, fixed codes for which git command failed, its exit code, what git refused, the reason the system \
     gave, the kind of git file found and whether a task folder was left (never git's own text or its path)",
];

/// What 0.74.0 has, and then what came after it. A text that is translated since then is in both, and its newer answer counts.
fn recorded_of_all_texts(name: &str) -> Vec<Case> {
    let newer = recorded(&format!("newer/{name}"));
    let again: BTreeSet<&str> = newer.iter().map(|case| message(case).id()).collect();
    let mut cases = recorded(name);
    cases.retain(|case| !SAID_OTHERWISE.contains(&case.argument::<String>(0).as_str()));
    cases.retain(|case| !again.contains(message(case).id()));
    cases.extend(newer);
    cases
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
    let cases = recorded_of_all_texts("ids");
    let found: BTreeSet<&str> = cases
        .iter()
        .map(|case| {
            let message = message(case);
            case.assert_returns(&message.id());
            assert_eq!(Message::from_id(message.id()), Some(message));
            message.id()
        })
        .collect();
    // The recordings have every message, and the catalog has no other. After a new text play
    // `node crates/shared/i18n/fixtures/record-electron.mjs --newer`.
    assert_eq!(found.len(), cases.len());
    assert_eq!(found.len(), crate::catalog::message_count());
    assert_eq!(Message::from_id("nosuch"), None);
}

#[test]
fn every_text_reads_the_same_in_every_language() {
    let mut seen = BTreeSet::new();
    for case in recorded_of_all_texts("texts") {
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

/// Compares every case and only then fails, so that one run names all that differ.
fn each_case(name: &str, compare: impl Fn(&Case)) {
    let cases = recorded(name);
    let different = cases
        .iter()
        .filter(|case| catch_unwind(AssertUnwindSafe(|| compare(case))).is_err())
        .count();
    assert_eq!(different, 0, "of {} in {name}, named above", cases.len());
}

fn assert_filled_as_recorded(case: &Case) {
    let message: String = case.argument(0);
    let given: BTreeMap<String, (String, String)> = case.argument(1);
    let locales: Vec<Locale> = case.argument(2);
    let values: Vec<(&str, Value)> = given
        .iter()
        .map(|(name, (kind, text))| {
            let value = match kind.as_str() {
                "number" => text.parse::<f64>().unwrap().into(),
                _ => text.as_str().into(),
            };
            (name.as_str(), value)
        })
        .collect();
    let shown: Vec<String> = locales
        .iter()
        .map(|locale| fill(&message, *locale, &values))
        .collect();
    case.assert_returns(&shown);
}

#[test]
fn fills_messages_of_every_shape_as_lingui_does() {
    each_case("messages", assert_filled_as_recorded);
}

/// Whole messages, and some with one character too few, too many or wrong.
#[test]
fn fills_random_messages_as_lingui_does() {
    each_case("random-messages", assert_filled_as_recorded);
}

/// The pieces as the recordings have them. An element with a name `is_known` refuses leaves what is inside it.
fn described(pieces: Vec<Piece>, is_known: fn(&str) -> bool) -> Vec<Json> {
    pieces
        .into_iter()
        .flat_map(|piece| match piece {
            Piece::Text(text) => vec![Json::String(text)],
            Piece::Element { name, inside } if !is_known(&name) => described(inside, is_known),
            Piece::Element { name, inside } => {
                let children = described(inside, is_known);
                vec![serde_json::json!({ "element": name, "children": children })]
            }
        })
        .collect()
}

fn assert_split_as_recorded(case: &Case) {
    let given: Map<String, Json> = case.argument(1);
    let values: Vec<(&str, Value)> = given
        .iter()
        .map(|(name, sample)| (name.as_str(), value(sample)))
        .collect();
    let shown = fill(&case.argument::<String>(0), Locale::En, &values);
    // The recording gave Lingui elements for 0 to 9, so any other name has none.
    let is_known = |name: &str| name.parse::<u8>().is_ok();
    case.assert_returns(&described(pieces(&shown), is_known));
}

#[test]
fn splits_a_text_at_its_tags() {
    for case in recorded("rich-text") {
        assert_split_as_recorded(&case);
    }
}

#[test]
fn splits_random_tags_as_lingui_does() {
    each_case("random-rich-text", assert_split_as_recorded);
}

/// A screen tells its elements apart by name, such as `<branch/>` from `<0>`.
#[test]
fn an_element_keeps_the_name_of_its_tag() {
    each_case("named-tags", |case| {
        let found = pieces(&case.argument::<String>(0));
        case.assert_returns(&described(found, |_| true));
    });
}

fn assert_number_as_recorded(case: &Case) {
    let value: f64 = case.argument::<String>(0).parse().unwrap();
    let (at_least, at_most) = (case.argument(1), case.argument(2));
    case.assert_returns(&in_every_language(|locale| {
        format_decimals(locale, value, at_least, at_most)
    }));
}

#[test]
fn writes_numbers_as_the_browser_does() {
    for case in recorded("numbers") {
        assert_number_as_recorded(&case);
    }
}

/// Every other one with two decimals, as an amount of money has.
#[test]
fn writes_random_numbers_and_amounts_as_the_browser_does() {
    each_case("random-numbers", assert_number_as_recorded);
}

/// `Intl` throws here, so there is nothing to record.
#[test]
fn writes_the_decimals_it_needs_at_least_when_that_is_more_than_at_most() {
    assert_eq!(format_decimals(Locale::En, 1.25, 3, 1), "1.300");
}

#[test]
fn writes_random_percentages_as_the_browser_does() {
    each_case("random-percents", |case| {
        let value: f64 = case.argument::<String>(0).parse().unwrap();
        case.assert_returns(&in_every_language(|locale| format_percent(locale, value)));
    });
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
fn picks_the_plural_form_of_random_and_huge_counts_as_the_browser_does() {
    each_case("random-plurals", |case| {
        let count: f64 = case.argument::<String>(0).parse().unwrap();
        case.assert_returns(&in_every_language(|locale| {
            plural_form(locale, count).to_owned()
        }));
    });
}

/// A translator writes a case for each form the browser names. None of the languages has `zero` or `two`.
#[test]
fn each_language_uses_exactly_the_plural_forms_the_browser_names() {
    let counts: Vec<f64> = recorded("plurals")
        .iter()
        .map(|case| case.argument(0))
        .collect();
    each_case("plural-categories", |case| {
        let locale: Locale = case.argument(0);
        let used: BTreeSet<&str> = counts
            .iter()
            .map(|count| plural_form(locale, *count))
            .collect();
        case.assert_returns(&used);
    });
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

const DATE_FORMS: [DateForm; 15] = [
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

fn assert_date_as_recorded(case: &Case) {
    let name: String = case.argument(0);
    let form = *DATE_FORMS
        .iter()
        .find(|form| format!("{form:?}") == name)
        .unwrap();
    let moment = case.argument::<String>(1).parse().unwrap();
    case.assert_returns(&in_every_language(|locale| {
        format_date(locale, form, moment)
    }));
}

#[test]
fn writes_dates_as_the_browser_does() {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for case in recorded("dates") {
        assert_date_as_recorded(&case);
        seen.insert(case.argument(0));
    }
    assert_eq!(seen.len(), DATE_FORMS.len());
}

/// In the years 1 to 9999.
#[test]
fn writes_random_dates_as_the_browser_does() {
    each_case("random-dates", assert_date_as_recorded);
}

fn assert_relative_time_as_recorded(case: &Case) {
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

#[test]
fn writes_relative_times_as_the_browser_does() {
    for case in recorded("relative-times") {
        assert_relative_time_as_recorded(&case);
    }
}

#[test]
fn writes_random_relative_times_as_the_browser_does() {
    each_case("random-relative-times", assert_relative_time_as_recorded);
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

/// The parts of a text are put together again each time it is shown, so there are no more of them than it needs.
#[test]
fn a_number_sign_outside_a_plural_leaves_a_text_in_one_piece() {
    let text = |text: &'static str| Part::Text(text.into());
    assert_eq!(parse("Task #4 of #5"), Ok(vec![text("Task #4 of #5")]));
    let cases = vec![("other", vec![text("no. #1")])];
    assert_eq!(
        parse("{kind, select, other {no. #1}}"),
        Ok(vec![Part::Select {
            name: "kind",
            cases
        }])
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

/// The file `examples/write-texts.rs` writes for Polish. This program has Polish packed in, so the texts go to a place
/// of their own, as they do in a program without them.
#[test]
fn a_page_can_hand_over_the_texts_of_a_language() {
    let polish = include_str!(concat!(env!("OUT_DIR"), "/texts-pl.txt"));
    let shown = crate::catalog::before_and_after(crate::msg!("Cancel"), polish);
    assert_eq!(shown, ["Cancel", "Anuluj"]);
    assert!(crate::give_texts(Locale::Pl, polish.to_owned()));
}

#[test]
fn finds_no_message_for_another_text_or_context() {
    for (english, context) in [
        ("", ""),
        ("Cance", ""),
        ("Cancell", ""),
        ("cancel", ""),
        ("\u{10ffff}", ""),
        ("Cancel", "no such context"),
        // This one has a context, so it is not found without.
        ("Switch to {language}?", ""),
    ] {
        assert_eq!(Message::find(english, context), None, "{english} {context}");
    }
}

/// The macros ask this in the compiler. Here it runs, with what stops a build.
#[test]
fn a_macro_finds_the_message_with_its_context() {
    let find = |english, context| Message::must_find(english, context, "unknown", "other context");
    assert_eq!(Some(find("Cancel", "")), Message::find("Cancel", ""));
    let question = find("Switch to {language}?", "Display language prompt");
    assert_eq!(question.english(), "Switch to ?");
    let filled = question.with([("language", "Deutsch".into())]);
    assert_eq!(filled.english(), "Switch to Deutsch?");
}

#[test]
#[should_panic(expected = "the text is unknown")]
fn a_text_no_catalog_has_stops_the_build() {
    let _ = Message::must_find("Cancell", "", "the text is unknown", "another context");
}

#[test]
#[should_panic(expected = "the text has another context")]
fn a_text_with_another_context_stops_the_build() {
    let _ = Message::must_find(
        "Switch to {language}?",
        "",
        "unknown",
        "the text has another context",
    );
}

#[test]
fn only_exactly_the_placeholders_of_a_text_are_taken() {
    let takes = |message: Message, names: &[&str]| {
        catch_unwind(AssertUnwindSafe(|| message.must_take(names, "problem"))).is_ok()
    };
    let two = Message::find("Couldn't reach {failedServer}: {0}.", "").unwrap();
    assert!(takes(two, &["failedServer", "0"]));
    assert!(takes(two, &["0", "failedServer"]));
    for names in [
        &[][..],
        &["0"],
        &["failedServer"],
        &["0", "failed"],
        &["0", "failedServers"],
        &["0", "0"],
        &["0", "failedServer", "failedServer"],
        &["0", "failedServer", "more"],
    ] {
        assert!(!takes(two, names), "{names:?}");
    }
    let none = Message::find("Cancel", "").unwrap();
    assert!(takes(none, &[]));
    assert!(!takes(none, &["more"]));
}

#[test]
#[should_panic(expected = "give the placeholders")]
fn a_wrong_placeholder_stops_the_build_with_the_reason() {
    crate::msg!("Cancel").must_take(&["more"], "give the placeholders");
}

/// A list of texts can hold plain messages beside those with values.
#[test]
fn a_message_becomes_a_text_with_no_values() {
    let text = Text::from(crate::msg!("Cancel"));
    assert_eq!(text, crate::text!("Cancel"));
    assert_eq!(text.in_language(Locale::De), "Abbrechen");
}

/// A user's own text can hold as many tags as fit, and a value is filled in before the split.
#[test]
fn long_texts_are_split_and_read_to_their_end() {
    let open = "<0>".repeat(2_000);
    assert_eq!(pieces(&open), [Piece::Text(open.clone())]);
    assert_eq!(pieces(&"<0>a</0>".repeat(2_000)).len(), 2_000);

    let mut nested = "in".to_owned();
    for level in 0..50 {
        nested = format!("<{level}>{nested}</{level}>");
    }
    let mut inside = pieces(&nested);
    for level in (0..50).rev() {
        let Some(Piece::Element { name, inside: next }) = inside.pop() else {
            panic!("no element at {level}");
        };
        assert_eq!(name, level.to_string());
        inside = next;
    }
    assert_eq!(inside, [Piece::Text("in".to_owned())]);

    // Far deeper than any text of the app, and enough to use up the stack if each level took some of it.
    let mut deep = "in".to_owned();
    for level in 0..5_000 {
        deep = format!("<{level}>{deep}</{level}>");
    }
    let mut inside = pieces(&deep);
    let mut levels = 0;
    while let [Piece::Element { inside: next, .. }] = inside.as_slice() {
        inside = next.clone();
        levels += 1;
    }
    assert_eq!(levels, 64);
    let [Piece::Text(rest)] = inside.as_slice() else {
        panic!("the rest is no text");
    };
    assert!(rest.starts_with("<4935><4934>") && rest.ends_with("</4934></4935>"));

    let unfinished = "{a, select, other {".repeat(50);
    assert_eq!(parse(&unfinished), Err(MessageError::Unfinished));
    // A quote that opens and never closes is a letter, and each pair after it is one.
    let quotes = "''".repeat(2_000);
    let filled = fill(&format!("'}}{quotes}"), Locale::En, &[]);
    assert_eq!(filled, format!("'}}{}", "'".repeat(2_000)));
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

    /// The parts of a message in any order. What cannot be read stays as it is, and nothing grows past its values.
    #[test]
    fn any_mix_of_the_parts_of_a_message_ends(
        parts in prop::collection::vec(prop::sample::select(MESSAGE_PARTS), 0..40),
        locale in prop::sample::select(&Locale::ALL[..]),
    ) {
        let message = parts.concat();
        let filled = fill(&message, locale, &[("a", 1_234_567.891.into()), ("é", "שלום 🚀".into())]);
        if parse(&message).is_err() {
            prop_assert_eq!(&filled, &message);
        }
        prop_assert!(filled.len() <= message.len() * 20, "{} from {}", filled.len(), message.len());
    }

    /// A plural may be given text, whatever a user wrote.
    #[test]
    fn any_text_can_be_counted(text in "\\PC{0,8}|[+-]?(0[xXoObB])?[0-9a-fA-F.eE_ ]{0,24}") {
        let filled = fill("{a, plural, other {#}}", Locale::Fr, &[("a", text.as_str().into())]);
        prop_assert!(!filled.is_empty());
    }

    #[test]
    fn any_number_can_be_written(
        value in any::<f64>(),
        at_least in any::<u8>(),
        at_most in any::<u8>(),
        locale in prop::sample::select(&Locale::ALL[..]),
    ) {
        prop_assert!(!format_decimals(locale, value, at_least, at_most).is_empty());
        prop_assert!(format_percent(locale, value).contains('%'));
    }

    #[test]
    fn any_moment_can_be_written(
        (year, month, day) in (-9999_i16..=9999, 1_i8..=12, 1_i8..=28),
        (hour, minute, second) in (0_i8..24, 0_i8..60, 0_i8..60),
        count in any::<i64>(),
        locale in prop::sample::select(&Locale::ALL[..]),
    ) {
        let moment = jiff::civil::datetime(year, month, day, hour, minute, second, 0);
        for form in DATE_FORMS {
            let written = format_date(locale, form, moment);
            prop_assert!(!written.is_empty() && !written.contains(['{', '}']), "{form:?}: {written}");
        }
        let ago = format_relative_time(locale, RelativeStyle::Long, count, RelativeUnit::Day);
        prop_assert!(!ago.is_empty() && !ago.contains(['{', '}']), "{ago}");
    }

    /// The build stops on a broken file with the line. It never panics.
    #[test]
    fn any_file_of_texts_can_be_read(
        lines in prop::collection::vec(prop::sample::select(PO_PARTS), 0..20),
        noise in "\\PC{0,10}",
    ) {
        let _ = po::parse(&(lines.concat() + &noise));
    }
}

const MESSAGE_PARTS: &[&str] = &[
    "{a}",
    "{é}",
    "{b}",
    "{",
    "}",
    "{a, plural, ",
    "{a, select, ",
    "{é,select,",
    "one {",
    "=1 {",
    "=1234567.891 {",
    "other {",
    "other {",
    "}}",
    "offset:1 ",
    "#",
    "'",
    "''",
    "'{'",
    "'#'",
    "<0>",
    "</0>",
    "\\",
    "\\u0041",
    "\\x4",
    "é",
    "e\u{301}",
    "🚀",
    "שלום",
    "\u{a0}",
    "\n",
    " ",
    ",",
    "=",
];

const PO_PARTS: &[&str] = &[
    "msgctxt ",
    "msgid ",
    "msgstr ",
    "msgid \"a\"\n",
    "msgstr \"b\"\n",
    "\"",
    "\"\"",
    "\\",
    "\\n",
    "\n",
    "\r\n",
    "# ",
    "é",
];
