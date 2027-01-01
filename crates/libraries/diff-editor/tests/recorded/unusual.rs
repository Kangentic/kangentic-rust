//! The characters that look like others or cannot be seen, against what monaco marks and tells.

use kangentic_diff_editor::ranges::{Position, Range};
use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::draw::coloring::Coloring;
use kangentic_diff_editor::view::notices::told::{Message, Word, long_line_message};
use kangentic_diff_editor::view::notices::unusual::{
    Character, Found, Unusual, is_in_comment, may_have_unusual,
};
use kangentic_diff_editor::view::text::Text;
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

#[test]
fn looks_only_where_a_text_has_more_than_plain_characters() {
    assert!(!may_have_unusual(&Text::new("let a = 1;\n\tb\r\n")));
    assert!(may_have_unusual(&Text::new("let a = 1;\nlet \u{430} = 2;")));
}

/// One that is told beside its characters too is told a character further on each side.
#[test]
fn a_message_is_told_at_its_place_alone() {
    let line = |line, start, end| Range::new(Position::new(line, start), Position::new(line, end));
    let told_at = |is_wider: bool| {
        let message = Message {
            range: line(3, 5, 8),
            words: Vec::new(),
            copied: None,
            is_wider,
        };
        assert!(!message.is_about(line(2, 5, 6)) && !message.is_about(line(4, 5, 6)));
        let columns = (1..12).filter(|column| message.is_about(line(3, *column, column + 1)));
        columns.collect::<Vec<_>>()
    };
    assert_eq!(told_at(false), [5, 6, 7]);
    assert_eq!(told_at(true), [4, 5, 6, 7, 8]);
}

/// The numbers of `MarkdownHoverParticipant.computeSync`.
#[test]
fn says_why_a_long_line_is_not_drawn_or_colored() {
    let setting = |length: usize, column: usize| {
        let place = Range::new(Position::new(1, column), Position::new(1, column + 1));
        let message = long_line_message(length, place)?;
        assert_eq!(message.range, place);
        message.words.into_iter().find_map(|word| match word {
            Word::Code(setting) => Some(setting),
            _ => None,
        })
    };
    assert_eq!(setting(10_000, 10_000), None);
    assert_eq!(setting(10_001, 9_999), None);
    let drawn = Some("editor.stopRenderingLineAfter".to_owned());
    assert_eq!(setting(10_001, 10_000), drawn);
    assert_eq!(setting(30_000, 10_000), drawn);
    let colored = Some("editor.maxTokenizationLineLength".to_owned());
    assert_eq!(setting(19_999, 9_999), None);
    assert_eq!(setting(20_000, 9_999), colored);
}
