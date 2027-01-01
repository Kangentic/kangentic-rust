//! The colors found in a text, against what monaco and its service for styles find.

use kangentic_diff_editor::view::draw::swatches::swatches;
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::load;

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

/// `LARGE_FILE_LINE_COUNT_THRESHOLD` of monaco: such a text is too large for squares.
#[test]
fn finds_no_colors_in_a_text_with_too_many_lines() {
    for (lines, found) in [(300_000, 500), (300_001, 0)] {
        let text = Text::new(&"#fff\n".repeat(lines - 1));
        assert_eq!(swatches(&text, "plaintext").len(), found);
    }
}
