//! What is drawn behind and beside the rows, against recordings of monaco's own overlays.

use std::rc::Rc;

use kangentic_port_fixtures::load;
use kangentic_ui_diff_editor::ranges::{LineRange, Position, Range};
use kangentic_ui_diff_editor::view::overlays::{
    Decoration, Frame, Look, Marks, Measure, Measured, Piece, RulerColor, SelectionEdges, Widths,
    marks_in_view,
};
use kangentic_ui_diff_editor::view::rows::Rows;
use kangentic_ui_diff_editor::view::text::Text;
use kangentic_ui_diff_editor::view::wrap::{Breaks, CharacterWidths, Side};
use proptest::prelude::*;
use serde_json::json;

const WIDTH: f64 = 6.6;

/// Rows as wide as their columns. Every eleventh has its characters in two pieces.
struct Columns {
    /// How many columns of a long row are drawn, when not all are.
    drawn_to: Option<usize>,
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
        let (left, width) = (pixels(from - 1), pixels(to - from));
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

/// The number of an empty last line is dimmed there.
#[test]
fn draws_behind_and_beside_the_rows_as_monaco_does_on_linux() {
    draws_as_recorded("overlays-on-linux", true);
}

fn draws_as_recorded(recording: &str, is_linux: bool) {
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let text = Text::new(&case.argument::<String>(0));
        let column: Option<usize> = case.argument(1);
        let widths = CharacterWidths {
            half: 7.0,
            full: 14.0,
        };
        let breaks = |line| Breaks::new(text.line(line), Vec::new(), text.tab_size(), column, widths);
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
                let range = Range::new(Position::new(line, column), Position::new(end_line, end_column));
                let look = Rc::new(look(&name, order));
                Decoration { range, look }
            });
        let mut marks: Vec<Decoration> = marks.collect();
        marks.sort_by_key(|mark| (mark.range.start, mark.range.end));
        let mut edges = SelectionEdges::default();
        let views: Vec<[usize; 6]> = case.argument(5);
        let drawn = views
            .into_iter()
            .map(|[first, last, anchor_line, anchor, line, column]| {
                let lines: Vec<_> = (first..=last)
                    .map(|row| rows.shown_line(&text, rows.row(row), &[]))
                    .collect();
                let anchor = rows.to_rows(&text, Position::new(anchor_line, anchor), Side::Either);
                let cursor = rows.to_rows(&text, Position::new(line, column), Side::Either);
                let frame = Frame {
                    text: &text,
                    rows: &rows,
                    off_side: true,
                    first,
                    last,
                    lines: &lines.iter().collect::<Vec<_>>(),
                    selection: Range::new(anchor, cursor),
                    cursor,
                    current_line: rows.row(cursor.line).line,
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

proptest! {
    #[test]
    fn the_marks_in_view_are_found_among_those_near_them(
        marks in prop::collection::vec((1..40_usize, 1..6_usize, 0..12_usize, 1..6_usize, 0..3_u8), 0..30),
        first in 1..40_usize,
        count in 0..12_usize,
    ) {
        let text = Text::new(&["abcd"; 40].join("\n"));
        let rows = Rows::new((0..40).map(|_| None).collect());
        let marks: Vec<_> = marks.into_iter().map(|(line, column, lines, end, ruler)| Decoration {
            range: Range::new(Position::new(line, column), Position::new((line + lines).min(40), end)),
            look: Rc::new(Look {
                ruler: [None, Some(RulerColor::Found), Some(RulerColor::Word)][usize::from(ruler)],
                ..Look::default()
            }),
        }).collect();
        let last = (first + count).min(40);
        let mut all = marks.clone();
        all.sort_by_key(|mark| (mark.range.start, mark.range.end));
        let sorted = Marks::new(marks);
        prop_assert_eq!(
            marks_in_view(sorted.near(first, last), &text, &rows, first, last),
            marks_in_view(&all, &text, &rows, first, last)
        );
        let found: Vec<_> = sorted.on_ruler(RulerColor::Found).cloned().collect();
        all.retain(|mark| mark.look.ruler == Some(RulerColor::Found));
        prop_assert_eq!(found, all);
    }
}
