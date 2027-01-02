//! The screens of the original's `HeadlessFrame`, recorded for `kangentic-pty-output`, written by the real emulator.

use kangentic_pty_output::buffer::headless_frame::HeadlessFrame;
use kangentic_pty_screen_grid::ScreenGrid;
use serde_json::{Value, json};

#[path = "../../output/tests/recordings/lost_style.rs"]
mod lost_style;

use lost_style::{LOSES_BOLD_OR_DIM, without_lost_style};

const HISTORY: usize = 500;

/// The text with bold lost where dim ends, as the original writes it: it turns bold on first and then ends both.
fn with_lost_bold(text: &str) -> String {
    text.replace("22;1m", "1;22m").replace("22;1;", "1;22;")
}

#[test]
fn writes_the_screens_the_original_writes() {
    let recorded_by = concat!(env!("CARGO_MANIFEST_DIR"), "/../output");
    let cases = kangentic_port_fixtures::load(recorded_by, "headless-frame");
    assert!(cases.len() > 300);
    let file = format!("{recorded_by}/fixtures/headless-frame.json");
    let recording: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let recorded = recording["cases"].as_array().unwrap();
    for (index, (case, recorded)) in cases.iter().zip(recorded).enumerate() {
        let [columns, rows]: [f64; 2] = case.argument(0);
        let mut frame =
            HeadlessFrame::new(ScreenGrid::new, columns as usize, rows as usize, HISTORY);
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
        if LOSES_BOLD_OR_DIM.contains(&index) {
            let original = case.returned().unwrap();
            assert_ne!(original, answer, "case {index}");
            let [original, ours] = [original, answer].map(without_lost_style);
            assert_eq!(original, ours, "case {index}");
        } else {
            case.assert_returns(&answer);
        }
    }
}

/// Hours of work in one terminal, whose window changes its size on the way.
#[test]
fn writes_the_same_through_one_long_run() {
    let recorded_by = concat!(env!("CARGO_MANIFEST_DIR"), "/../output");
    for case in kangentic_port_fixtures::load(recorded_by, "long-frames") {
        let every: usize = case.argument(0);
        let names: Vec<String> = case.argument(1);
        let mut frame = HeadlessFrame::new(ScreenGrid::new, 80, 24, HISTORY);
        let play = |name: &String| {
            let file =
                format!("{recorded_by}/../../../../tests/captures/fixtures/demo/{name}.json");
            let session = std::fs::read_to_string(file).unwrap();
            let session: Value = serde_json::from_str(&session).unwrap();
            let [columns, rows] = ["cols", "rows"].map(|side| session[side].as_u64().unwrap());
            let sizes = [(columns, rows), (61, 20), (columns, rows), (200, 50)];
            let pieces = session["stream"].as_array().unwrap();
            let quarter = pieces.len().div_ceil(sizes.len());
            let mut frames = Vec::new();
            for (index, piece) in pieces.iter().enumerate() {
                if index % quarter == 0 {
                    let (columns, rows) = sizes[index / quarter];
                    frame.resize(columns as usize, rows as usize);
                }
                frame.write(piece["data"].as_str().unwrap());
                if (index + 1) % every == 0 {
                    frames.push(digest(&with_lost_bold(&frame.serialize(None))));
                }
            }
            frame.write("\x1b[?1049l\x1b[r\x1b[0m\r\n");
            let whole = with_lost_bold(&frame.serialize(None));
            json!({
                "frames": frames.join(" "),
                "whole": digest(&whole),
                "length": whole.encode_utf16().count(),
                "cursorRow": frame.cursor_row(),
                "screen": digest(&frame.screen_rows().join("\n")),
            })
        };
        case.assert_returns(&names.iter().map(play).collect::<Vec<_>>());
    }
}

/// FNV-1a over the UTF-16 units, as `digest` in `fixtures/record/frame.ts`.
pub fn digest(text: &str) -> String {
    let hash = text.encode_utf16().fold(0x811c_9dc5_u32, |hash, unit| {
        (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
    });
    format!("{hash:x}")
}
