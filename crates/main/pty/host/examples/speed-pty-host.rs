//! The port's half of `node scripts/port-speed.mjs pty-host`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::error::Error;

use kangentic_pty_output::buffer::grid::{Grid, GridLine, GridModes, MouseTracking, Screen, Style};
use kangentic_pty_output::buffer::headless_frame::GridSize;
use kangentic_pty_output::buffer::manager::{
    BufferManager, OutputListener, OutputTrace, SessionStart,
};
use kangentic_pty_output::buffer::mode_reset::TerminalCursor;
use kangentic_shared_domain::js;
use kangentic_speed_kit::{Counted, Speed};
use kangentic_terminal_view::model::buffer::Buffer;
use kangentic_terminal_view::model::line::Line;
use kangentic_terminal_view::model::{MouseProtocol, Options, Terminal};

#[global_allocator]
static COUNTED: Counted = Counted;

/// `SERIALIZED_SCROLLBACK_LINES`
const HISTORY: usize = 500;

/// The windows' terminal as the host's. The app gets one of its own, which also cuts the lines of the
/// alternate screen after a resize and tells the style the next character gets.
struct ScreenGrid(Terminal);

impl ScreenGrid {
    fn new(size: GridSize) -> Self {
        let options = Options {
            scrollback: size.history,
            ..Options::default()
        };
        Self(Terminal::new(size.columns, size.rows, options))
    }

    fn buffer(&self, screen: Screen) -> Option<&Buffer> {
        let content = self.0.content();
        match screen {
            Screen::Normal => Some(content.normal_buffer()),
            Screen::Alternate => content.is_alternate().then(|| content.buffer()),
        }
    }
}

struct ScreenLine<'a>(&'a Line);

impl GridLine for ScreenLine<'_> {
    fn cell_count(&self) -> usize {
        self.0.len()
    }
    fn is_wrapped(&self) -> bool {
        self.0.is_wrapped
    }
    fn width(&self, column: usize) -> usize {
        self.0.width(column) as usize
    }
    fn style(&self, column: usize) -> Style {
        self.0
            .cell(column)
            .map_or_else(Style::default, |cell| Style {
                fg: cell.fg,
                bg: cell.bg,
                extended: self.0.extended(column).underline,
            })
    }
    fn push_text(&self, column: usize, text: &mut String) {
        self.0.push_text(column, text);
    }
    fn has_text(&self, column: usize) -> bool {
        self.0.has_content(column)
    }
}

fn count(value: i32) -> usize {
    usize::try_from(value).unwrap()
}

impl Grid for ScreenGrid {
    type Line<'a> = ScreenLine<'a>;

    fn write(&mut self, text: &str) {
        self.0.write(text);
        self.0.take_events();
    }
    fn resize(&mut self, columns: usize, rows: usize) {
        self.0.resize(columns, rows);
    }
    fn cut_alternate_lines(&mut self) {}
    fn columns(&self) -> usize {
        self.0.content().columns()
    }
    fn rows(&self) -> usize {
        self.0.content().rows()
    }
    fn active(&self) -> Screen {
        if self.0.content().is_alternate() {
            Screen::Alternate
        } else {
            Screen::Normal
        }
    }
    fn line_count(&self, screen: Screen) -> usize {
        self.buffer(screen).map_or(0, |buffer| buffer.lines.len())
    }
    fn line(&self, screen: Screen, index: usize) -> Option<ScreenLine<'_>> {
        self.buffer(screen)?.lines.get(index).map(ScreenLine)
    }
    fn base(&self, screen: Screen) -> usize {
        self.buffer(screen).map_or(0, |buffer| count(buffer.base))
    }
    fn cursor(&self, screen: Screen) -> TerminalCursor {
        let (col, row) = self
            .buffer(screen)
            .map_or((0, 0), |buffer| (count(buffer.x), count(buffer.y)));
        TerminalCursor { row, col }
    }
    fn margins(&self) -> (usize, usize) {
        let buffer = self.0.content().buffer();
        (count(buffer.scroll_top), count(buffer.scroll_bottom))
    }
    fn style(&self) -> Style {
        Style::default()
    }
    fn modes(&self) -> GridModes {
        let content = self.0.content();
        let modes = content.modes();
        GridModes {
            application_cursor_keys: modes.application_cursor_keys,
            application_keypad: modes.application_keypad,
            bracketed_paste: modes.bracketed_paste,
            insert: modes.insert,
            origin: modes.origin,
            reverse_wraparound: modes.reverse_wraparound,
            send_focus: modes.send_focus,
            wraparound: modes.wraparound,
            mouse_tracking: match content.mouse().0 {
                MouseProtocol::None => MouseTracking::None,
                MouseProtocol::X10 => MouseTracking::X10,
                MouseProtocol::Vt200 => MouseTracking::Vt200,
                MouseProtocol::Drag => MouseTracking::Drag,
                MouseProtocol::Any => MouseTracking::Any,
            },
            show_cursor: !content.is_cursor_hidden(),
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

type Manager = BufferManager<ScreenGrid, Sent>;

fn started(sessions: usize) -> Manager {
    let mut manager = BufferManager::new(ScreenGrid::new, HISTORY, Sent::default());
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

/// FNV-1a, so a long frame can be compared.
#[expect(clippy::ptr_arg, reason = "a case hands over what it made")]
fn sum(text: &String) -> String {
    let hash = text.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    format!("{} {hash}", js::length(text))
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
    hold("hold and read 1 MB of an agent", &agent, 1);
    hold("hold and read 1 MB of a build log", &log, 1);
    hold("hold and read 1 MB for 20 terminals", &agent, 20);

    let [of_agent, of_log] = [&agent, &log].map(|chunks| {
        let mut manager = started(1);
        play(&mut manager, chunks, 1);
        manager
    });
    speed.case(
        "make a frame of an agent",
        || of_agent.seed_frame("session-0", None).frame,
        sum,
    );
    speed.case(
        "make a frame of a build log",
        || of_log.seed_frame("session-0", None).frame,
        sum,
    );
    speed.case(
        "peek at the last lines",
        || {
            of_log.output_peek(
                "session-0",
                kangentic_pty_output::buffer::output_peek::PEEK_LINE_COUNT,
            )
        },
        |lines| serde_json::to_string(lines).unwrap(),
    );
}
