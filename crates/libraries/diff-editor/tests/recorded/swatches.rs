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

/// Better than the original: a full alpha written as `1.0` has its square in `rgba` too. Monaco knows it only in `hsla`.
/// No recording has one.
#[test]
fn finds_a_color_with_a_full_alpha_however_it_is_written() {
    let found = |line: &str| {
        let found = swatches(&Text::new(line), "typescript").into_iter();
        let found = found.map(|swatch| (swatch.place.column, swatch.color));
        found.collect::<Vec<_>>()
    };
    let one = |line: &str| found(line).into_iter().next().map(|(_, color)| color);
    for name in ["rgba(255, 0, 0", "hsla(0, 100%, 50%"] {
        let usual = one(&format!("{name}, 1)"));
        assert!(usual.is_some(), "{name}");
        for alpha in ["1.", "1.0", "1.000"] {
            assert_eq!(one(&format!("{name}, {alpha})")), usual, "{name} {alpha}");
        }
        // More than full is no color.
        assert!(found(&format!("{name}, 1.5)")).is_empty());
    }
    assert_eq!(
        found("a = rgba(255, 0, 0, 1.0)"),
        [(5, "rgba(255, 0, 0, 1)".to_owned())]
    );
}

/// `LARGE_FILE_LINE_COUNT_THRESHOLD` of monaco: such a text is too large for squares.
#[test]
fn finds_no_colors_in_a_text_with_too_many_lines() {
    for (lines, found) in [(300_000, 500), (300_001, 0)] {
        let text = Text::new(&"#fff\n".repeat(lines - 1));
        assert_eq!(swatches(&text, "plaintext").len(), found);
    }
}
