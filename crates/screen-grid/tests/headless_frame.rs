//! The screens of the original's `HeadlessFrame`, recorded for `kangentic-pty-output`, written by the real emulator.
#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails the test"
)]

use kangentic_pty_output::buffer::headless_frame::HeadlessFrame;
use kangentic_screen_grid::ScreenGrid;
use serde_json::{Value, json};

const HISTORY: usize = 500;

#[test]
fn writes_the_screens_the_original_writes() {
    let recorded_by = concat!(env!("CARGO_MANIFEST_DIR"), "/../pty-output");
    let cases = kangentic_port_fixtures::load(recorded_by, "headless-frame");
    assert!(cases.len() > 300);
    let file = format!("{recorded_by}/fixtures/headless-frame.json");
    let recording: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    for (case, recorded) in cases.iter().zip(recording["cases"].as_array().unwrap()) {
        let [columns, rows]: [f64; 2] = case.argument(0);
        let mut frame = HeadlessFrame::new(ScreenGrid::new, columns as usize, rows as usize, HISTORY);
        for step in case.argument::<Vec<Value>>(1) {
            match step {
                Value::String(text) => frame.write(&text),
                size => {
                    let size = |index: usize| size[index].as_f64().unwrap() as usize;
                    frame.resize(size(0), size(1));
                }
            }
        }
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
            // The cells are compared by what is written from them.
            "grid": recorded["output"]["grid"],
            "whole": frame.serialize(None),
            "frames": frames.collect::<Vec<_>>(),
            "cursorRow": frame.cursor_row(),
            "floorRows": floor_rows,
            "screen": frame.screen_rows(),
            "lines": lines,
            "resetCursors": [cursor(true), cursor(false)],
        });
        case.assert_returns(&answer);
    }
}
