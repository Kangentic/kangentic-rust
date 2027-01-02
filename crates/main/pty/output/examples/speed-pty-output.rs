//! The port's half of `node scripts/port-speed.mjs pty-output`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::convert::Infallible;
use std::error::Error;

use kangentic_pty_output::buffer::grid::{Grid, GridLine, GridModes, MouseTracking, Screen, Style};
use kangentic_pty_output::buffer::manager::{
    BufferManager, OutputListener, OutputTrace, RingLimits, SessionStart,
};
use kangentic_pty_output::buffer::mode_reset::TerminalCursor;
use kangentic_pty_output::buffer::scrollback::find_safe_start;
use kangentic_pty_output::buffer::transcript::{TranscriptStore, TranscriptWriter};
use kangentic_shared_domain::js;
use kangentic_speed_kit::{Counted, Speed};

#[global_allocator]
static COUNTED: Counted = Counted;

/// A screen that reads nothing.
struct NoGrid;
struct NoLine;

impl GridLine for NoLine {
    fn cell_count(&self) -> usize {
        0
    }
    fn is_wrapped(&self) -> bool {
        false
    }
    fn width(&self, _: usize) -> usize {
        1
    }
    fn style(&self, _: usize) -> Style {
        Style::default()
    }
    fn push_text(&self, _: usize, _: &mut String) {}
    fn has_text(&self, _: usize) -> bool {
        false
    }
}

impl Grid for NoGrid {
    type Line<'a> = NoLine;

    fn write(&mut self, _: &str) {}
    fn resize(&mut self, _: usize, _: usize) {}
    fn cut_alternate_lines(&mut self) {}
    fn columns(&self) -> usize {
        154
    }
    fn rows(&self) -> usize {
        37
    }
    fn active(&self) -> Screen {
        Screen::Normal
    }
    fn line_count(&self, _: Screen) -> usize {
        1
    }
    fn line(&self, _: Screen, _: usize) -> Option<NoLine> {
        Some(NoLine)
    }
    fn base(&self, _: Screen) -> usize {
        0
    }
    fn cursor(&self, _: Screen) -> TerminalCursor {
        TerminalCursor { row: 0, col: 0 }
    }
    fn margins(&self) -> (usize, usize) {
        (0, 36)
    }
    fn style(&self) -> Style {
        Style::default()
    }
    fn modes(&self) -> GridModes {
        GridModes {
            application_cursor_keys: false,
            application_keypad: false,
            bracketed_paste: false,
            insert: false,
            origin: false,
            reverse_wraparound: false,
            send_focus: false,
            wraparound: true,
            mouse_tracking: MouseTracking::None,
            show_cursor: true,
        }
    }
}

#[derive(Default)]
struct Sent(usize);

impl OutputListener for Sent {
    fn flushed(&mut self, _: &str, text: &str, _: usize) {
        self.0 += js::length(text);
    }
    fn drained(&mut self, _: &str, _: &str, _: usize) -> Result<(), Box<dyn Error + Send + Sync>> {
        Ok(())
    }
    fn drain_failed(&mut self, _: &(dyn Error + Send + Sync)) {}
    fn trace(&mut self, _: &str, _: OutputTrace) {}
    fn flush_timer_ran(&mut self, _: &str, _: i64, _: std::time::Instant) {}
    fn alt_screen_entered(&mut self, _: &str) {}
    fn alt_screen_left(&mut self, _: &str) {}
    fn bracketed_paste_changed(&mut self, _: &str, _: bool) {}
    fn has_flush_consumer(&self, _: &str) -> bool {
        true
    }
    fn pending_changed(&mut self, _: &str, _: usize) {}
}

type Manager = BufferManager<NoGrid, Sent>;

/// As much as 0.74.0 keeps, so that both sides do the same work. The app keeps four times that.
const OF_0_74_0: RingLimits = RingLimits {
    keep: 512 * 1024,
    slack: 256 * 1024,
    after_resize: usize::MAX,
};

fn started(sessions: usize) -> Manager {
    let mut manager = BufferManager::new(|_| NoGrid, 500, Sent::default()).with_limits(OF_0_74_0);
    for session in 0..sessions {
        let start = SessionStart {
            columns: 154,
            rows: 37,
            ..SessionStart::default()
        };
        manager.init_session(&format!("session-{session}"), start, 0);
    }
    manager
}

fn play(manager: &mut Manager, chunks: &[String], sessions: usize) -> usize {
    let names: Vec<String> = (0..sessions)
        .map(|session| format!("session-{session}"))
        .collect();
    let mut now = 0;
    for (index, chunk) in chunks.iter().enumerate() {
        manager.on_data(&names[index % sessions], chunk, now);
        if index % (4 * sessions) == 0 {
            now += 16;
            manager.run_due(now);
        }
    }
    while let Some(due) = manager.next_due() {
        manager.run_due(due);
    }
    manager.listener_mut().0
}

#[derive(Default)]
struct Stored(usize);

impl TranscriptStore for Stored {
    type Error = Infallible;

    fn project_of(&self, _: &str) -> Option<String> {
        Some("project".to_owned())
    }
    fn open(&mut self, _: &str) -> Result<bool, Infallible> {
        Ok(true)
    }
    fn append(&mut self, _: &str, _: &str, text: &str) -> Result<(), Infallible> {
        self.0 += js::length(text);
        Ok(())
    }
    fn flush_failed(&mut self, _: &Infallible) {}
}

fn transcript(chunks: &[String]) -> usize {
    let mut writer = TranscriptWriter::new(Stored::default());
    for chunk in chunks {
        writer.on_data("session", chunk, 0);
    }
    writer.flush("session");
    writer.store_mut().0
}

fn main() {
    let speed = Speed::start();
    let output: serde_json::Value = serde_json::from_str(&speed.read("output.json")).unwrap();
    let [agent, log] = ["agent", "log"]
        .map(|name| serde_json::from_value::<Vec<String>>(output[name].clone()).unwrap());

    let hold = |name: &str, chunks: &[String], sessions: usize| {
        speed.case_from(
            name,
            || started(sessions),
            |mut manager| (play(&mut manager, chunks, sessions), manager),
            |(units, _)| units.to_string(),
        );
    };
    hold("hold 1 MB of an agent", &agent, 1);
    hold("hold 1 MB of a build log", &log, 1);
    hold("hold 1 MB for 20 terminals", &agent, 20);

    let whole = log.concat();
    hold("send a backlog of 8 MB", &[whole.repeat(8)], 1);

    let mut full = started(1);
    play(&mut full, &log, 1);
    speed.case(
        "give a window the last 512 KB",
        || full.scrollback("session-0"),
        |text| js::length(text).to_string(),
    );
    speed.case(
        "find where a replay may start",
        || find_safe_start(&whole),
        |bytes| js::length(&whole[..*bytes]).to_string(),
    );
    speed.case(
        "keep the transcript of 1 MB of a build log",
        || transcript(&log),
        usize::to_string,
    );
    speed.case(
        "keep the transcript of 1 MB of an agent",
        || transcript(&agent),
        usize::to_string,
    );
}
