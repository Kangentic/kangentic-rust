//! What is copied from the two sides of a diff.
#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails its test"
)]

use kangentic_port_fixtures::{Case, load};
use kangentic_ui_changes::diff_clipboard::*;
use serde::Serialize;
use serde_json::{Value, json};

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}

struct Side {
    has_focus: bool,
    text: String,
}

impl Side {
    fn read(value: &Value) -> Self {
        Self {
            has_focus: value["focus"].as_bool().unwrap(),
            text: value["text"].as_str().unwrap_or_default().to_owned(),
        }
    }
}

impl DiffSide for Side {
    fn has_text_focus(&self) -> bool {
        self.has_focus
    }
    fn selected_text(&self) -> String {
        self.text.clone()
    }
}

#[test]
fn diff_selection() {
    check("diff-selection", |case| {
        let modified = Side::read(&case.argument(0));
        let original = Side::read(&case.argument(1));
        let preferred = case.argument::<Option<Value>>(2).as_ref().map(Side::read);
        let preferred = preferred.as_ref().map(|side| side as &dyn DiffSide);
        let mut copied: Vec<String> = Vec::new();
        copy_diff_selection(&modified, &original, preferred, |text| {
            copied.push(text.to_owned())
        });
        json!([
            get_diff_selection_text(&modified, &original, preferred),
            copied
        ])
    });
}
