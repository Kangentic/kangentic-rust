//! Several cursors, by keys and by the mouse, what they copy and what goes back, against recordings of monaco's own.

use kangentic_diff_editor::ranges::{LineRange, Position};
use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::cursor::blocks::{
    between_brackets, between_quotes, bracket_to_go_to,
};
use kangentic_diff_editor::view::cursor::copied::{System, copy};
use kangentic_diff_editor::view::cursor::cursors::{Cursors, Held, Stretch};
use kangentic_diff_editor::view::cursor::keys::{Command, Follows};
use kangentic_diff_editor::view::cursor::{Cursor, Move, Page, Press, Selection, Shown};
use kangentic_diff_editor::view::draw::line::SpaceSigns;
use kangentic_diff_editor::view::pane::{Font, Pane, PaneOptions};
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use crate::cursor::{PAGE_ROWS, colored, move_of, numbers, rows_of};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

/// One step of `fixtures/cursors.ts`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Key { key: String, selects: bool },
    Select { select: Vec<[usize; 4]> },
    Hide { hide: Vec<(usize, usize)> },
    Press { press: PressStep },
    Stretch { stretch: String },
    Other { r#do: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PressStep {
    row: usize,
    column: usize,
    count: usize,
    numbers: bool,
    goes_on: bool,
    held: String,
    across: i64,
    #[serde(default)]
    injected: bool,
}

fn selection([anchor_line, anchor, line, column]: [usize; 4]) -> Selection {
    Selection {
        anchor: Position::new(anchor_line, anchor),
        cursor: Position::new(line, column),
    }
}

/// What a command scrolls to, as the recording calls it.
fn followed(command: Command, has_several: bool) -> Value {
    match command.follows(has_several) {
        Follows::Nothing => Value::Null,
        Follows::Main => json!("main"),
        Follows::All => json!("all"),
    }
}

fn name_of(shown: Shown) -> Value {
    match shown {
        Shown::No => Value::Null,
        Shown::Down => json!("down"),
        Shown::DownAndAcross => json!("all"),
        Shown::First => json!("first"),
        Shown::Last => json!("last"),
    }
}

#[test]
fn moves_several_cursors_as_monaco_does() {
    for case in load(FOLDER, "moved-cursors") {
        let text = Text::new(&case.argument::<String>(0));
        let coloring = colored(&text, &case.argument::<String>(1), Theme::Dark);
        let mut rows = rows_of(&text, case.argument(2), &[]);
        let start = Page {
            text: &text,
            rows: &rows,
        };
        let mut cursors = Cursors::one(Cursor::new(start, Selection::at(Position::new(1, 1))));
        let steps: Vec<Step> = case.argument(3);
        let answers = steps.into_iter().map(|step| {
            if let Step::Hide { hide } = &step {
                let hidden = hide.iter().map(|(start, end)| LineRange::new(*start, *end));
                if rows.hide(&hidden.collect::<Vec<_>>()) {
                    cursors = cursors.placed_again(Page {
                        text: &text,
                        rows: &rows,
                    });
                }
            }
            let page = Page {
                text: &text,
                rows: &rows,
            };
            let mut shown = Value::Null;
            match step {
                Step::Key { key, selects } => {
                    let to = move_of(&key);
                    shown = followed(Command::Move { to, selects }, cursors.has_several());
                    cursors = cursors.moved(page, to, selects);
                }
                Step::Select { select } => {
                    cursors = cursors.selected(page, select.into_iter().map(selection));
                }
                Step::Hide { .. } => {}
                Step::Press { press } => {
                    let row = press.row.min(rows.count());
                    let place = Position::new(row, press.column.min(rows.last_column(&text, row)));
                    let has = |letter| press.held.contains(letter);
                    let held = Held {
                        middle: has('m'),
                        alt: has('a'),
                        shift: has('s'),
                        other: has('c'),
                        columns: press.across,
                    };
                    let block = |place: Position| {
                        let brackets = coloring.brackets()?;
                        between_brackets(brackets, place).or_else(|| {
                            let tokens = coloring.tokens(&text, place.line);
                            between_quotes(text.line(place.line), &tokens, place)
                        })
                    };
                    let press = Press {
                        place,
                        count: press.count,
                        on_numbers: press.numbers,
                        selects: press.goes_on,
                        on_injected: press.injected,
                    };
                    let (pressed, how) = cursors.pressed(page, press, held, block);
                    cursors = pressed;
                    shown = name_of(how);
                }
                Step::Stretch { stretch } => {
                    let how = match stretch.as_str() {
                        "Left" => Stretch::Left,
                        "Right" => Stretch::Right,
                        "Up" => Stretch::Up(1),
                        "Down" => Stretch::Down(1),
                        "PageUp" => Stretch::Up(PAGE_ROWS),
                        _ => Stretch::Down(PAGE_ROWS),
                    };
                    let (stretched, how) = cursors.stretched(page, how);
                    cursors = stretched;
                    shown = name_of(how);
                }
                Step::Other { r#do: name } => {
                    let command = match name.as_str() {
                        "all" => Command::SelectAll,
                        "nextLine" => Command::SelectNextLine,
                        "letGo" => Command::LetGo,
                        "one" => Command::OneCursor,
                        "lineEnds" => Command::ToLineEnds,
                        _ => Command::GoToBracket,
                    };
                    shown = followed(command, cursors.has_several());
                    cursors = match name.as_str() {
                        "all" => Cursors::one(Cursor::all(page)),
                        "nextLine" => cursors.with_next_lines(page),
                        "letGo" => cursors.let_go(page),
                        "one" => cursors.only_main(),
                        "lineEnds" => cursors.at_line_ends(page),
                        _ => {
                            let brackets = coloring.brackets().cloned().unwrap_or_default();
                            let places = cursors.selections();
                            let places = places.map(|selection| {
                                Selection::at(bracket_to_go_to(&brackets, selection.range().start))
                            });
                            cursors.selected(page, places.collect::<Vec<_>>())
                        }
                    };
                }
            }
            let in_rows = cursors
                .iter()
                .map(|cursor| numbers(cursor.selection_in_rows()));
            json!([
                cursors.selections().map(numbers).collect::<Vec<_>>(),
                in_rows.collect::<Vec<_>>(),
                shown
            ])
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}

#[test]
fn moves_by_the_parts_of_a_name_as_monaco_does() {
    for case in load(FOLDER, "word-parts") {
        let text = Text::new(&case.argument::<String>(0));
        let rows = rows_of(&text, None, &[]);
        let page = Page {
            text: &text,
            rows: &rows,
        };
        let lines = (1..=text.count()).map(|line| {
            let places = (1..=text.last_column(line)).map(|column| {
                let cursor = Cursor::new(page, Selection::at(Position::new(line, column)));
                let to = |to: Move| cursor.moved(page, to, false).selection().cursor;
                let (left, right) = (to(Move::WordPartLeft), to(Move::WordPartRight));
                [left.line, left.column, right.line, right.column]
            });
            places.collect::<Vec<_>>()
        });
        case.assert_returns(&lines.collect::<Vec<_>>());
    }
}

#[test]
fn copies_from_several_cursors_what_monaco_copies() {
    for case in load(FOLDER, "copied-by-several") {
        let text = Text::new(&case.argument::<String>(0));
        let coloring = colored(&text, "typescript", Theme::Dark);
        let selections: Vec<Vec<[usize; 4]>> = case.argument(1);
        let answers = selections.into_iter().map(|several| {
            let several: Vec<Selection> = several.into_iter().map(selection).collect();
            let on = |system| copy(&text, &coloring, &several, ("", 12, 18), system);
            let windows = on(System::Windows);
            json!({ "windows": windows.text, "linux": on(System::Linux).text, "html": windows.html })
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Turn {
    Select { select: Vec<[usize; 4]> },
    Scroll { scroll: (i64, i64) },
    Undo(IgnoredAny),
}

#[test]
fn goes_back_to_what_was_selected_as_monaco_does() {
    for case in load(FOLDER, "undone-cursors") {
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
            wraps: false,
            has_glyphs: false,
        };
        let text = Text::new(&["abcde".repeat(20).as_str(); 40].join("\n"));
        let coloring = kangentic_diff_editor::view::draw::coloring::Coloring::new(
            Known::default(),
            LanguageId::new("plaintext"),
            Theme::Dark,
        );
        let mut pane = Pane::new(text, coloring, font, options);
        pane.set_size(200, 100);
        pane.saw_width(700);
        let steps: Vec<Turn> = case.argument(0);
        let answers = steps.into_iter().map(|step| {
            match step {
                Turn::Select { select } => pane.select_several(select.into_iter().map(selection)),
                Turn::Scroll {
                    scroll: (down, across),
                } => {
                    pane.scroll_down(down);
                    pane.scroll_across(across);
                }
                Turn::Undo(_) => {
                    pane.go_back();
                }
            }
            let (across, down) = pane.scroll_position();
            let selections: Vec<_> = pane.cursors().selections().map(numbers).collect();
            json!([selections, down, across])
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}
