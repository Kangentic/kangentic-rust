//! How changes look in both texts. A port of `diffEditorDecorations.js`.

use std::rc::Rc;

use crate::ranges::{Change, Position, Range};
use crate::view::draw::overlays::{Decoration, Look};
use crate::view::scroll::whole;
use crate::view::text::wrap::as_float;

/// How the changes are marked in the original and in the changed text.
#[must_use]
pub fn marks_of(changes: &[Change]) -> [Vec<Decoration>; 2] {
    let kinds = [("delete", "remove"), ("insert", "insert")];
    let looks = kinds.map(|(kind, sign)| {
        let class = |text: String| Some(Rc::from(text));
        let line = Look {
            class: class(format!("line-{kind}")),
            margin_class: class(format!("gutter-{kind}")),
            sign_class: class(format!("{kind}-sign codicon codicon-diff-{sign}")),
            is_whole_line: true,
            ..Look::default()
        };
        let whole = Look {
            class: class(format!("char-{kind}")),
            is_whole_line: true,
            ..Look::default()
        };
        let piece = Look {
            class: class(format!("char-{kind}")),
            fills_break: true,
            ..Look::default()
        };
        let empty = Look {
            class: class(format!("char-{kind} diff-range-empty")),
            ..Look::default()
        };
        [line, whole, piece, empty].map(Rc::new)
    });
    let mut marks = [Vec::new(), Vec::new()];
    for change in changes {
        let lines = [change.original, change.modified];
        for index in 0..2 {
            let mut add = |range: Range, look: usize| {
                marks[index].push(Decoration {
                    range,
                    look: Rc::clone(&looks[index][look]),
                });
            };
            let range = lines[index];
            if range.is_empty() {
                continue;
            }
            let all = Range::new(
                Position::new(range.start, 1),
                Position::new(range.end - 1, usize::MAX),
            );
            add(all, 0);
            if lines[1 - index].is_empty() {
                add(all, 1);
                continue;
            }
            for inner in change.inner.iter().flatten() {
                let piece = [inner.original, inner.modified][index];
                // Those that start past the lines of the change are not shown.
                if range.contains(piece.start.line) {
                    add(piece, if piece.is_empty() { 3 } else { 2 });
                }
            }
        }
    }
    marks
}

/// How far a text can be scrolled sideways at least, for deleted lines with so many columns.
#[must_use]
pub fn width_of_deleted(columns: usize, half: f64) -> usize {
    usize::try_from(whole(as_float(columns + 4) * half)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ranges::{InnerChange, LineRange};

    fn range(line: usize, column: usize, to_line: usize, to_column: usize) -> Range {
        Range::new(
            Position::new(line, column),
            Position::new(to_line, to_column),
        )
    }

    fn words(marks: &[Decoration]) -> Vec<String> {
        let word = |Decoration { range, look }: &Decoration| {
            let column = |column| match column {
                usize::MAX => "end".to_owned(),
                column => column.to_string(),
            };
            let class = look.class.as_ref().map_or("", |class| class);
            let all = [
                look.is_whole_line.then_some(" whole"),
                look.fills_break.then_some(" break"),
            ];
            let others = [&look.margin_class, &look.sign_class];
            let others = others.map(|class| class.as_ref().map(|class| format!(" {class}")));
            format!(
                "{class} {}:{}-{}:{}{}{}",
                range.start.line,
                column(range.start.column),
                range.end.line,
                column(range.end.column),
                all.into_iter().flatten().collect::<String>(),
                others.into_iter().flatten().collect::<String>()
            )
        };
        marks.iter().map(word).collect()
    }

    #[test]
    fn marks_the_lines_of_a_change_and_its_pieces() {
        let inner = |original, modified| InnerChange { original, modified };
        let changes = [
            Change {
                original: LineRange::new(3, 5),
                modified: LineRange::new(3, 4),
                inner: Some(vec![
                    inner(range(3, 2, 3, 5), range(3, 2, 3, 2)),
                    // This one starts past the lines of the change on the right.
                    inner(range(4, 1, 5, 1), range(4, 1, 4, 1)),
                ]),
            },
            Change {
                original: LineRange::new(8, 8),
                modified: LineRange::new(7, 9),
                inner: None,
            },
        ];
        let [original, modified] = marks_of(&changes);
        let deleted = "gutter-delete delete-sign codicon codicon-diff-remove";
        assert_eq!(
            words(&original),
            [
                format!("line-delete 3:1-4:end whole {deleted}"),
                "char-delete 3:2-3:5 break".to_owned(),
                "char-delete 4:1-5:1 break".to_owned(),
            ]
        );
        let inserted = "gutter-insert insert-sign codicon codicon-diff-insert";
        assert_eq!(
            words(&modified),
            [
                format!("line-insert 3:1-3:end whole {inserted}"),
                "char-insert diff-range-empty 3:2-3:2".to_owned(),
                format!("line-insert 7:1-8:end whole {inserted}"),
                "char-insert 7:1-8:end whole".to_owned(),
            ]
        );
    }

    #[test]
    fn deleted_lines_have_room_for_four_more_columns() {
        assert_eq!(width_of_deleted(0, 6.0), 24);
        assert_eq!(width_of_deleted(100, 6.5), 676);
        assert_eq!(width_of_deleted(1, 6.5), 32);
    }
}
