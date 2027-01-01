//! Dark or light text on a color.

use kangentic_port_fixtures::load;
use kangentic_ui_task_detail::completed::readable_text::{prefers_dark_text, readable_text_on};
use serde_json::json;

#[test]
fn picks_the_color_of_text() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "readable-text") {
        let color: String = case.argument(0);
        case.assert_returns(&json!({
            "dark": prefers_dark_text(&color), "text": readable_text_on(&color),
        }));
    }
}
