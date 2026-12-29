//! The colors a terminal is drawn with, against the original's theme service.

use kangentic_port_fixtures::load;
use kangentic_terminal_view::draw::color::{Color, Colors, Theme};
use kangentic_terminal_view::model::Event;
use kangentic_terminal_view::model::color_code::ColorRequest;
use serde_json::json;

use super::draw::theme;
use super::grid::open;

/// The app reads the colors of the settings this way, and writes them into the page's styles.
#[test]
fn reads_and_writes_a_color_of_the_page_as_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "css-color") {
        let color = Color::parse(&case.argument::<String>(0)).unwrap();
        case.assert_returns(&(color.0, color.to_string()));
    }
}

/// The page asks the browser about these, which knows names and every other form.
#[test]
fn leaves_every_other_form_of_a_color_to_the_browser() {
    for text in [
        "",
        "#",
        "#12",
        "#12345",
        "#1234567",
        "#123456789",
        "#ggg",
        "#+12345",
        "red",
        "transparent",
        "rgb(1, 2)",
        "rgb(1, 2, 3",
        "rgba(1, 2, 3, x)",
        "rgba(1, 2, 3, 1, 1)",
        "hsl(1, 2, 3)",
    ] {
        assert_eq!(Color::parse(text), None, "{text}");
    }
}

fn all(colors: &Colors) -> Vec<String> {
    let Colors {
        foreground,
        background,
        cursor,
        cursor_accent,
        selection,
        selection_inactive,
        slider,
        palette,
        ..
    } = colors;
    [
        foreground,
        background,
        cursor,
        cursor_accent,
        selection,
        selection_inactive,
    ]
    .into_iter()
    .chain(slider)
    .chain(palette)
    .map(|color| format!("{:08x}", color.0))
    .collect()
}

/// With no theme and with the app's, and after a program set, asked for and put back some of them.
#[test]
fn has_and_changes_its_colors_as_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "theme-colors") {
        let theme = if case.argument(0) {
            theme()
        } else {
            Theme::default()
        };
        let mut colors = Colors::from(&theme);
        let before = all(&colors);
        let pieces: Vec<String> = case.argument(1);
        if pieces.is_empty() {
            case.assert_returns(&json!({ "colors": before }));
            continue;
        }
        let mut terminal = open([80, 24], 1000);
        let mut replies = Vec::new();
        for piece in &pieces {
            terminal.write(piece);
            for event in terminal.take_events() {
                if let Event::Colors(requests) = event {
                    replies.extend(colors.apply(&theme, &requests));
                }
            }
        }
        let changed: Vec<String> = all(&colors)
            .iter()
            .zip(&before)
            .enumerate()
            .filter(|(_, (now, before))| now != before)
            .map(|(index, (now, _))| format!("{index} {now}"))
            .collect();
        case.assert_returns(&json!({ "replies": replies, "changed": changed }));
    }
}

/// The parser asks only for colors there are. A page that asks for another one gets no answer and no fault.
#[test]
fn answers_nothing_for_a_color_there_is_none_of() {
    let mut colors = Colors::from(&theme());
    let before = all(&colors);
    let requests = [ColorRequest::Report(999), ColorRequest::Report(1)];
    assert_eq!(
        colors.apply(&theme(), &requests),
        ["\x1b]4;1;rgb:c5c5/0f0f/1f1f\x1b\\"]
    );
    assert_eq!(all(&colors), before);
}
