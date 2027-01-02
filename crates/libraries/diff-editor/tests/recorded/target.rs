//! What is at a height of a text, and scrolling to several cursors. The page tests compare the same with monaco.

use std::rc::Rc;

use crate::cursor::colored;
use crate::find::FONT;
use crate::overlays::Columns;
use kangentic_diff_editor::ranges::{Position, Range};
use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::cursor::Selection;
use kangentic_diff_editor::view::cursor::target::{
    Nearest, down_in_row, end_of_row, nearest, zone_at,
};
use kangentic_diff_editor::view::draw::coloring::Coloring;
use kangentic_diff_editor::view::draw::layout::Zone;
use kangentic_diff_editor::view::draw::overlays::{Decoration, Look};
use kangentic_diff_editor::view::pane::{Owner, Pane, PaneOptions};
use kangentic_diff_editor::view::reveal::RevealAcross;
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

/// Better than the original: above the first line it is 0. Monaco says 1 there, as it does below the first line, and then
/// the app cannot tell lines that were removed at the very top from those below line 1.
#[test]
fn knows_the_line_above_a_zone() {
    let mut pane = pane();
    pane.set_zones(vec![zone(1, 0, 40), zone(2, 1, 50), zone(3, 100, 30)]);
    let above = |pane: &Pane, height: f64| zone_at(pane, height).map(|zone| zone.line_above(pane));
    assert_eq!(above(&pane, 10.0), Some(0));
    // The first row goes from 40 to 58.
    assert_eq!(above(&pane, 50.0), None);
    assert_eq!(above(&pane, 60.0), Some(1));
    assert_eq!(above(&pane, 40.0 + 50.0 + 1800.0), Some(100));
    // It counts in lines of the text, and not in rows.
    let words = "word ".repeat(30);
    pane.replace(
        &[words.as_str(); 5].join("\n"),
        colored(&Text::new("a"), "plaintext", Theme::Dark),
    );
    pane.set_options(PaneOptions {
        wraps: true,
        has_glyphs: false,
    });
    let rows = pane.rows().count() / 5;
    assert!(rows > 1);
    pane.set_zones(vec![zone(1, 2 * rows, 40)]);
    let top = i32::try_from(2 * rows * 18).unwrap();
    assert_eq!(above(&pane, f64::from(top) + 5.0), Some(2));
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
    // One that is wider than the view is shown from 30 pixels before its start.
    assert_eq!(moved(1, (10.0, 2000.0), false), 0);
    assert_eq!(moved(1, (1500.0, 2000.0), false), 1470);
    assert_eq!(moved(2, (10.0, 2000.0), false), 0);
    let several = moved(2, (1900.0, 2000.0), false);
    assert!(several > 1600, "{several}");
    // By the mouse there is no room beside it.
    assert_eq!(several - moved(2, (1900.0, 2000.0), true), 30);
}

#[test]
fn keeps_its_place_in_the_text_when_the_rows_change() {
    let words = "word ".repeat(30);
    let mut pane = pane();
    pane.replace(
        &[words.as_str(); 60].join("\n"),
        colored(&Text::new("a"), "plaintext", Theme::Dark),
    );
    let wraps = |wraps: bool| PaneOptions {
        wraps,
        has_glyphs: false,
    };
    // At the start of the text it stays there.
    pane.note_drawn(1);
    assert_eq!(pane.kept_place(), None);
    pane.scroll_down(20 * 18 + 5);
    pane.note_drawn(21);
    assert_eq!(pane.kept_place(), Some((Position::new(21, 1), 5)));
    pane.set_options(wraps(true));
    let row = pane.rows().count() / 60 * 20;
    assert!(row > 20);
    assert_eq!(pane.down().position(), i64::try_from(row * 18 + 5).unwrap());
    pane.note_drawn(row + 1);
    pane.set_options(wraps(false));
    assert_eq!(pane.down().position(), 20 * 18 + 5);
}

#[test]
fn the_lines_at_the_top_are_drawn_again_when_the_numbers_get_another_width() {
    let mut pane = pane();
    pane.touch();
    let before = pane.sticky_version();
    pane.set_options(PaneOptions {
        wraps: false,
        has_glyphs: true,
    });
    assert_ne!(pane.sticky_version(), before);
}

/// Four columns and the scrollbar are free after the widest row: `_computeContentWidth`.
#[test]
fn a_text_scrolls_past_its_widest_row() {
    let mut pane = pane();
    pane.saw_width(700);
    assert_eq!(pane.across().size(), pane.sizes().content);
    assert_eq!(pane.across().content(), 700 + 4 * 7 + 14);
}

#[test]
fn colors_line_by_line_until_all_are_done() {
    let mut pane = pane();
    let coloring = Coloring::new(Known { json: true }, LanguageId::new("json"), Theme::Dark);
    pane.replace("{\n\"a\": 1\n}", coloring);
    let more: Vec<bool> = (0..4).map(|_| pane.color_next()).collect();
    assert_eq!(more, [true, true, true, false]);
    let done = colored(pane.text(), "json", Theme::Dark);
    let tokens = |coloring: &Coloring| coloring.tokens(pane.text(), 2);
    assert_eq!(tokens(pane.coloring()), tokens(&done));
    assert!(tokens(&done).len() > 1);
}

#[test]
fn knows_whether_a_place_is_marked_by_an_owner() {
    let mut pane = pane();
    let range = Range::new(Position::new(3, 2), Position::new(3, 5));
    let look = Rc::new(Look::default());
    pane.mark(Owner::Words, vec![Decoration { range, look }]);
    let at = |owner, line, column| pane.is_marked(owner, Position::new(line, column));
    let columns: Vec<usize> = (1..=6)
        .filter(|column| at(Owner::Words, 3, *column))
        .collect();
    assert_eq!(columns, [2, 3, 4, 5]);
    assert!(!at(Owner::Words, 2, 3) && !at(Owner::Words, 4, 3) && !at(Owner::Found, 3, 3));
}

#[test]
fn draws_the_signs_for_blanks_in_the_color_of_the_theme() {
    let mut pane = pane();
    pane.set_space_color("#123456");
    pane.select(Selection {
        anchor: Position::new(1, 1),
        cursor: Position::new(1, 7),
    });
    let view = pane.visible();
    let rows: Vec<_> = (view.first..=view.last)
        .map(|row| pane.draw_row(row, &[]))
        .collect();
    let shown: Vec<_> = rows.iter().map(|row| &row.shown).collect();
    let drawn = pane.draw_overlays(&view, &shown, &[], &mut Columns { drawn_to: None });
    assert!(drawn.content.concat().contains("#123456"));
}

#[test]
fn a_mark_colors_exactly_its_characters() {
    let mut pane = pane();
    let range = Range::new(Position::new(3, 2), Position::new(3, 5));
    let look = Rc::new(Look {
        inline_class: Some("marked".into()),
        ..Look::default()
    });
    pane.mark(Owner::App, vec![Decoration { range, look }]);
    let html = |row| pane.draw_row(row, &pane.marks_between(1, 9)).line.html;
    let marked = html(3);
    let class = marked
        .split_once("marked\">")
        .map(|(_, rest)| rest.split('<').next());
    assert_eq!(class, Some(Some("ine")));
    assert!(!html(2).contains("marked") && !html(4).contains("marked"));
}

/// Another text keeps the width of a tab until it is guessed again.
#[test]
fn guesses_the_width_of_a_tab_only_when_asked() {
    let indented = "{\n  a\n    b\n  c\n    d\n}";
    let mut pane = pane();
    let before = pane.text().tab_size();
    pane.replace(
        indented,
        colored(&Text::new(indented), "plaintext", Theme::Dark),
    );
    assert_eq!(pane.text().tab_size(), before);
    pane.guess_tab_size();
    assert_eq!(pane.text().tab_size(), Text::new(indented).tab_size());
    assert_ne!(pane.text().tab_size(), before);
}

/// Monaco tells of a move only when a cursor is elsewhere in the text, not in the rows.
#[test]
fn a_cursor_is_the_same_when_only_the_rows_are_others() {
    let mut pane = pane();
    pane.replace(
        &["word ".repeat(30).as_str(); 5].join("\n"),
        colored(&Text::new("a"), "plaintext", Theme::Dark),
    );
    pane.select(Selection {
        anchor: Position::new(3, 2),
        cursor: Position::new(3, 9),
    });
    let before = pane.cursors().clone();
    pane.set_options(PaneOptions {
        wraps: true,
        has_glyphs: false,
    });
    assert!(pane.cursors().are_same_in_text(&before) && *pane.cursors() != before);
    pane.select(Selection {
        anchor: Position::new(3, 2),
        cursor: Position::new(3, 10),
    });
    assert!(!pane.cursors().are_same_in_text(&before));
}
