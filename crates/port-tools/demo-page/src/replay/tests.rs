//! The frames against those of xterm.js, which `fixtures/record.ts` plays the same way.

use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{PART, ReplayFrame, ReplayTerminal, part_end};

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

/// The parts in which a page writes this text. Half a letter alone would fail.
fn cut_as_the_page_does(text: &str) -> Vec<String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let last_escape = |place: u32| {
        let before = &units[..=place as usize];
        let found = before.iter().rposition(|unit| *unit == 0x1b);
        found.map(|place| u32::try_from(place).unwrap())
    };
    let length = u32::try_from(units.len()).unwrap();
    let mut parts = Vec::new();
    let mut start = 0;
    while start < length {
        let end = part_end(length, start, last_escape, |place| {
            units[place as usize].into()
        });
        assert!(end > start, "it goes no further than {start}");
        let part = &units[start as usize..end as usize];
        parts.push(String::from_utf16(part).unwrap());
        start = end;
    }
    parts
}

#[test]
fn a_long_text_is_cut_between_two_codes_or_two_letters() {
    let size = PART as usize;
    let lengths = |text: &str| -> Vec<usize> {
        let parts = cut_as_the_page_does(text);
        assert_eq!(parts.concat(), text);
        let units = |part: &String| part.encode_utf16().count();
        parts.iter().map(units).collect()
    };
    let letters = |count: usize| "a".repeat(count);
    assert_eq!(lengths(""), [0; 0]);
    assert_eq!(lengths(&letters(size)), [size]);
    assert_eq!(lengths(&letters(size + 1)), [size, 1]);
    // A code that lies over the cut, and one that begins at it.
    let over = format!("{}\x1b[?25l{}", letters(size - 3), letters(9));
    assert_eq!(lengths(&over), [size - 3, 15]);
    let at = format!("{}\x1b[?25l{}", letters(size), letters(9));
    assert_eq!(lengths(&at), [size, 15]);
    // The only code is the one with which the part begins.
    let first = format!("\x1b[0m{}", letters(size));
    assert_eq!(lengths(&first), [size, 4]);
    let wide = format!("{}\u{1f600}{}", letters(size - 1), letters(9));
    assert_eq!(lengths(&wide), [size - 1, 11]);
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
