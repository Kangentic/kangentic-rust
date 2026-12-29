//! What is at a height of a text, and scrolling to several cursors. The page tests compare the same with monaco.

use crate::cursor::colored;
use crate::find::FONT;
use kangentic_diff_editor::ranges::{Position, Range};
use kangentic_diff_editor::tokens::Theme;
use kangentic_diff_editor::view::cursor::Selection;
use kangentic_diff_editor::view::layout::Zone;
use kangentic_diff_editor::view::pane::{Pane, PaneOptions};
use kangentic_diff_editor::view::reveal::RevealAcross;
use kangentic_diff_editor::view::target::{Nearest, down_in_row, end_of_row, nearest, zone_at};
use kangentic_diff_editor::view::text::Text;

/// 100 lines, from "line 1" to "line 100".
fn pane() -> Pane {
    let lines: Vec<String> = (1..=100).map(|line| format!("line {line}")).collect();
    let text = Text::new(&lines.join("\n"));
    let coloring = colored(&text, "plaintext", Theme::Dark);
    let mut pane = Pane::new(text, coloring, FONT, PaneOptions::default());
    pane.set_size(400, 360);
    pane
}

fn zone(id: usize, after: usize, height: usize) -> Zone {
    Zone {
        id,
        after,
        ordinal: 0,
        height,
        min_width: 0,
    }
}

#[test]
fn finds_the_zone_at_a_height_and_the_rows_around_it() {
    let mut pane = pane();
    pane.set_zones(vec![zone(1, 0, 40), zone(2, 3, 50), zone(3, 100, 30)]);
    let at = |height: f64| {
        let zone = zone_at(&pane, height)?;
        let words = |place: Option<Position>| {
            place.map_or("none".to_owned(), |place| {
                format!("{}:{}", place.line, place.column)
            })
        };
        let all = [zone.before, zone.after, Some(zone.place)].map(words);
        Some(format!("{} {}", zone.id, all.join(" ")))
    };
    // Above the first row there is only the one below, wherever in the zone it is.
    assert_eq!(at(0.0).as_deref(), Some("1 none 1:1 1:1"));
    assert_eq!(at(39.9).as_deref(), Some("1 none 1:1 1:1"));
    assert_eq!(at(40.0), None);
    // Three rows further down, from 94 to 144.
    assert_eq!(at(93.9), None);
    assert_eq!(at(94.0).as_deref(), Some("2 3:7 4:1 3:7"));
    assert_eq!(at(118.9).as_deref(), Some("2 3:7 4:1 3:7"));
    assert_eq!(at(119.0).as_deref(), Some("2 3:7 4:1 4:1"));
    assert_eq!(at(144.0), None);
    // Below the last row there is only the one above.
    let end = 1890.0;
    assert_eq!(at(end - 0.1), None);
    assert_eq!(at(end).as_deref(), Some("3 100:9 none 100:9"));
    assert_eq!(at(end + 29.0).as_deref(), Some("3 100:9 none 100:9"));
    assert_eq!(end_of_row(&pane, 100), Position::new(100, 9));
}

#[test]
fn goes_past_a_zone_away_from_where_the_selection_began() {
    let mut pane = pane();
    pane.set_zones(vec![zone(1, 0, 40), zone(2, 3, 50)]);
    let past = |height: f64, line: usize, column: usize| {
        zone_at(&pane, height)?.past(Position::new(line, column))
    };
    let (before, after) = (Position::new(3, 7), Position::new(4, 1));
    assert_eq!(past(100.0, 10, 1), Some(before));
    assert_eq!(past(100.0, 4, 1), Some(before));
    assert_eq!(past(100.0, 3, 7), Some(after));
    assert_eq!(past(140.0, 1, 1), Some(after));
    assert_eq!(past(10.0, 5, 1), None);
}

#[test]
fn takes_the_nearer_end_of_a_character() {
    // Columns 1 to 6, ten pixels each. The fourth character goes back, as one from right to left does.
    let left = |column: usize| [0.0, 10.0, 20.0, 40.0, 30.0, 50.0].get(column - 1).copied();
    let at = |across: f64, column: usize| {
        let found = nearest(across, column, 6, left)?;
        Some([found.column, found.from, found.to])
    };
    assert_eq!(at(10.9, 2), Some([2, 2, 2]));
    assert_eq!(at(9.1, 2), Some([2, 2, 2]));
    assert_eq!(at(11.0, 2), Some([2, 2, 3]));
    assert_eq!(at(14.9, 2), Some([2, 2, 3]));
    assert_eq!(at(15.0, 2), Some([3, 2, 3]));
    assert_eq!(at(4.0, 2), Some([1, 1, 2]));
    // Nothing is before the first column or after the last.
    assert_eq!(at(-5.0, 1), Some([1, 1, 1]));
    assert_eq!(at(55.0, 6), Some([6, 6, 6]));
    assert_eq!(at(45.0, 6), Some([6, 5, 6]));
    // Column 5 is left of column 4.
    assert_eq!(at(33.0, 5), Some([5, 4, 5]));
    assert_eq!(at(37.0, 5), Some([4, 4, 5]));
    // Further away than the characters beside it, it is the place itself.
    assert_eq!(at(90.0, 2), Some([2, 2, 2]));
    let alone = |column: usize| (column == 2).then_some(10.0);
    let same = Nearest {
        column: 2,
        from: 2,
        to: 2,
    };
    assert_eq!(nearest(15.0, 2, 6, alone), Some(same));
    assert_eq!(nearest(15.0, 3, 6, alone), None);
}

#[test]
fn asks_in_the_middle_of_the_row_and_inside_of_the_view() {
    // The view starts 40 pixels down the window, is 360 high, and is scrolled by 100.
    let at =
        |own: f64, row_top: usize| down_in_row(40.0 + own, own + 100.0, row_top, (40.0, 360.0));
    let same = |one: f64, other: f64| assert!((one - other).abs() < 1e-9, "{one} {other}");
    // The row from 108 to 126 has its middle at 117.
    same(at(10.0, 108), 57.0);
    same(at(25.0, 108), 57.0);
    // Rows that are cut off at the top and at the bottom.
    same(at(1.0, 90), 41.0);
    same(at(1.0, 91), 41.0);
    same(at(1.0, 92), 41.0);
    same(at(2.0, 93), 42.0);
    same(at(359.0, 450), 399.0);
    same(at(359.0, 451), 399.0);
    same(at(359.0, 452), 399.0);
}

#[test]
fn scrolls_to_all_cursors_when_they_fit() {
    let select = |lines: &[usize]| {
        let mut pane = pane();
        pane.select_several(lines.iter().map(|line| Selection {
            anchor: Position::new(*line, 1),
            cursor: Position::new(*line, 3),
        }));
        let pieces = pane.reveal_cursors();
        let lines = pieces.map(|pieces| pieces.iter().map(|piece| piece.start.line).collect());
        (lines, pane.down().position())
    };
    // 20 rows are in view, and five below a place are kept free when there is room.
    let (near, far): ((Option<Vec<usize>>, i64), _) = (select(&[2, 6]), select(&[2, 60]));
    assert_eq!(near, (Some(vec![2, 6]), 0));
    assert_eq!(far, (None, 0));
    let (lines, down) = select(&[43, 40]);
    assert_eq!(lines, Some(vec![43, 40]));
    assert!((43 * 18 - 360..=39 * 18).contains(&down), "{down}");
}

#[test]
fn several_pieces_have_to_fit_across() {
    let moved = |count: usize, edges: (f64, f64), by_mouse: bool| {
        let mut pane = pane();
        pane.saw_rows(3000, true);
        let piece = Range::new(Position::new(1, 1), Position::new(1, 2));
        let reveal = RevealAcross {
            pieces: vec![piece; count],
            by_mouse,
            across: 0,
            down: (0, 0),
        };
        pane.reveal_edges(&reveal, edges, 30);
        pane.across().position()
    };
    assert_eq!(moved(1, (10.0, 20.0), false), 0);
    assert!(moved(1, (10.0, 2000.0), false) > 0 || moved(1, (1500.0, 2000.0), false) > 0);
    assert_eq!(moved(2, (10.0, 2000.0), false), 0);
    let several = moved(2, (1900.0, 2000.0), false);
    assert!(several > 1600, "{several}");
    // By the mouse there is no room beside it.
    assert_eq!(several - moved(2, (1900.0, 2000.0), true), 30);
}
