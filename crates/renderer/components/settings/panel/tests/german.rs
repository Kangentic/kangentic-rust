//! The search in another language. In a program of its own, because the language is one for the whole program.

use kangentic_i18n::{Locale, set_language};
use kangentic_ui_settings_panel::settings::settings_registry::registry_of;
use kangentic_ui_settings_panel::settings::settings_search::compute_search_results;

/// The cases of "matches the text as translated" in `settings-search.test.ts`, with the app's own German.
#[test]
fn search_reads_the_texts_as_they_show() {
    let row = registry_of(false).find(|setting| setting.id == "displayLanguage");
    let Some(row) = row else {
        unreachable!("the settings have a language")
    };
    let finds = |query: &str| {
        compute_search_results(query, registry_of(false))
            .matching_ids
            .contains("displayLanguage")
    };
    let german = |text: String| text.to_lowercase();
    let label = german(row.label.in_language(Locale::De));
    let section = row
        .section
        .map(|section| german(section.in_language(Locale::De)));
    let section = section.unwrap_or_default();
    assert_ne!(label, "language");
    assert_ne!(section, "display language");
    assert!(!finds(&section));

    set_language(Locale::De);
    assert!(finds(&label));
    assert!(finds(&section));
    assert!(finds("neustart"));
    // The keywords stay English, also beside a word of the other language.
    assert!(finds("translation"));
    assert!(finds(&format!("{label} translation")));

    set_language(Locale::En);
    assert!(!finds("neustart"));
    assert!(finds("language"));
}
