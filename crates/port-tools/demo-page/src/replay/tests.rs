//! The frames against those of xterm.js, which `fixtures/record.ts` plays the same way.

use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{ReplayFrame, ReplayTerminal};

/// As in `fixtures/record.ts`.
const ROWS_ABOVE: [usize; 3] = [0, 7, 500];
const PARTS: usize = 10;

#[derive(Deserialize)]
struct Recording {
    cols: usize,
    rows: usize,
    stream: Vec<Chunk>,
}

#[derive(Deserialize)]
struct Chunk {
    data: String,
}

fn as_recorded(frame: &ReplayFrame) -> Value {
    json!({
        "frame": frame.frame,
        "cursorHidden": frame.cursor_hidden,
        "scrolledRows": frame.scrolled_rows,
        "alternate": frame.alternate,
        "historyCleared": frame.history_cleared,
    })
}

#[test]
fn a_frame_is_the_one_of_xterm() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "replay-steps") {
        let mut terminal = ReplayTerminal::new(case.argument(0), case.argument(1));
        let mut frames = Vec::new();
        for step in case.argument::<Vec<Value>>(2) {
            match step.as_str() {
                Some(text) => terminal.write(text),
                None => {
                    let rows_above = step.as_u64().and_then(|rows| usize::try_from(rows).ok());
                    frames.push(as_recorded(&terminal.frame(rows_above.unwrap())));
                }
            }
        }
        case.assert_returns(&frames);
    }
}

#[test]
fn a_whole_session_of_each_agent_has_the_frames_of_xterm() {
    let recordings = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join("tests/captures/fixtures/demo");
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "replay-recordings") {
        let name: String = case.argument(0);
        let text = fs::read_to_string(recordings.join(format!("{name}.json"))).unwrap();
        let recording: Recording = serde_json::from_str(&text).unwrap();
        let mut terminal = ReplayTerminal::new(recording.cols, recording.rows);
        let size = recording.stream.len().div_ceil(PARTS);
        let mut above = ROWS_ABOVE.into_iter().cycle();
        let hashes: Vec<String> = recording
            .stream
            .chunks(size)
            .map(|chunks| {
                let mut hash = Sha256::new();
                for chunk in chunks {
                    terminal.write(&chunk.data);
                    let frame = terminal.frame(above.next().unwrap());
                    let ReplayFrame {
                        frame: rows,
                        cursor_hidden,
                        scrolled_rows,
                        alternate,
                        history_cleared,
                    } = frame;
                    hash.update(format!(
                        "{rows}\n{cursor_hidden} {scrolled_rows} {alternate} {history_cleared}\n"
                    ));
                }
                let bytes = hash.finalize();
                bytes.iter().map(|byte| format!("{byte:02x}")).collect()
            })
            .collect();
        case.assert_returns(&hashes);
    }
}
