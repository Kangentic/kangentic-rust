//! The characters that look like others or cannot be seen, against what monaco marks and tells.

use kangentic_port_fixtures::load;
use kangentic_ui_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_ui_diff_editor::view::coloring::Coloring;
use kangentic_ui_diff_editor::view::text::Text;
use kangentic_ui_diff_editor::view::unusual::{Unusual, is_in_comment};

#[test]
fn finds_the_unusual_characters_of_a_text() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "unusual") {
        let text = Text::new(&case.argument::<String>(0));
        let found = Unusual::new(&case.argument::<String>(1)).find(&text);
        let found: Vec<_> = found
            .into_iter()
            .map(|range| (range.start.line, range.start.column, range.end.column))
            .collect();
        case.assert_returns(&found);
    }
}

#[test]
fn tells_why_a_character_is_marked() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "unusual-told") {
        let text = Text::new(&case.argument::<String>(0));
        let language = LanguageId::new(&case.argument::<String>(1));
        let mut coloring = Coloring::new(Known::default(), language, Theme::Dark);
        while coloring.go_on(&text) {}
        let unusual = Unusual::new(&case.argument::<String>(2));
        let told: Vec<_> = unusual
            .find(&text)
            .into_iter()
            .filter(|range| !is_in_comment(&text, &coloring, *range))
            .map(|range| {
                let message = unusual.message(&text, &coloring, range);
                let copied = message.and_then(|message| message.copied);
                (range.start.line, range.start.column, range.end.column, copied)
            })
            .collect();
        case.assert_returns(&told);
    }
}
