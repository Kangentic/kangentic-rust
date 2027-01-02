//! Which lines stay at the top, compared with what monaco keeps there.

use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::draw::coloring::Coloring;
use kangentic_diff_editor::view::draw::line::SpaceSigns;
use kangentic_diff_editor::view::draw::sticky::{
    StickyLines, blocks_by_indent, nested, sticky_lines,
};
use kangentic_diff_editor::view::pane::{Font, Pane, PaneOptions, ROW_HEIGHT};
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::load;
use serde_json::{Value, json};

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

/// A text in a view so many pixels high, whose lines wrap at a column or not at all.
fn pane_of(text: &str, language: LanguageId, column: Option<i64>, height: i64) -> Pane {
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
    let options = PaneOptions {
        wraps: column.is_some(),
        has_glyphs: false,
    };
    let coloring = Coloring::new(Known::default(), language, Theme::Dark);
    let mut pane = Pane::new(Text::new(text), coloring, font, options);
    // Five digits and the signs, the bar at the right, the cursor, and the column of the wrapping sign.
    let width = 35 + 10 + 14 + 2 + (column.unwrap_or(100) + 1) * 7;
    pane.set_size(width, height);
    if let Some(column) = column {
        assert_eq!(pane.sizes().wraps_at, usize::try_from(column).ok());
    }
    pane
}

/// What stays at the top of a pane when it is scrolled to each of these places.
fn sticky_at(mut pane: Pane, language: LanguageId, tops: &[i64]) -> Vec<StickyLines> {
    let blocks = nested(&blocks_by_indent(pane.text(), language));
    let sticky = tops.iter().map(|top| {
        pane.scroll_down(*top);
        sticky_lines(&pane, &blocks)
    });
    sticky.collect()
}

/// Better than the original: a block that goes to the end of the text stays at the top as any other does. Monaco never
/// keeps one. So each place where such a block is in view is compared with what monaco keeps there once the text has a line
/// more, `end`, below all blocks.
#[test]
fn keeps_the_lines_at_the_top_that_monaco_keeps() {
    let mut better = 0;
    let above_an_end = load(FOLDER, "sticky-lines-above-an-end");
    let cases = load(FOLDER, "sticky-lines");
    assert_eq!(cases.len(), above_an_end.len());
    for (number, (case, longer)) in cases.into_iter().zip(above_an_end).enumerate() {
        let text: String = case.argument(0);
        let language = LanguageId::new(&case.argument::<String>(1));
        let pane = |text: &str| pane_of(text, language, case.argument(2), case.argument(3));
        let own = pane(&text);
        let last_line = own.text().count();
        let height = i64::try_from(own.rows().count() * ROW_HEIGHT).unwrap_or(0);
        let most = (height - own.sizes().height).max(0);
        let positions: Vec<i64> = case.argument(4);
        let tops: Vec<i64> = positions.iter().map(|place| *place.min(&most)).collect();
        let recorded = case.returned();
        let mut recorded: Vec<Value> = recorded
            .and_then(|recorded| recorded.as_array().cloned())
            .unwrap_or_default();
        assert_eq!(recorded.len(), tops.len());
        let ours = sticky_at(own, language, &tops);
        let longer: Vec<(i64, Vec<usize>, Vec<usize>, i64)> =
            serde_json::from_value(longer.returned().unwrap()).unwrap();
        assert_eq!(longer.len(), tops.len());
        let read = |top: i64, sticky: &StickyLines| {
            let (first, after): (Vec<_>, Vec<_>) = sticky.blocks.iter().copied().unzip();
            json!([top, first, after, sticky.shift])
        };
        for (index, (top, first, mut after, shift)) in longer.into_iter().enumerate() {
            if after.iter().all(|after| *after <= last_line) {
                continue;
            }
            for after in &mut after {
                *after = last_line.min(*after);
            }
            let right = json!([top, first, after, shift]);
            assert_ne!(recorded[index], right, "case {number}");
            recorded[index] = right;
            better += 1;
        }
        let ours = tops.iter().zip(&ours);
        let ours: Vec<Value> = ours.map(|(top, sticky)| read(*top, sticky)).collect();
        assert_eq!(ours, recorded, "case {number}");
    }
    assert!(better > 0);
}

#[test]
fn keeps_the_first_line_of_a_block_that_goes_to_the_end_of_the_text() {
    let language = LanguageId::new("python");
    let text = format!("class One:\n{}", ["    two()"; 9].join("\n"));
    let pane = pane_of(&text, language, None, 100);
    let found = sticky_at(pane, language, &[0, 40, 80]);
    let found: Vec<_> = found
        .into_iter()
        .map(|sticky| (sticky.blocks, sticky.shift))
        .collect();
    // There is no line after the block, so Shift goes to the last one.
    let stays = (vec![(1, 10)], 0);
    assert_eq!(found, [(Vec::new(), 0), stays.clone(), stays]);
}
