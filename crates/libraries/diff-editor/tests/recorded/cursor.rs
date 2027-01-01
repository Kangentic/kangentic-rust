//! The cursor, by keys and by the mouse, and what a copy takes, against recordings of monaco's own.

use crate::find::FONT;
use kangentic_diff_editor::ranges::{LineRange, Position, Range};
use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::cursor::blocks::{
    between_brackets, between_quotes, bracket_to_go_to,
};
use kangentic_diff_editor::view::cursor::copied::{System, copy};
use kangentic_diff_editor::view::cursor::occurrences::{
    Matching, same_texts, same_words, word_at, word_to_mark,
};
use kangentic_diff_editor::view::cursor::press::speed_outside;
use kangentic_diff_editor::view::cursor::{Cursor, Move, Page, Press, Selection, Shown};
use kangentic_diff_editor::view::draw::coloring::Coloring;
use kangentic_diff_editor::view::draw::rows::Rows;
use kangentic_diff_editor::view::find::search::MOST_MATCHES;
use kangentic_diff_editor::view::pane::{Pane, PaneOptions};
use kangentic_diff_editor::view::text::Text;
use kangentic_diff_editor::view::text::wrap::{Breaks, CharacterWidths, Injected};
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");
pub const PAGE_ROWS: usize = 5;

/// One step of `fixtures/cursor.ts`: its name, then what it takes.
#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Key(IgnoredAny, String, bool),
    Press(IgnoredAny, usize, usize, usize, bool, bool),
    Select(IgnoredAny, usize, usize, usize, usize),
    Hide(IgnoredAny, Vec<(usize, usize)>),
    Other((String,)),
}

pub fn colored(text: &Text, language: &str, theme: Theme) -> Coloring {
    let mut coloring = Coloring::new(Known { json: true }, LanguageId::new(language), theme);
    while coloring.go_on(text) {}
    coloring
}

pub fn rows_of(text: &Text, column: Option<usize>, authored: &[usize]) -> Rows {
    let breaks = |line: usize| {
        let author = authored.contains(&line).then(|| Injected {
            offset: 0,
            text: "a1b2c3d  Some Author".encode_utf16().collect(),
            class: "blame".into(),
            affects_letter_spacing: false,
            width: None,
        });
        let widths = CharacterWidths {
            half: 7.0,
            full: 14.0,
        };
        let injected = author.into_iter().collect();
        Breaks::new(text.line(line), injected, text.tab_size(), column, widths)
    };
    Rows::new((1..=text.count()).map(breaks).collect())
}

pub fn move_of(name: &str) -> Move {
    match name {
        "left" => Move::Left,
        "right" => Move::Right,
        "up" => Move::Up(1),
        "down" => Move::Down(1),
        "pageUp" => Move::Up(PAGE_ROWS),
        "pageDown" => Move::Down(PAGE_ROWS),
        "home" => Move::Home,
        "end" => Move::End,
        "lineStart" => Move::LineStart,
        "lineEnd" => Move::LineEnd,
        "top" => Move::Top,
        "bottom" => Move::Bottom,
        "wordLeft" => Move::WordLeft,
        _ => Move::WordRight,
    }
}

pub fn numbers(Selection { anchor, cursor }: Selection) -> [usize; 4] {
    [anchor.line, anchor.column, cursor.line, cursor.column]
}

#[test]
fn moves_the_cursor_as_monaco_does() {
    for case in load(FOLDER, "moved-cursor") {
        let text = Text::new(&case.argument::<String>(0));
        let coloring = colored(&text, &case.argument::<String>(1), Theme::Dark);
        let authored: Vec<usize> = case.argument(3);
        let mut rows = rows_of(&text, case.argument(2), &authored);
        let mut cursor = Cursor::default();
        cursor = Cursor::new(
            Page {
                text: &text,
                rows: &rows,
            },
            cursor.selection(),
        );
        let steps: Vec<Step> = case.argument(4);
        let answers = steps.into_iter().map(|step| {
            if let Step::Hide(_, hidden) = &step {
                let hidden = hidden
                    .iter()
                    .map(|(start, end)| LineRange::new(*start, *end));
                if rows.hide(&hidden.collect::<Vec<_>>()) {
                    cursor = cursor.placed_again(Page {
                        text: &text,
                        rows: &rows,
                    });
                }
            }
            let page = Page {
                text: &text,
                rows: &rows,
            };
            let mut shown = None;
            match step {
                Step::Key(_, name, selects) => cursor = cursor.moved(page, move_of(&name), selects),
                Step::Press(_, row, column, count, on_numbers, selects) => {
                    let row = row.min(rows.count());
                    let place = Position::new(row, column.min(rows.last_column(&text, row)));
                    let press = Press {
                        place,
                        count,
                        on_numbers,
                        selects,
                        on_injected: rows.is_injected(place),
                    };
                    let block = |place: Position| {
                        let brackets = coloring.brackets()?;
                        between_brackets(brackets, place).or_else(|| {
                            let tokens = coloring.tokens(&text, place.line);
                            between_quotes(text.line(place.line), &tokens, place)
                        })
                    };
                    let (pressed, how) = cursor.pressed(page, press, block);
                    cursor = pressed;
                    shown = Some(match how {
                        Shown::No => Value::Null,
                        Shown::Down => json!(false),
                        Shown::DownAndAcross => json!(true),
                        Shown::First | Shown::Last => {
                            unreachable!("only a block of columns is shown so")
                        }
                    });
                }
                Step::Select(_, anchor_line, anchor, line, column) => {
                    let selection = Selection {
                        anchor: Position::new(anchor_line, anchor),
                        cursor: Position::new(line, column),
                    };
                    cursor = Cursor::new(page, selection);
                }
                Step::Hide(..) => {}
                Step::Other((name,)) => {
                    cursor = match name.as_str() {
                        "all" => Cursor::all(page),
                        "nextLine" => cursor.with_next_line(page),
                        "letGo" => cursor.let_go(page),
                        _ => {
                            let from = cursor.selection().range().start;
                            let brackets = coloring.brackets().cloned().unwrap_or_default();
                            Cursor::new(page, Selection::at(bracket_to_go_to(&brackets, from)))
                        }
                    };
                }
            }
            let mut answer = vec![
                json!(numbers(cursor.selection())),
                json!(numbers(cursor.selection_in_rows())),
            ];
            answer.extend(shown);
            answer
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}

fn ends(range: Range) -> [usize; 4] {
    [
        range.start.line,
        range.start.column,
        range.end.line,
        range.end.column,
    ]
}

#[test]
fn finds_the_word_at_a_place_and_its_like_as_monaco_does() {
    for case in load(FOLDER, "words") {
        let text = Text::new(&case.argument::<String>(0));
        let coloring = colored(&text, &case.argument::<String>(1), Theme::Dark);
        let lines: Vec<usize> = case.argument(2);
        let words = lines.iter().map(|line| {
            let places = (1..=text.last_column(*line)).map(|column| Position::new(*line, column));
            places
                .map(|place| word_at(&text, &coloring, place))
                .collect::<Vec<_>>()
        });
        let words: Vec<Vec<Option<Range>>> = words.collect();
        let marked = words.iter().map(|words| {
            let first = words.iter().flatten().next();
            let found = first.map_or_else(Vec::new, |word| same_words(&text, *word));
            found.into_iter().map(ends).collect::<Vec<_>>()
        });
        let marked: Vec<_> = marked.collect();
        let columns = |word: &Option<Range>| word.map(|word| [word.start.column, word.end.column]);
        let words: Vec<Vec<_>> = words
            .iter()
            .map(|words| words.iter().map(columns).collect())
            .collect();
        case.assert_returns(&json!({ "words": words, "marked": marked }));
    }
}

/// `LARGE_FILE_LINE_COUNT_THRESHOLD` of monaco, which looks for no words past it.
#[test]
fn finds_no_words_in_a_text_with_too_many_lines() {
    for (lines, found) in [(300_000, MOST_MATCHES), (300_001, 0)] {
        let text = Text::new(&"one\n".repeat(lines - 1));
        assert_eq!(text.is_huge(), found == 0);
        let word = Range::new(Position::new(1, 1), Position::new(1, 4));
        assert_eq!(same_words(&text, word).len(), found);
    }
}

/// `LARGE_FILE_SIZE_THRESHOLD`, 20 MB. Such a text gets no colors.
#[test]
fn a_text_is_huge_by_its_length_too() {
    let longest = 20 * 1024 * 1024;
    assert!(!Text::new(&"a".repeat(longest)).is_huge());
    assert!(Text::new(&"a".repeat(longest + 1)).is_huge());
}

#[test]
fn finds_the_word_of_an_older_text_as_monaco_does() {
    for case in load(FOLDER, "words-beyond") {
        let text = Text::new(&case.argument::<String>(0));
        let coloring = colored(&text, "plaintext", Theme::Dark);
        let places: Vec<[usize; 2]> = case.argument(1);
        let marked = places.iter().map(|[line, column]| {
            let selection = Selection::at(Position::new(*line, *column));
            let word = word_to_mark(&text, &coloring, selection);
            let found = word.map_or_else(Vec::new, |word| same_words(&text, word));
            found.into_iter().map(ends).collect::<Vec<_>>()
        });
        case.assert_returns(&marked.collect::<Vec<_>>());
    }
}

/// The brackets a text frames for some cursors, as the recording has them.
fn framed(pane: &mut Pane, selections: Vec<[usize; 4]>) -> Vec<Value> {
    let selection = |[anchor_line, anchor, line, column]: [usize; 4]| Selection {
        anchor: Position::new(anchor_line, anchor),
        cursor: Position::new(line, column),
    };
    pane.select_several(selections.into_iter().map(selection));
    let framed = pane.matching_brackets().into_iter();
    framed
        .flat_map(|(pair, is_in_ruler)| pair.map(|bracket| json!([ends(bracket), is_in_ruler])))
        .collect()
}

fn pane(text: &str, language: &str) -> Pane {
    let text = Text::new(text);
    let coloring = colored(&text, language, Theme::Dark);
    Pane::new(text, coloring, FONT, PaneOptions::default())
}

#[test]
fn frames_the_brackets_around_the_cursor_as_monaco_does() {
    for case in load(FOLDER, "framed-brackets") {
        let mut pane = pane(&case.argument::<String>(0), &case.argument::<String>(1));
        let selections: Vec<[usize; 4]> = case.argument(2);
        let framed = selections
            .into_iter()
            .map(|own| framed(&mut pane, vec![own]));
        case.assert_returns(&framed.collect::<Vec<_>>());
    }
    for case in load(FOLDER, "framed-for-several") {
        let mut pane = pane(&case.argument::<String>(0), &case.argument::<String>(1));
        let groups: Vec<Vec<[usize; 4]>> = case.argument(2);
        let framed = groups.into_iter().map(|own| framed(&mut pane, own));
        case.assert_returns(&framed.collect::<Vec<_>>());
    }
}

#[test]
fn scrolls_as_fast_as_monaco_while_the_mouse_is_held_outside() {
    for case in load(FOLDER, "drag-speeds") {
        let (unit, view): (f64, f64) = (case.argument(1), case.argument(2));
        case.assert_returns(&speed_outside(case.argument::<f64>(3) / unit, view / unit));
    }
}

#[test]
fn finds_the_selected_text_elsewhere_as_monaco_does() {
    for case in load(FOLDER, "same-texts") {
        let text = Text::new(&case.argument::<String>(0));
        let matching = Matching {
            case: case.argument(1),
            whole_words: case.argument(2),
        };
        let selections: Vec<[usize; 4]> = case.argument(3);
        let found = selections
            .into_iter()
            .map(|[anchor_line, anchor, line, column]| {
                let selection = Selection {
                    anchor: Position::new(anchor_line, anchor),
                    cursor: Position::new(line, column),
                };
                let found = same_texts(&text, selection, matching);
                found.into_iter().map(ends).collect::<Vec<_>>()
            });
        case.assert_returns(&found.collect::<Vec<_>>());
    }
}

#[test]
fn copies_what_monaco_copies() {
    copies_as_recorded("copied", System::Windows);
}

/// Its usual font comes after the one of the page.
#[test]
fn copies_what_monaco_copies_on_a_mac() {
    copies_as_recorded("copied-on-a-mac", System::Mac);
}

fn copies_as_recorded(recording: &str, system: System) {
    for case in load(FOLDER, recording) {
        let text = Text::new(&case.argument::<String>(0));
        let theme = if case.argument::<String>(2) == "vs" {
            Theme::Light
        } else {
            Theme::Dark
        };
        let coloring = colored(&text, &case.argument::<String>(1), theme);
        let family: String = case.argument(3);
        let selections: Vec<[usize; 4]> = case.argument(4);
        let answers = selections
            .into_iter()
            .map(|[anchor_line, anchor, line, column]| {
                let selection = Selection {
                    anchor: Position::new(anchor_line, anchor),
                    cursor: Position::new(line, column),
                };
                let on = |system| copy(&text, &coloring, &[selection], (&family, 12, 18), system);
                let (windows, linux) = (on(System::Windows).text, on(System::Linux).text);
                json!({ "windows": windows, "linux": linux, "html": on(system).html })
            });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}
