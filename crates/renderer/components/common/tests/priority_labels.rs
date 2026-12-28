//! The cases of `tests/unit/priority-labels.test.ts`, with the app's German in place of the test's French.
//! They have a program of their own, because the language is the whole program's.

use kangentic_i18n::{Locale, set_language};
use kangentic_shared_types::DEFAULT_PRIORITY_CONFIG;
use kangentic_ui_common::backlog::priority_labels::{
    display_priority_label, stored_priority_label,
};

#[test]
fn a_priority_is_shown_in_the_language_of_the_user_and_stored_in_english() {
    let typed = ["Blocker", "low", "Low ", "Priority", "Priority 3 extra", ""];
    let own = ["Priority 5", "Priority 12"];
    let seeded = DEFAULT_PRIORITY_CONFIG
        .iter()
        .map(|priority| priority.label);
    let stored: Vec<&str> = seeded.chain(own).collect();

    for label in stored.iter().copied().chain(typed) {
        assert_eq!(display_priority_label(label), label);
        assert_eq!(stored_priority_label(label), label);
    }

    set_language(Locale::De);
    for (label, shown) in [
        ("None", "Keine"),
        ("Low", "Niedrig"),
        ("Urgent", "Dringend"),
        ("Priority 5", "Priorität 5"),
    ] {
        assert_eq!(display_priority_label(label), shown);
        assert_eq!(stored_priority_label(shown), label);
    }
    for label in typed {
        assert_eq!(display_priority_label(label), label);
    }
    for label in ["Blockierend", "Priorität ", "Priorität 9 bis"] {
        assert_eq!(stored_priority_label(label), label);
    }
    for label in stored {
        assert_eq!(stored_priority_label(&display_priority_label(label)), label);
    }
}
