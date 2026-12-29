use jiff::tz::TimeZone;
use kangentic_shared_domain::js;
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::each_case;

#[test]
fn writes_numbers_with_fixed_digits() {
    each_case("to-fixed", |case| {
        let value = case.argument::<kangentic_shared_types::Number>(0).get();
        case.assert_returns(&[0, 1, 2, 3].map(|digits| js::to_fixed(value, digits)));
    });
    // A recording cannot hold -0.
    assert_eq!(js::to_fixed(-0.0, 1), "0.0");
}

#[test]
fn reads_and_writes_dates() {
    each_case("date-parse", |case| {
        case.assert_returns(&js::parse_date(&case.argument::<String>(0), &TimeZone::UTC));
    });
    let new_york = TimeZone::get("America/New_York").unwrap();
    each_case("date-parse-local", |case| {
        case.assert_returns(&js::parse_date(&case.argument::<String>(0), &new_york));
    });
    let time = "2026-08-04T12:00:00.0019Z".parse().unwrap();
    assert_eq!(js::to_iso_string(time), "2026-08-04T12:00:00.001Z");
}

#[test]
fn knows_javascripts_spaces() {
    assert_eq!(js::trim("\u{FEFF}\u{A0}\n a\u{85} \u{2028}"), "a\u{85}");
    let space = regex::Regex::new(&format!("^{}$", js::SPACE)).unwrap();
    for character in '\0'..=char::MAX {
        assert_eq!(
            js::is_space(character),
            space.is_match(character.encode_utf8(&mut [0; 4])),
            "{character:?}"
        );
    }
}

#[test]
fn cuts_by_utf16_units() {
    assert_eq!(js::length("a🚀é"), 4);
    assert_eq!(js::first_units("a🚀é", 2), "a");
    assert_eq!(js::first_units("a🚀é", 3), "a🚀");
    assert_eq!(js::first_units("a🚀é", 9), "a🚀é");
    assert_eq!(js::first_units("a", 0), "");
}

/// Half an emoji at the cut is what the original writes and sends for it.
#[test]
fn keeps_half_an_emoji_at_a_cut_as_one_unit() {
    each_case("cut-text", |case| {
        let (text, units): (String, usize) = (case.argument(0), case.argument(1));
        case.assert_returns(&js::cut(&text, units));
        case.assert_returns(&js::cut_to_string(&text, units));
    });
}

#[test]
fn reads_numbers_as_javascript_does() {
    each_case("number-of-text", |case| {
        let number = js::to_number(&case.argument::<String>(0)).unwrap_or(f64::NAN);
        case.assert_returns(&kangentic_shared_types::Number::new(number).to_string());
    });
}

#[test]
fn takes_the_same_values_for_true() {
    each_case("is-truthy", |case| {
        let value: Value = case.argument(0);
        case.assert_returns(&js::is_truthy(&value));
        case.assert_returns(&js::is_truthy_if_any(Some(&value)));
    });
    assert!(!js::is_truthy_if_any(None));
}

#[test]
fn a_number_that_is_none_wins_over_the_other() {
    assert!(js::max(f64::NAN, 1.0).is_nan() && js::max(1.0, f64::NAN).is_nan());
    assert!(js::min(f64::NAN, 1.0).is_nan() && js::min(1.0, f64::NAN).is_nan());
    assert_eq!((js::max(-1.0, 2.0), js::min(-1.0, 2.0)), (2.0, -1.0));
}

#[test]
fn decodes_what_node_decodes() {
    each_case("from-base64", |case| {
        case.assert_returns(&js::from_base64(&case.argument::<String>(0)));
    });
}

/// The expected texts are what Node writes for the same objects.
#[test]
fn writes_json_as_javascript_does() {
    let value = json!({ "b": [], "10": 1.0, "2": { "x": null }, "01": "\u{7}\u{7f}\"é", "a": {} });
    assert_eq!(
        js::stringify(&value),
        "{\"2\":{\"x\":null},\"10\":1,\"b\":[],\"01\":\"\\u0007\u{7f}\\\"é\",\"a\":{}}"
    );
    assert_eq!(
        js::stringify_pretty(&json!({ "a": [1, { "b": 1e21 }], "c": [] })),
        "{\n  \"a\": [\n    1,\n    {\n      \"b\": 1e+21\n    }\n  ],\n  \"c\": []\n}"
    );
    // JavaScript holds whole numbers up to 2^53.
    assert_eq!(
        js::stringify(&json!([
            9_007_199_254_740_991_i64,
            9_007_199_254_740_993_i64,
            -9_007_199_254_740_993_i64,
            u64::MAX,
            i64::MIN
        ])),
        "[9007199254740991,9007199254740992,-9007199254740992,18446744073709552000,-9223372036854776000]"
    );
}

proptest! {
    #[test]
    fn reads_back_the_json_it_wrote(text in ".*", number in -1_000_000..1_000_000_i64, flag: bool) {
        let value = json!({ text.as_str(): [number, flag, { "t": text }], "7": null });
        for written in [js::stringify(&value), js::stringify_pretty(&value)] {
            prop_assert_eq!(serde_json::from_str::<Value>(&written).unwrap(), value.clone());
        }
    }

    #[test]
    fn a_cut_text_is_never_too_long(text in ".*", units in 0..20_usize) {
        let cut = js::first_units(&text, units);
        prop_assert!(text.starts_with(cut) && js::length(cut) <= units);
    }
}
