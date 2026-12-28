//! The characters that look like others or cannot be seen, against what monaco marks and tells.

use kangentic_diff_editor::ranges::Range;
use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::coloring::Coloring;
use kangentic_diff_editor::view::text::Text;
use kangentic_diff_editor::view::unusual::{Character, Found, Unusual, is_in_comment};
use kangentic_port_fixtures::load;

/// The recordings have none where there are too many.
fn all(found: Found) -> Vec<Range> {
    match found {
        Found::All(found) => found,
        Found::Many(_) => Vec::new(),
    }
}

#[test]
fn finds_the_unusual_characters_of_a_text() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "unusual") {
        let text = Text::new(&case.argument::<String>(0));
        let found = Unusual::new(&case.argument::<String>(1)).find(&text);
        let found: Vec<_> = all(found)
            .into_iter()
            .map(|range| (range.start.line, range.start.column, range.end.column))
            .collect();
        case.assert_returns(&found);
    }
}

/// The link of a message has to say which character it asks about.
fn asks_about(text: &Text, range: Range, told: &str) {
    let url = told.split("[Adjust settings](").nth(1).unwrap();
    let asked = Character::from_url(url.split(' ').next().unwrap()).unwrap();
    let character = text.between(range, "\n").chars().next().unwrap();
    let name = format!("Exclude U+{:04x} ", u32::from(character));
    let choices = asked.choices();
    assert!(
        choices.iter().any(|choice| choice.starts_with(&name)),
        "{choices:?}"
    );
}

#[test]
fn tells_why_a_character_is_marked() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "unusual-told") {
        let text = Text::new(&case.argument::<String>(0));
        let language = LanguageId::new(&case.argument::<String>(1));
        let mut coloring = Coloring::new(Known::default(), language, Theme::Dark);
        while coloring.go_on(&text) {}
        let unusual = Unusual::new(&case.argument::<String>(2));
        let told: Vec<_> = all(unusual.find(&text))
            .into_iter()
            .filter(|range| !is_in_comment(&text, &coloring, *range))
            .map(|range| {
                let message = unusual.message(&text, &coloring, range);
                let copied = message.and_then(|message| message.copied);
                asks_about(&text, range, copied.as_deref().unwrap());
                (
                    range.start.line,
                    range.start.column,
                    range.end.column,
                    copied,
                )
            })
            .collect();
        case.assert_returns(&told);
    }
}
