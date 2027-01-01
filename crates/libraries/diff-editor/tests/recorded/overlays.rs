//! What is drawn behind and beside the rows, against recordings of monaco's own overlays.

use std::rc::Rc;

use kangentic_diff_editor::ranges::{LineRange, Position, Range};
use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::cursor::Selection;
use kangentic_diff_editor::view::draw::coloring::Coloring;
use kangentic_diff_editor::view::draw::line::SpaceSigns;
use kangentic_diff_editor::view::draw::overlays::{
    Decoration, Frame, Look, Measure, Measured, Piece, RulerColor, SelectionEdges, Widths, joined,
    marks_in_view,
};
use kangentic_diff_editor::view::draw::rows::Rows;
use kangentic_diff_editor::view::pane::{Font, Owner, Pane, PaneOptions};
use kangentic_diff_editor::view::text::Text;
use kangentic_diff_editor::view::text::wrap::{Breaks, CharacterWidths, Side};
use kangentic_port_fixtures::load;
use proptest::prelude::*;
use serde_json::json;

const WIDTH: f64 = 6.6;

/// Rows as wide as their columns. Every eleventh has its characters in two pieces, and every seventh begins further right.
pub struct Columns {
    /// How many columns of a long row are drawn, when not all are.
    pub drawn_to: Option<usize>,
}

impl Measure for Columns {
    fn pieces(&mut self, row: usize, from: usize, to: usize) -> Option<Measured> {
        let pixels = |columns: usize| f64::from(u32::try_from(columns).unwrap_or(0)) * WIDTH;
        if let Some(end) = self.drawn_to.filter(|end| from > *end && to > *end) {
            return Some(Measured {
                pieces: vec![Piece {
                    left: pixels(end),
                    width: 0.0,
                }],
                is_past_end: true,
            });
        }
        let start = if row.is_multiple_of(7) { 40.0 } else { 0.0 };
        let (left, width) = (pixels(from - 1) + start, pixels(to - from));
        let pieces = if row.is_multiple_of(11) && to - from > 3 {
            let half = width / 2.0;
            vec![
                Piece {
                    left,
                    width: width / 3.0,
                },
                Piece {
                    left: left + half,
                    width: half,
                },
            ]
        } else {
            vec![Piece { left, width }]
        };
        Some(Measured {
            pieces,
            is_past_end: false,
        })
    }
}

fn look(name: &str, order: i32) -> Look {
    let class = |class: &str| Some(Rc::from(class));
    let look = match name {
        "added" => Look {
            is_whole_line: true,
            class: class("line-insert"),
            margin_class: class("gutter-insert"),
            sign_class: class("insert-sign codicon"),
            ..Look::default()
        },
        "changed" => Look {
            class: class("char-insert"),
            fills_break: true,
            ..Look::default()
        },
        "empty" => Look {
            class: class("char-insert diff-range-empty"),
            shows_empty: true,
            ..Look::default()
        },
        "found" => Look {
            class: class("findMatch"),
            shows_empty: true,
            ..Look::default()
        },
        _ => Look {
            number_class: class("picked"),
            margin_class: class("gutter-insert"),
            ..Look::default()
        },
    };
    Look { order, ..look }
}

#[test]
fn draws_behind_and_beside_the_rows_as_monaco_does() {
    draws_as_recorded("overlays", false);
}

#[test]
fn draws_several_selections_as_monaco_does() {
    draws_as_recorded("overlays-of-several", false);
}

#[test]
fn draws_no_indent_of_a_cursor_that_never_moved_as_monaco_does() {
    draws_as_recorded("overlays-before-a-cursor", false);
}

/// The number of an empty last line is dimmed there.
#[test]
fn draws_behind_and_beside_the_rows_as_monaco_does_on_linux() {
    draws_as_recorded("overlays-on-linux", true);
}

#[test]
fn pieces_that_touch_become_one_as_in_monaco() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "joined-pieces") {
        let pieces: Vec<(f64, f64)> = case.argument(0);
        let pieces = pieces
            .into_iter()
            .map(|(left, width)| Piece { left, width })
            .collect();
        let joined: Vec<_> = joined(pieces)
            .iter()
            .map(|piece| (piece.left, piece.width))
            .collect();
        case.assert_returns(&joined);
    }
}

fn draws_as_recorded(recording: &str, is_linux: bool) {
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let text = Text::new(&case.argument::<String>(0));
        let column: Option<usize> = case.argument(1);
        let widths = CharacterWidths {
            half: 7.0,
            full: 14.0,
        };
        let breaks =
            |line| Breaks::new(text.line(line), Vec::new(), text.tab_size(), column, widths);
        let mut rows = Rows::new((1..=text.count()).map(breaks).collect());
        let hidden: Vec<(usize, usize)> = case.argument(2);
        rows.hide(
            &hidden
                .into_iter()
                .map(|(start, end)| LineRange::new(start, end))
                .collect::<Vec<_>>(),
        );
        let marks: Vec<(usize, usize, usize, usize, String, i32)> = case.argument(3);
        let marks = marks
            .into_iter()
            .map(|(line, column, end_line, end_column, name, order)| {
                let range = Range::new(
                    Position::new(line, column),
                    Position::new(end_line, end_column),
                );
                let look = Rc::new(look(&name, order));
                Decoration { range, look }
            });
        let mut marks: Vec<Decoration> = marks.collect();
        marks.sort_by_key(|mark| (mark.range.start, mark.range.end));
        let mut edges = SelectionEdges::default();
        let views: Vec<[usize; 6]> = case.argument(5);
        let others: Option<Vec<[usize; 4]>> = case.argument(7);
        let others = others.unwrap_or_default();
        let drawn = views
            .into_iter()
            .map(|[first, last, anchor_line, anchor, line, column]| {
                let lines: Vec<_> = (first..=last)
                    .map(|row| rows.shown_line(&text, rows.row(row), &[]))
                    .collect();
                let selections = [[anchor_line, anchor, line, column]].into_iter();
                let selections = selections.chain(others.iter().copied());
                let on_rows =
                    |line, column| rows.to_rows(&text, Position::new(line, column), Side::Either);
                let selections: Vec<Selection> = selections
                    .map(|[anchor_line, anchor, line, column]| Selection {
                        anchor: on_rows(anchor_line, anchor),
                        cursor: on_rows(line, column),
                    })
                    .collect();
                let frame = Frame {
                    text: &text,
                    rows: &rows,
                    off_side: true,
                    first,
                    last,
                    lines: &lines.iter().collect::<Vec<_>>(),
                    selections: &selections,
                    guided_row: case
                        .argument::<Option<bool>>(8)
                        .unwrap_or(true)
                        .then_some(selections[0].cursor.line),
                    current_line: rows.row(selections[0].cursor.line).line,
                    decorations: &marks_in_view(&marks, &text, &rows, first, last),
                    widths: Widths {
                        half: WIDTH,
                        space: WIDTH,
                        scroll: case.argument(4),
                        content: 500,
                        margin: 61,
                        numbers_left: 18,
                        numbers_width: 33,
                        signs_left: 51,
                        signs_width: 10,
                    },
                    row_height: 18,
                    wraps_at: case.argument(1),
                    shows_wrapping: true,
                    spaces: None,
                    is_linux,
                };
                let drawn_to = case.argument(6);
                let overlays = frame.draw(&mut edges, &mut Columns { drawn_to });
                json!({ "content": overlays.content, "margin": overlays.margin })
            });
        case.assert_returns(&drawn.collect::<Vec<_>>());
    }
}

/// Forty lines of 25 characters, in rows of ten.
fn wrapped_pane() -> Pane {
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
        wraps: true,
        has_glyphs: false,
    };
    let text = Text::new(&["abcde".repeat(5).as_str(); 40].join("\n"));
    let coloring = Coloring::new(Known::default(), LanguageId::new("plaintext"), Theme::Dark);
    let mut pane = Pane::new(text, coloring, font, options);
    pane.set_size(35 + 10 + 14 + 2 + 11 * 7, 400);
    assert_eq!(pane.sizes().wraps_at, Some(10));
    pane
}

#[test]
fn the_indent_of_the_cursor_stands_out_from_its_first_move_on() {
    let coloring = || Coloring::new(Known::default(), LanguageId::new("plaintext"), Theme::Dark);
    let is_active = |pane: &mut Pane| {
        let view = pane.visible();
        let rows: Vec<_> = (view.first..=view.last)
            .map(|row| pane.draw_row(row, &[]))
            .collect();
        let shown: Vec<_> = rows.iter().map(|row| &row.shown).collect();
        let overlays = pane.draw_overlays(&view, &shown, &[], &mut Columns { drawn_to: None });
        assert!(overlays.content.concat().contains("core-guide-indent"));
        overlays.content.concat().contains("indent-active")
    };
    let text = "one\n    two\n    three\nfour";
    let at = |line, column| Selection {
        anchor: Position::new(line, column),
        cursor: Position::new(line, column),
    };
    let mut pane = wrapped_pane();
    pane.replace(text, coloring());
    assert!(!is_active(&mut pane));
    pane.select(at(1, 1));
    assert!(!is_active(&mut pane), "it was there already");
    pane.select(at(2, 1));
    assert!(is_active(&mut pane));
    pane.select(at(1, 1));
    assert!(is_active(&mut pane), "it came back");
    pane.replace(text, coloring());
    assert!(!is_active(&mut pane));
}

proptest! {
    /// A pane looks at the marks near its view only. Rows are not lines, where lines are wrapped or hidden.
    #[test]
    fn a_pane_finds_the_marks_in_view_among_those_near_it(
        marks in prop::collection::vec((1..40_usize, 1..27_usize, 0..12_usize, 1..27_usize, 0..3_u8), 0..30),
        hidden in prop::collection::vec((1..40_usize, 1..12_usize), 0..3),
        first in 0..1000_usize,
        count in 0..12_usize,
    ) {
        let mut pane = wrapped_pane();
        let mut hidden: Vec<_> = hidden
            .into_iter()
            .map(|(line, count)| LineRange::new(line, (line + count).min(41)))
            .collect();
        hidden.sort_by_key(|range| range.start);
        pane.hide(&hidden);
        let mut marks: Vec<_> = marks.into_iter().map(|(line, column, lines, end, ruler)| {
            let end = if lines == 0 { column.max(end) } else { end };
            Decoration {
                range: Range::new(Position::new(line, column), Position::new((line + lines).min(40), end)),
                look: Rc::new(Look {
                    ruler: [None, Some(RulerColor::Found), Some(RulerColor::Word)][usize::from(ruler)],
                    ..Look::default()
                }),
            }
        }).collect();
        pane.mark(Owner::Found, marks.clone());
        marks.sort_by_key(|mark| (mark.range.start, mark.range.end));
        let (text, rows) = (pane.text(), pane.rows());
        let first = 1 + first % rows.count();
        let last = (first + count).min(rows.count());
        prop_assert_eq!(
            pane.marks_between(first, last),
            marks_in_view(&marks, text, rows, first, last)
        );

        // The ruler has those of its color, and those that touch are one.
        let mut ruler: Vec<(usize, usize)> = Vec::new();
        for mark in marks.iter().filter(|mark| mark.look.ruler == Some(RulerColor::Found)) {
            let row = |place| rows.to_rows(text, place, Side::Either).line;
            let (start, end) = (row(mark.range.start), row(mark.range.end));
            match ruler.last_mut() {
                Some((_, last)) if start <= *last + 1 => *last = end.max(*last),
                _ => ruler.push((start, end)),
            }
        }
        prop_assert_eq!(pane.ruler_rows(RulerColor::Found), ruler);
    }
}
