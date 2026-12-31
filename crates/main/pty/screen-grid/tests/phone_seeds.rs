//! The first screen a phone gets, and what it shows after it, on the steps of `fixtures/record/seed.ts` in
//! `kangentic-pty-output`, taken from the real emulator.

use std::error::Error;
use std::time::Instant;

use kangentic_pty_output::buffer::headless_frame::HeadlessFrame;
use kangentic_pty_output::buffer::manager::{
    BufferManager, OutputListener, OutputTrace, RepaintWait, SeedFrame, SessionStart, SettleId,
};
use kangentic_pty_screen_grid::ScreenGrid;
use serde_json::{Value, json};

use crate::headless_frame::digest;

const HISTORY: usize = 500;
const SESSION: &str = "s";

/// What was sent to whoever follows the session, with the place of its end.
#[derive(Default)]
struct Sent(Vec<(String, usize)>);

impl OutputListener for Sent {
    fn flushed(&mut self, _: &str, text: &str, end_offset: usize) {
        self.0.push((text.to_owned(), end_offset));
    }

    fn drained(&mut self, _: &str, _: &str, _: usize) -> Result<(), Box<dyn Error + Send + Sync>> {
        panic!("a phone takes nothing away")
    }

    fn drain_failed(&mut self, _: &(dyn Error + Send + Sync)) {}

    fn alt_screen_entered(&mut self, _: &str) {}

    fn alt_screen_left(&mut self, _: &str) {}

    fn bracketed_paste_changed(&mut self, _: &str, _: bool) {}

    fn has_flush_consumer(&self, _: &str) -> bool {
        true
    }

    fn pending_changed(&mut self, _: &str, _: usize) {}

    fn trace(&mut self, _: &str, _: OutputTrace) {}

    fn flush_timer_ran(&mut self, _: &str, _: i64, _: Instant) {}
}

/// `numbers` in `fixtures/record/random.ts`.
fn numbers(seed: u32) -> impl FnMut(u64) -> u64 {
    let mut state = seed;
    move |limit| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (u64::from(state) * limit) >> 32
    }
}

/// `cellsOf` in the recorder.
fn cells_of(seed: u32, count: usize) -> String {
    let mut next = numbers(seed);
    let mut cells = String::new();
    for _ in 0..count {
        let [a, b, c, d, e, f] = std::array::from_fn(|_| next(256));
        let letter = char::from(u8::try_from(48 + next(75)).unwrap());
        cells.push_str(&format!("\x1b[38;2;{a};{b};{c};48;2;{d};{e};{f}m{letter}"));
    }
    cells
}

struct Play {
    manager: BufferManager<ScreenGrid, Sent>,
    size: (usize, usize),
    now_ms: i64,
    /// A phone that asked, and waits for the redraw after a change of size.
    opening: Vec<SettleId>,
    taken: SeedFrame,
    noted: usize,
    log: Vec<Value>,
}

impl Play {
    fn new(columns: usize, rows: usize) -> Self {
        let mut manager = BufferManager::new(ScreenGrid::new, HISTORY, Sent::default());
        let start = SessionStart {
            columns,
            rows,
            ..SessionStart::default()
        };
        manager.init_session(SESSION, start, 0);
        Self {
            manager,
            size: (columns, rows),
            now_ms: 0,
            opening: Vec::new(),
            taken: SeedFrame::default(),
            noted: 0,
            log: Vec::new(),
        }
    }

    fn print(&mut self, text: &str) {
        self.manager.on_data(SESSION, text, self.now_ms);
    }

    fn note(&mut self, seed: SeedFrame) {
        let bytes = serde_json::to_string(&seed.frame).unwrap().len();
        let length = seed.frame.encode_utf16().count();
        self.log.push(json!([
            "seed",
            digest(&seed.frame),
            length,
            bytes,
            seed.barrier_offset
        ]));
        self.taken = seed;
    }

    fn wait(&mut self, milliseconds: i64) {
        for _ in 0..milliseconds {
            self.now_ms += 1;
            let settled = self.manager.run_due(self.now_ms);
            let sent = &self.manager.listener_mut().0;
            for (text, end) in &sent[self.noted..] {
                let length = text.encode_utf16().count();
                self.log.push(json!(["sent", digest(text), length, end]));
            }
            self.noted = sent.len();
            for id in settled {
                self.opening.retain(|waiting| *waiting != id);
                let seed = self.manager.seed_frame(SESSION, None);
                self.note(seed);
            }
        }
    }

    /// The last screen and all that was sent since, on a terminal of its own.
    fn show_on_a_phone(&mut self) {
        let (columns, rows) = self.size;
        let mut phone = HeadlessFrame::new(ScreenGrid::new, columns, rows, HISTORY);
        phone.write(&self.taken.frame);
        for (text, end) in &self.manager.listener_mut().0 {
            let units: Vec<u16> = text.encode_utf16().collect();
            let new = end.saturating_sub(self.taken.barrier_offset);
            let from = units.len().saturating_sub(new);
            phone.write(&String::from_utf16(&units[from..]).unwrap());
        }
        let whole = phone.serialize(None);
        let mut rows = phone.screen_rows();
        rows.retain(|row| !row.is_empty());
        let last: Vec<String> = rows[rows.len().saturating_sub(4)..]
            .iter()
            .map(|row| {
                String::from_utf16(&row.encode_utf16().take(12).collect::<Vec<_>>()).unwrap()
            })
            .collect();
        self.log.push(json!([
            "phone",
            digest(&whole),
            whole.encode_utf16().count(),
            last
        ]));
    }

    fn step(&mut self, step: &[Value]) {
        let number = |index: usize| usize::try_from(step[index].as_u64().unwrap()).unwrap();
        match step[0].as_str().unwrap() {
            "lines" => {
                let line = step[1].as_str().unwrap();
                let text: String = (0..number(2))
                    .map(|index| line.replace('#', &index.to_string()))
                    .collect();
                self.print(&text);
            }
            "cells" => self.print(&cells_of(u32::try_from(number(1)).unwrap(), number(2))),
            "resize" => {
                self.size = (number(1), number(2));
                self.manager
                    .on_resize(SESSION, self.size.0, self.size.1, self.now_ms);
            }
            "take" => {
                let history = step[1].as_u64().map(|rows| usize::try_from(rows).unwrap());
                let seed = self.manager.seed_frame(SESSION, history);
                self.print(step[2].as_str().unwrap());
                self.note(seed);
            }
            "open" => match self.manager.wait_for_resize_repaint(SESSION, self.now_ms) {
                RepaintWait::Settled => {
                    let seed = self.manager.seed_frame(SESSION, None);
                    self.note(seed);
                }
                RepaintWait::Until(id) => self.opening.push(id),
            },
            "wait" => self.wait(i64::try_from(number(1)).unwrap()),
            "phone" => self.show_on_a_phone(),
            other => panic!("no step {other}"),
        }
    }
}

#[test]
fn a_phone_gets_the_screens_the_original_sends_and_shows_the_same() {
    let recorded_by = concat!(env!("CARGO_MANIFEST_DIR"), "/../output");
    let cases = kangentic_port_fixtures::load(recorded_by, "phone-seeds");
    assert!(cases.len() >= 16);
    for case in cases {
        let [columns, rows]: [usize; 2] = case.argument(0);
        let mut play = Play::new(columns, rows);
        for step in case.argument::<Vec<Vec<Value>>>(1) {
            play.step(&step);
        }
        assert!(
            play.opening.is_empty(),
            "a phone still waits for its screen"
        );
        case.assert_returns(&play.log);
    }
}
