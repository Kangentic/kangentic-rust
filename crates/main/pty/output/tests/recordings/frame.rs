//! The screen without a window, on the grids the original's emulator ended with.

use std::cell::RefCell;

use kangentic_pty_output::buffer::grid::{Grid, GridLine, GridModes, MouseTracking, Screen, Style};
use kangentic_pty_output::buffer::headless_frame::{GridSize, HeadlessFrame};
use kangentic_pty_output::buffer::mode_reset::TerminalCursor;
use serde::Deserialize;
use serde_json::{Value, json};

use super::each_case;

/// The cells of a line, as `lineOf` in the recorder shortens them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Cells {
    Text(String),
    Empty(usize),
    Style(u32, u32, u32),
    One { text: String, width: usize },
}

#[derive(Deserialize)]
struct RecordedLine {
    length: usize,
    wrapped: bool,
    cells: Vec<Cells>,
}

#[derive(Clone, Default)]
struct Cell {
    text: String,
    width: usize,
    style: Style,
}

pub struct Line {
    is_wrapped: bool,
    cells: Vec<Cell>,
}

impl From<RecordedLine> for Line {
    fn from(recorded: RecordedLine) -> Self {
        let mut style = Style::default();
        let mut cells = Vec::new();
        let mut add =
            |text: String, width: usize, style: Style| cells.push(Cell { text, width, style });
        for part in recorded.cells {
            match part {
                Cells::Text(text) => text.chars().for_each(|one| add(one.to_string(), 1, style)),
                Cells::Empty(count) => (0..count).for_each(|_| add(String::new(), 1, style)),
                Cells::Style(fg, bg, extended) => style = Style { fg, bg, extended },
                Cells::One { text, width } => add(text, width, style),
            }
        }
        assert!(cells.len() <= recorded.length);
        cells.resize_with(recorded.length, || Cell {
            width: 1,
            ..Cell::default()
        });
        Self {
            is_wrapped: recorded.wrapped,
            cells,
        }
    }
}

#[derive(Deserialize)]
struct RecordedScreen {
    base: usize,
    cursor: [usize; 2],
    lines: Vec<RecordedLine>,
}

struct ScreenState {
    base: usize,
    cursor: TerminalCursor,
    lines: Vec<Line>,
}

impl From<RecordedScreen> for ScreenState {
    fn from(recorded: RecordedScreen) -> Self {
        let [row, col] = recorded.cursor;
        Self {
            base: recorded.base,
            cursor: TerminalCursor { row, col },
            lines: recorded.lines.into_iter().map(Line::from).collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedGrid {
    columns: usize,
    rows: usize,
    is_alternate: bool,
    normal: RecordedScreen,
    alternate: RecordedScreen,
    margins: (usize, usize),
    style: [u32; 3],
    modes: Value,
}

/// A grid that is already as the original left its own.
struct FinishedGrid {
    columns: usize,
    rows: usize,
    active: Screen,
    normal: ScreenState,
    alternate: ScreenState,
    margins: (usize, usize),
    style: Style,
    modes: GridModes,
    calls: Vec<String>,
}

fn modes_of(recorded: &Value) -> GridModes {
    let is_on = |name: &str| recorded[name].as_bool().unwrap();
    GridModes {
        application_cursor_keys: is_on("applicationCursorKeysMode"),
        application_keypad: is_on("applicationKeypadMode"),
        bracketed_paste: is_on("bracketedPasteMode"),
        insert: is_on("insertMode"),
        origin: is_on("originMode"),
        reverse_wraparound: is_on("reverseWraparoundMode"),
        send_focus: is_on("sendFocusMode"),
        wraparound: is_on("wraparoundMode"),
        mouse_tracking: match recorded["mouseTrackingMode"].as_str().unwrap() {
            "x10" => MouseTracking::X10,
            "vt200" => MouseTracking::Vt200,
            "drag" => MouseTracking::Drag,
            "any" => MouseTracking::Any,
            _ => MouseTracking::None,
        },
        show_cursor: is_on("showCursor"),
    }
}

impl From<RecordedGrid> for FinishedGrid {
    fn from(recorded: RecordedGrid) -> Self {
        let [fg, bg, extended] = recorded.style;
        Self {
            columns: recorded.columns,
            rows: recorded.rows,
            active: if recorded.is_alternate {
                Screen::Alternate
            } else {
                Screen::Normal
            },
            normal: recorded.normal.into(),
            alternate: recorded.alternate.into(),
            margins: recorded.margins,
            style: Style { fg, bg, extended },
            modes: modes_of(&recorded.modes),
            calls: Vec::new(),
        }
    }
}

impl FinishedGrid {
    const fn screen(&self, screen: Screen) -> &ScreenState {
        match screen {
            Screen::Normal => &self.normal,
            Screen::Alternate => &self.alternate,
        }
    }
}

impl GridLine for &Line {
    fn cell_count(&self) -> usize {
        self.cells.len()
    }

    fn is_wrapped(&self) -> bool {
        self.is_wrapped
    }

    fn width(&self, column: usize) -> usize {
        self.cells[column].width
    }

    fn style(&self, column: usize) -> Style {
        self.cells[column].style
    }

    fn push_text(&self, column: usize, text: &mut String) {
        text.push_str(&self.cells[column].text);
    }

    fn has_text(&self, column: usize) -> bool {
        !self.cells[column].text.is_empty()
    }
}

impl Grid for FinishedGrid {
    type Line<'a> = &'a Line;

    fn write(&mut self, _: &str) {}

    fn resize(&mut self, columns: usize, rows: usize) {
        self.calls.push(format!("resize {columns} {rows}"));
    }

    fn cut_alternate_lines(&mut self) {
        self.calls.push("cut".to_owned());
    }

    fn columns(&self) -> usize {
        self.columns
    }

    fn rows(&self) -> usize {
        self.rows
    }

    fn active(&self) -> Screen {
        self.active
    }

    fn line_count(&self, screen: Screen) -> usize {
        self.screen(screen).lines.len()
    }

    fn line(&self, screen: Screen, index: usize) -> Option<&Line> {
        self.screen(screen).lines.get(index)
    }

    fn base(&self, screen: Screen) -> usize {
        self.screen(screen).base
    }

    fn cursor(&self, screen: Screen) -> TerminalCursor {
        self.screen(screen).cursor
    }

    fn margins(&self) -> (usize, usize) {
        self.margins
    }

    fn style(&self) -> Style {
        self.style
    }

    fn modes(&self) -> GridModes {
        self.modes
    }
}

const HISTORY: usize = 500;

/// The recording as it is written. The grid is a part of the answers, because only the original can make one.
fn recording() -> Value {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/headless-frame.json");
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// Better than the original, which loses bold where dim ends, or dim where bold ends. Each of these recorded cases has such a
/// place, and `serialize.rs` holds what is right.
const LOSES_BOLD_OR_DIM: [usize; 5] = [145, 178, 205, 211, 319];

#[test]
fn writes_the_screens_the_original_writes() {
    let recording = recording();
    let answers = RefCell::new(recording["cases"].as_array().unwrap().iter().enumerate());
    each_case("headless-frame", |case| {
        let (index, recorded) = answers.borrow_mut().next().unwrap();
        let recorded = &recorded["output"]["grid"];
        let grid: RecordedGrid = serde_json::from_value(recorded.clone()).unwrap();
        let [columns, rows]: [f64; 2] = case.argument(0);
        let had_resize = case.argument::<Vec<Value>>(1).iter().any(Value::is_array);
        let sizes = RefCell::new(None);
        let finished = FinishedGrid::from(grid);
        let size = GridSize {
            columns: finished.columns,
            rows: finished.rows,
            history: HISTORY,
        };
        let new_grid = |size| {
            sizes.replace(Some(size));
            finished
        };
        let frame = HeadlessFrame::new(new_grid, columns as usize, rows as usize, HISTORY);
        assert!(had_resize || *sizes.borrow() == Some(size));

        // `null` stands for NaN and Infinity.
        let histories: Vec<Option<f64>> = case.argument(2);
        let frames = histories
            .iter()
            .map(|history| frame.serialize(history.map(|rows| rows as usize)));
        let cursor = |leaving: bool| {
            let cursor = frame.reset_cursor(leaving);
            json!({ "row": cursor.row, "col": cursor.col })
        };
        let floor_rows = [0, 2, 1000].map(|rows| frame.peek_floor_row(rows));
        let lines = [0, 1, 2, 3].map(|row| frame.line_at(row.min(frame.cursor_row())));
        let answer = json!({
            "grid": recorded,
            "whole": frame.serialize(None),
            "frames": frames.collect::<Vec<_>>(),
            "cursorRow": frame.cursor_row(),
            "floorRows": floor_rows,
            "screen": frame.screen_rows(),
            "lines": lines,
            "resetCursors": [cursor(true), cursor(false)],
        });
        if LOSES_BOLD_OR_DIM.contains(&index) {
            assert_ne!(case.returned(), Some(answer), "case {index}");
        } else {
            case.assert_returns(&answer);
        }
    });
}

/// xterm leaves the lines of the other screen too long when it gets narrower, and the original cuts them.
#[test]
fn a_resize_keeps_to_the_smallest_size_and_then_cuts_the_other_screen() {
    let grid = recording()["cases"][0]["output"]["grid"].take();
    let finished = FinishedGrid::from(serde_json::from_value::<RecordedGrid>(grid).unwrap());
    let mut frame = HeadlessFrame::new(|_| finished, 80, 30, HISTORY);
    frame.resize(0, 0);
    frame.resize(120, 40);
    assert_eq!(
        frame.grid().calls,
        ["resize 2 1", "cut", "resize 120 40", "cut"]
    );
}
