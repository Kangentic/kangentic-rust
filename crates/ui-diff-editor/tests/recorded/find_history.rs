//! What the field of the find widget shows of earlier searches, against recordings of monaco's own.

use kangentic_port_fixtures::load;
use kangentic_ui_diff_editor::view::find::Way;
use kangentic_ui_diff_editor::view::find_history::{History, HistoryPlace};
use serde::Deserialize;

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Type(usize, String, String),
    Other(usize, String),
}

#[test]
fn goes_through_earlier_searches_as_monaco_does() {
    for case in load(FOLDER, "find-history") {
        let mut history = History::default();
        let mut fields = [(); 2].map(|()| (HistoryPlace::default(), String::new()));
        let steps: Vec<Step> = case.argument(0);
        let shown = steps.into_iter().map(|step| {
            let (field, name, text) = match step {
                Step::Type(field, name, text) => (field, name, text),
                Step::Other(field, name) => (field, name, String::new()),
            };
            let (place, shown) = &mut fields[field];
            let found = match name.as_str() {
                "type" => Some(text),
                "note" => {
                    history.note(place, shown);
                    None
                }
                "previous" => history.go(place, shown, Way::Previous),
                _ => history.go(place, shown, Way::Next),
            };
            if let Some(found) = found {
                *shown = found;
            }
            shown.clone()
        });
        case.assert_returns(&shown.collect::<Vec<_>>());
    }
}
