use kangentic_i18n::{Locale, msg, text};
use kangentic_shared_domain::i18n::*;
use serde_json::Value;

use crate::{assert_constant, each_case, text as argument_text};

fn codes(case: &kangentic_port_fixtures::Case, index: usize) -> Vec<Locale> {
    let codes: Vec<String> = case.argument(index);
    codes
        .iter()
        .map(|code| Locale::from_code(code).unwrap())
        .collect()
}

#[test]
fn lists_the_languages() {
    let list: Vec<_> = Locale::ALL
        .into_iter()
        .map(|locale| {
            (
                app_locale(locale).as_str(),
                locale_native_name(locale),
                locale_display_code(locale),
                SHIPPED_LOCALES.contains(&locale),
            )
        })
        .collect();
    assert_constant("locale-list", &list);
    assert_constant(
        "locale-constants",
        &(
            SOURCE_LOCALE.code(),
            LOCALE_ARGUMENT_PREFIX,
            SHIPPED_LOCALES.map(Locale::code),
        ),
    );
    each_case("is-app-locale", |case| {
        let value: Value = case.argument(0);
        case.assert_returns(&value.as_str().and_then(Locale::from_code).is_some());
    });
}

#[test]
fn picks_the_language_to_start_in() {
    each_case("read-locale-argument", |case| {
        case.assert_returns(&read_locale_argument(&case.argument::<Vec<String>>(0)).code());
    });
    each_case("match-system-locale", |case| {
        let found = match_system_locale(&case.argument::<Vec<String>>(0), &codes(case, 1));
        case.assert_returns(&found.map(Locale::code));
    });
    each_case("resolve-active-locale", |case| {
        let resolved = resolve_active_locale(argument_text(case, 0).as_deref(), &codes(case, 1));
        case.assert_returns(&resolved.code());
    });
}

#[test]
fn offers_the_systems_language_once() {
    each_case("compute-language-suggestion", |case| {
        let input: Value = case.argument(0);
        let list = |key: &str| -> Option<Vec<String>> {
            serde_json::from_value(input[key].clone()).unwrap()
        };
        let shipped: Option<Vec<Locale>> = list("shippedLocales").map(|codes| {
            codes
                .iter()
                .filter_map(|code| Locale::from_code(code))
                .collect()
        });
        let suggestion = compute_language_suggestion(LanguageSuggestionInput {
            system_languages: &list("systemLanguages").unwrap(),
            has_display_language: !input["displayLanguage"].is_null(),
            has_answered_language_suggestion: input["hasAnsweredLanguageSuggestion"] == true,
            shipped_locales: shipped.as_deref().unwrap_or(&SHIPPED_LOCALES),
        });
        case.assert_returns(&suggestion.map(Locale::code));
    });
}

#[test]
fn a_plain_text_stays_as_it_is() {
    let plain = LocalizedText::from("https://example.com");
    assert_eq!(plain.in_language(Locale::De), "https://example.com");
    let message = LocalizedText::from(msg!("Cancel"));
    assert_eq!(
        (message.english(), message.in_language(Locale::De)),
        ("Cancel".to_owned(), "Abbrechen".to_owned())
    );
    let numbered = LocalizedText::from(text!("Command Terminal {slotNumber}", slotNumber = 2));
    assert_eq!(numbered.show(), "Command Terminal 2");
}
