//! The colors found in a text, against what monaco and its service for styles find.

use kangentic_port_fixtures::load;
use kangentic_ui_diff_editor::view::swatches::swatches;
use kangentic_ui_diff_editor::view::text::Text;

#[test]
fn finds_the_colors_of_a_text() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "swatches") {
        let text = Text::new(&case.argument::<String>(0));
        let found = swatches(&text, &case.argument::<String>(1));
        let found: Vec<_> = found
            .into_iter()
            .map(|swatch| (swatch.place.line, swatch.place.column, swatch.color))
            .collect();
        case.assert_returns(&found);
    }
}
