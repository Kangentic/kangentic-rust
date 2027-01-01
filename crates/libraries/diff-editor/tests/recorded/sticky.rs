//! Which lines stay at the top, compared with what monaco keeps there.

use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::draw::coloring::Coloring;
use kangentic_diff_editor::view::draw::line::SpaceSigns;
use kangentic_diff_editor::view::draw::sticky::{blocks_by_indent, nested, sticky_lines};
use kangentic_diff_editor::view::pane::{Font, Pane, PaneOptions, ROW_HEIGHT};
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::load;
use serde_json::json;

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn finds_the_blocks_monaco_finds() {
    for case in load(FOLDER, "blocks") {
        let lines = case.argument::<Vec<String>>(0).join("\n");
        let text = Text::new(&vec![lines; case.argument(1)].join("\n"));
        let blocks = blocks_by_indent(&text, LanguageId::new(&case.argument::<String>(2)));
        if blocks.len() > 200 {
            let (first, last) = (&blocks[..5], &blocks[blocks.len() - 5..]);
            case.assert_returns(&json!([blocks.len(), first, last]));
        } else {
            case.assert_returns(&blocks);
        }
    }
}

#[test]
fn keeps_the_lines_at_the_top_that_monaco_keeps() {
    let font = Font {
        half: 7.0,
        full: 14.0,
        space: 7.0,
        digit: 7.0,
        is_monospace: true,
        space_signs: SpaceSigns {
            dot: 0xB7,
            half_arrow: true,
            each_by_itself: false,
            space_width: None,
        },
        is_linux: false,
    };
    for case in load(FOLDER, "sticky-lines") {
        let language = LanguageId::new(&case.argument::<String>(1));
        let column: Option<i64> = case.argument(2);
        let options = PaneOptions {
            wraps: column.is_some(),
            has_glyphs: false,
        };
        let text = Text::new(&case.argument::<String>(0));
        let coloring = Coloring::new(Known::default(), language, Theme::Dark);
        let mut pane = Pane::new(text, coloring, font, options);
        // Five digits and the signs, the bar at the right, the cursor, and the column of the wrapping sign.
        let width = 35 + 10 + 14 + 2 + (column.unwrap_or(100) + 1) * 7;
        pane.set_size(width, case.argument(3));
        if let Some(column) = column {
            assert_eq!(pane.sizes().wraps_at, usize::try_from(column).ok());
        }
        let blocks = nested(&blocks_by_indent(pane.text(), language));
        let height = i64::try_from(pane.rows().count() * ROW_HEIGHT).unwrap_or(0);
        let most = (height - pane.sizes().height).max(0);
        let positions: Vec<i64> = case.argument(4);
        let read = positions.into_iter().map(|position| {
            let top = position.min(most);
            pane.scroll_down(top);
            let sticky = sticky_lines(&pane, &blocks);
            let (first, after): (Vec<_>, Vec<_>) = sticky.blocks.into_iter().unzip();
            json!([top, first, after, sticky.shift])
        });
        case.assert_returns(&read.collect::<Vec<_>>());
    }
}
