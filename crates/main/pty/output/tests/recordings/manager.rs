//! The buffer manager, on the same events and the same screen as the original in `fixtures/record/manager.ts`.

use std::collections::HashSet;
use std::error::Error;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use kangentic_pty_output::buffer::grid::{Grid, GridLine, GridModes, MouseTracking, Screen, Style};
use kangentic_pty_output::buffer::headless_frame::GridSize;
use kangentic_pty_output::buffer::manager::{
    BufferManager, CarryoverGeometry, OutputListener, OutputTrace, RepaintWait, SampleSource,
    SessionStart, SettleId,
};
use kangentic_pty_output::buffer::mode_reset::TerminalCursor;
use kangentic_pty_output::buffer::output_peek::PEEK_LINE_COUNT;
use serde_json::{Value, json};

use super::{each_case, short};

const START: i64 = 1_767_225_600_000;
const HISTORY_LINES: usize = 14;

type Log = Arc<Mutex<Vec<Value>>>;

/// `sum` in the recorder.
fn sum(text: &str) -> u32 {
    text.encode_utf16().fold(0, |total: u32, unit| {
        total.wrapping_mul(31).wrapping_add(unit.into())
    })
}

/// A screen that only counts what it read: 14 lines of history, and one line that says how often it was
/// written to.
struct CountingGrid {
    log: Log,
    writes: usize,
    is_alternate: bool,
    normal: Vec<String>,
    alternate: Vec<String>,
}

impl CountingGrid {
    fn new(log: Log) -> Self {
        let mut grid = Self {
            log,
            writes: 0,
            is_alternate: false,
            normal: (0..HISTORY_LINES).map(|row| format!("h{row}")).collect(),
            alternate: vec![String::new()],
        };
        grid.normal.push(String::new());
        grid.count();
        grid
    }

    fn count(&mut self) {
        self.normal[HISTORY_LINES] = format!("n{}", self.writes);
        self.alternate[0] = format!("alt{}", self.writes);
    }

    const fn lines(&self, screen: Screen) -> &Vec<String> {
        match screen {
            Screen::Normal => &self.normal,
            Screen::Alternate => &self.alternate,
        }
    }
}

struct TextLine<'a>(&'a str);

impl GridLine for TextLine<'_> {
    fn cell_count(&self) -> usize {
        self.0.len()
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

    fn push_text(&self, column: usize, text: &mut String) {
        text.push_str(&self.0[column..=column]);
    }

    fn has_text(&self, _: usize) -> bool {
        true
    }
}

impl Grid for CountingGrid {
    type Line<'a> = TextLine<'a>;

    fn write(&mut self, text: &str) {
        self.writes += 1;
        let (on, off) = (text.rfind("\x1b[?1049h"), text.rfind("\x1b[?1049l"));
        if on.is_some() || off.is_some() {
            self.is_alternate = on > off;
        }
        self.count();
        self.log
            .lock()
            .unwrap()
            .push(json!(["screen", short(text)]));
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        self.log
            .lock()
            .unwrap()
            .push(json!(["screen-size", columns, rows]));
    }

    fn cut_alternate_lines(&mut self) {}

    fn columns(&self) -> usize {
        80
    }

    fn rows(&self) -> usize {
        1
    }

    fn active(&self) -> Screen {
        if self.is_alternate {
            Screen::Alternate
        } else {
            Screen::Normal
        }
    }

    fn line_count(&self, screen: Screen) -> usize {
        self.lines(screen).len()
    }

    fn line(&self, screen: Screen, index: usize) -> Option<TextLine<'_>> {
        self.lines(screen).get(index).map(|text| TextLine(text))
    }

    fn base(&self, screen: Screen) -> usize {
        self.lines(screen).len() - 1
    }

    fn cursor(&self, screen: Screen) -> TerminalCursor {
        let col = self.lines(screen).last().unwrap().len();
        TerminalCursor { row: 0, col }
    }

    fn margins(&self) -> (usize, usize) {
        (0, 0)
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

struct Listener {
    log: Log,
    traces: Vec<OutputTrace>,
    without_consumer: HashSet<String>,
    drain_fails: bool,
    /// What the flush probe says the time is, while it measures.
    probe: Option<Instant>,
    flush_timers: Vec<(String, i64, Instant)>,
}

impl Listener {
    fn note(&self, entry: Value) {
        self.log.lock().unwrap().push(entry);
    }
}

impl OutputListener for Listener {
    fn flushed(&mut self, session_id: &str, text: &str, end_offset: usize) {
        self.note(json!(["flush", session_id, short(text), end_offset]));
    }

    fn drained(
        &mut self,
        session_id: &str,
        text: &str,
        end_offset: usize,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        self.note(json!(["drain", session_id, short(text), end_offset]));
        if self.drain_fails {
            return Err("nobody drains".into());
        }
        Ok(())
    }

    fn drain_failed(&mut self, error: &(dyn Error + Send + Sync)) {
        self.note(json!(["handled", "drain_listener", error.to_string()]));
    }

    fn alt_screen_entered(&mut self, session_id: &str) {
        self.note(json!(["alt-screen", session_id, true]));
    }

    fn alt_screen_left(&mut self, session_id: &str) {
        self.note(json!(["alt-screen", session_id, false]));
    }

    fn bracketed_paste_changed(&mut self, session_id: &str, is_on: bool) {
        self.note(json!(["paste", session_id, is_on]));
    }

    fn has_flush_consumer(&self, session_id: &str) -> bool {
        !self.without_consumer.contains(session_id)
    }

    fn pending_changed(&mut self, session_id: &str, units: usize) {
        self.note(json!(["pending", session_id, units]));
    }

    fn trace(&mut self, _: &str, event: OutputTrace) {
        self.traces.push(event);
    }

    fn flush_probe(&self) -> Option<Instant> {
        self.probe
    }

    fn flush_timer_ran(&mut self, session_id: &str, planned_ms: i64, armed_at: Instant) {
        self.flush_timers
            .push((session_id.to_owned(), planned_ms, armed_at));
    }
}

type Manager = BufferManager<CountingGrid, Listener>;

struct Driver {
    manager: Manager,
    log: Log,
    now: i64,
    /// Waits under way, and the place of the event that asked.
    waits: Vec<(SettleId, String)>,
}

fn geometry(value: &Value) -> Option<CarryoverGeometry> {
    value.as_object().map(|geometry| CarryoverGeometry {
        columns: number(&geometry["cols"]),
        rows: number(&geometry["rows"]),
        geometry_changed_at: geometry["geometryChangedAtRingIndex"]
            .as_u64()
            .map(|at| at as usize),
    })
}

fn number(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

impl Driver {
    fn new() -> Self {
        let log = Log::default();
        let grid_log = log.clone();
        let listener = Listener {
            log: log.clone(),
            traces: Vec::new(),
            without_consumer: HashSet::new(),
            drain_fails: false,
            probe: None,
            flush_timers: Vec::new(),
        };
        let new_grid = move |_: GridSize| CountingGrid::new(grid_log.clone());
        Self {
            manager: BufferManager::new(new_grid, 500, listener),
            log,
            now: START,
            waits: Vec::new(),
        }
    }

    fn note(&self, entry: Value) {
        self.log.lock().unwrap().push(entry);
    }

    fn init(&mut self, session_id: &str, previous_scrollback: String, columns: usize, rows: usize) {
        let start = SessionStart {
            previous_scrollback,
            columns,
            rows,
            ..SessionStart::default()
        };
        self.manager.init_session(session_id, start, self.now);
    }

    fn pass(&mut self, milliseconds: i64) -> Vec<String> {
        self.now += milliseconds;
        let is_due = self.manager.next_due().is_some_and(|due| due <= self.now);
        let settled = self.manager.run_due(self.now);
        assert!(is_due || settled.is_empty());
        let (over, waits) = std::mem::take(&mut self.waits)
            .into_iter()
            .partition(|(id, _)| settled.contains(id));
        self.waits = waits;
        let over: Vec<(SettleId, String)> = over;
        let mut labels: Vec<String> = over.into_iter().map(|(_, label)| label).collect();
        labels.sort();
        labels
    }

    fn act(&mut self, index: usize, event: &Value) {
        let name = event[0].as_str().unwrap();
        let id = event[1].as_str().unwrap_or_default();
        let text = |at: usize| event[at].as_str().unwrap();
        let now = self.now;
        match name {
            "init" => {
                let previous = event[2].as_str().map_or_else(
                    || event[2][0].as_str().unwrap().repeat(number(&event[2][1])),
                    str::to_owned,
                );
                let start = SessionStart {
                    previous_scrollback: previous,
                    previous_geometry: geometry(&event[5]),
                    columns: number(&event[3]),
                    rows: number(&event[4]),
                    is_transient: event[6].as_bool().unwrap(),
                };
                self.manager.init_session(id, start, now);
            }
            "carry" => {
                let start = SessionStart {
                    previous_scrollback: self.manager.raw_scrollback(id, false).to_owned(),
                    previous_geometry: self.manager.carryover_geometry(id),
                    columns: number(&event[3]),
                    rows: number(&event[4]),
                    is_transient: false,
                };
                self.manager.init_session(text(2), start, now);
            }
            "data" => self.manager.on_data(id, text(2), now),
            "repeat" => self
                .manager
                .on_data(id, &text(2).repeat(number(&event[3])), now),
            "resize" => {
                let is_wider =
                    self.manager
                        .on_resize(id, number(&event[2]), number(&event[3]), now);
                self.note(json!(["wider", is_wider]));
            }
            "input" => self.manager.note_input(id, now),
            "reset" => self
                .manager
                .reset_terminal_modes(id, event[2].as_bool().unwrap(), now),
            "remove" => self.manager.remove_session(id),
            "consumer" => {
                let without = &mut self.manager.listener_mut().without_consumer;
                if event[2].as_bool().unwrap() {
                    without.remove(id);
                } else {
                    without.insert(id.to_owned());
                }
            }
            "drain-fails" => self.manager.listener_mut().drain_fails = event[1].as_bool().unwrap(),
            "settle" => match self.manager.wait_for_resize_repaint(id, now) {
                RepaintWait::Settled => self.note(json!(["settled", index.to_string()])),
                RepaintWait::Until(settle_id) => self.waits.push((settle_id, index.to_string())),
            },
            "replay" => {
                let replay = self.manager.replay_snapshot(id);
                self.note(json!(["replay", short(&replay)]));
            }
            "scrollback" => {
                let scrollback = self.manager.scrollback(id);
                self.note(json!(["scrollback", short(&scrollback)]));
            }
            "raw" => {
                let [all, own] =
                    [false, true].map(|own| short(self.manager.raw_scrollback(id, own)));
                self.note(json!(["raw", all, own]));
            }
            "sums" => {
                let ring = sum(self.manager.raw_scrollback(id, false));
                let replay = sum(&self.manager.replay_snapshot(id));
                self.note(json!(["sums", ring, replay]));
            }
            "seed" => {
                let seed = self
                    .manager
                    .seed_frame(id, event[2].as_u64().map(|lines| lines as usize));
                let seed = json!({ "frame": seed.frame, "barrierOffset": seed.barrier_offset });
                self.note(json!(["seed", seed]));
            }
            "peek" => {
                let count = event[2]
                    .as_u64()
                    .map_or(PEEK_LINE_COUNT, |count| count as usize);
                let lines = self.manager.output_peek(id, count);
                self.note(json!(["peek", lines, self.manager.screen_rows(id)]));
            }
            "late" => {
                for label in self.pass(event[1].as_i64().unwrap()) {
                    self.note(json!(["settled", label]));
                }
            }
            "wait" => {
                for _ in 0..number(&event[1]) {
                    let labels = self.pass(1);
                    if !labels.is_empty() {
                        self.note(json!(["at", self.now - START]));
                    }
                    for label in labels {
                        self.note(json!(["settled", label]));
                    }
                }
            }
            _ => unreachable!("no such event: {name}"),
        }
    }

    fn sessions(&self) -> Vec<Value> {
        let describe = |id: &str| {
            let state = self.manager.dimension_state(id).unwrap();
            let stats = self.manager.buffer_stats(id).unwrap();
            let carry = self.manager.carryover_geometry(id).unwrap();
            json!([
                id,
                {
                    "lastCols": state.columns,
                    "lastRows": state.rows,
                    "pendingRepaintStacked": state.is_repaint_stacked,
                    "inAltScreen": state.in_alt_screen,
                    "geometryChangedAtRingIndex": state.geometry_changed_at,
                    "pendingRepaintAt": state.pending_repaint_at_ms.map(|at| at - START),
                },
                { "pendingBytes": stats.pending, "scrollbackBytes": stats.scrollback },
                {
                    "cols": carry.columns,
                    "rows": carry.rows,
                    "geometryChangedAtRingIndex": carry.geometry_changed_at,
                },
            ])
        };
        self.manager.session_ids().map(describe).collect()
    }
}

#[test]
fn does_what_the_original_does_with_every_event() {
    each_case("buffer-manager", |case| {
        let mut driver = Driver::new();
        let events: Vec<Value> = case.argument(0);
        let steps: Vec<Value> = events
            .iter()
            .enumerate()
            .map(|(index, event)| {
                driver.act(index, event);
                let log = std::mem::take(&mut *driver.log.lock().unwrap());
                json!({ "log": log, "sessions": driver.sessions() })
            })
            .collect();
        case.assert_returns(&steps);
    });
}

/// The screen's size is not in the recordings. `initSession` hands it on as it came.
#[test]
fn builds_the_screen_in_the_size_of_the_session() {
    let log = Log::default();
    let listener = Listener {
        log: log.clone(),
        traces: Vec::new(),
        without_consumer: HashSet::new(),
        drain_fails: false,
        probe: None,
        flush_timers: Vec::new(),
    };
    let sizes = log.clone();
    let new_grid = move |size: GridSize| {
        sizes.lock().unwrap().push(json!([size.columns, size.rows]));
        CountingGrid::new(Log::default())
    };
    let mut manager = BufferManager::new(new_grid, 500, listener);
    let start = |rows| SessionStart {
        columns: 120,
        rows,
        ..SessionStart::default()
    };
    manager.init_session("a", start(41), START);
    let rows = SessionStart::default().rows;
    manager.init_session("b", start(rows), START);
    assert_eq!(*log.lock().unwrap(), [json!([120, 41]), json!([120, 30])]);
}

const CLEAR: &str = "\x1b[2J";

/// The reasons are for the trace of a development build, which the recorder leaves out. These are the
/// branches of `waitForResizeRepaint` as the original has them.
#[test]
fn names_why_a_wait_ended() {
    let shell = "PS> ";
    let cases: [(&str, &[&str], i64, &str); 8] = [
        (CLEAR, &[], 500, "deadline"),
        (CLEAR, &[CLEAR], 500, "marker"),
        (CLEAR, &["x"], 500, "markerless-quiesce"),
        (CLEAR, &["resize", CLEAR], 500, "marker-and-quiesce"),
        (shell, &[], 500, "no-tui-marker"),
        (shell, &[CLEAR], 500, "no-marker-first-frame"),
        (shell, &["x"], 500, "no-marker-quiesce"),
        (
            shell,
            &["\x1b[?2026h", "keep writing"],
            160,
            "no-marker-deadline",
        ),
    ];
    for (drawn, answers, duration, reason) in cases {
        let mut driver = Driver::new();
        driver.init("a", String::new(), 80, 30);
        driver.manager.on_data("a", drawn, driver.now);
        driver.now += 1;
        driver.manager.on_resize("a", 90, 30, driver.now);
        let answer = |driver: &mut Driver| {
            for answer in answers {
                if *answer == "resize" {
                    driver.manager.on_resize("a", 100, 30, driver.now);
                } else {
                    driver.manager.on_data("a", answer, driver.now);
                }
            }
        };
        // A clear before the wait begins would make a shell look like an agent.
        let answers_during_wait = drawn == shell;
        if !answers_during_wait {
            answer(&mut driver);
        }
        let wait = driver.manager.wait_for_resize_repaint("a", driver.now);
        assert!(matches!(wait, RepaintWait::Until(_)));
        if answers_during_wait {
            answer(&mut driver);
        }
        for _ in 0..duration {
            if answers.contains(&"keep writing") {
                driver.manager.on_data("a", "x", driver.now);
            }
            driver.pass(1);
        }
        let reasons = settle_reasons(&driver.manager.listener_mut().traces);
        assert_eq!(reasons, [reason], "{drawn:?} {answers:?}");
    }
}

fn settle_reasons(traces: &[OutputTrace]) -> Vec<&'static str> {
    let reason = |trace: &OutputTrace| match trace {
        OutputTrace::Settle { reason, .. } => Some(reason.as_str()),
        _ => None,
    };
    traces.iter().filter_map(reason).collect()
}

#[test]
fn names_a_wait_that_never_began_and_what_a_replay_was_made_from() {
    let mut driver = Driver::new();
    driver.init("a", String::new(), 80, 30);
    let wait = |driver: &mut Driver| driver.manager.wait_for_resize_repaint("a", driver.now);
    assert_eq!(wait(&mut driver), RepaintWait::Settled);
    driver.manager.on_data("a", "x", driver.now);
    driver.manager.replay_snapshot("a");
    driver.manager.on_resize("a", 90, 30, driver.now);
    driver.manager.replay_snapshot("a");
    driver.manager.on_data("a", "\x1b[?1049h", driver.now);
    driver.manager.replay_snapshot("a");
    assert_eq!(wait(&mut driver), wait(&mut driver));
    driver.init("a", String::new(), 80, 30);
    driver.manager.on_resize("a", 90, 30, driver.now);
    driver.now += 2_001;
    assert_eq!(wait(&mut driver), RepaintWait::Settled);

    let traces = &driver.manager.listener_mut().traces;
    assert_eq!(
        settle_reasons(traces),
        ["not-armed", "joined", "stale-stamp"]
    );
    let source = |trace: &OutputTrace| match trace {
        OutputTrace::ScrollbackSample { source, .. } => Some(*source),
        _ => None,
    };
    let sources: Vec<SampleSource> = traces.iter().filter_map(source).collect();
    assert_eq!(
        sources,
        [
            SampleSource::ByteReplay,
            SampleSource::GeometryChange,
            SampleSource::AltScreen
        ]
    );
}

/// The recorder leaves the probe out as well. This is `scheduleFlush` as the original has it.
#[test]
fn tells_the_probe_of_each_flush_timer_that_was_set_while_it_measured() {
    let mut driver = Driver::new();
    driver.init("a", String::new(), 80, 30);
    driver.manager.on_data("a", "not measured", driver.now);
    let armed_at = Instant::now();
    driver.manager.listener_mut().probe = Some(armed_at);
    driver.pass(16);
    assert_eq!(driver.manager.listener_mut().flush_timers, []);

    driver.manager.on_data("a", "\x1b[?1049h", driver.now);
    driver.pass(16);
    driver.manager.note_input("a", driver.now);
    driver
        .manager
        .on_data("a", "an answer to input", driver.now);
    driver.pass(0);
    driver.manager.on_data("a", "never sent", driver.now);
    driver.manager.remove_session("a");
    driver.manager.listener_mut().probe = None;
    driver.pass(16);
    let expected = [16, 0, 0].map(|planned_ms| ("a".to_owned(), planned_ms, armed_at));
    assert_eq!(driver.manager.listener_mut().flush_timers, expected);
}

/// A recording cannot tell half an emoji from U+FFFD, so this looks at the batches themselves.
#[test]
fn sends_an_emoji_whole_when_a_batch_ends_inside_it() {
    #[derive(Default)]
    struct Batches(String, Vec<(usize, usize)>);
    impl OutputListener for Batches {
        fn flushed(&mut self, _: &str, text: &str, end_offset: usize) {
            self.0.push_str(text);
            self.1.push((text.encode_utf16().count(), end_offset));
        }
        fn drained(
            &mut self,
            _: &str,
            _: &str,
            _: usize,
        ) -> Result<(), Box<dyn Error + Send + Sync>> {
            Ok(())
        }
        fn drain_failed(&mut self, _: &(dyn Error + Send + Sync)) {}
        fn alt_screen_entered(&mut self, _: &str) {}
        fn alt_screen_left(&mut self, _: &str) {}
        fn bracketed_paste_changed(&mut self, _: &str, _: bool) {}
        fn trace(&mut self, _: &str, _: OutputTrace) {}
        fn flush_timer_ran(&mut self, _: &str, _: i64, _: Instant) {}
        fn has_flush_consumer(&self, _: &str) -> bool {
            true
        }
        fn pending_changed(&mut self, _: &str, _: usize) {}
    }

    let mut manager = BufferManager::new(
        |_| CountingGrid::new(Log::default()),
        500,
        Batches::default(),
    );
    let start = SessionStart {
        columns: 80,
        rows: 30,
        ..SessionStart::default()
    };
    manager.init_session("a", start, START);
    let output = format!("x{}", "😀".repeat(200_000));
    manager.on_data("a", &output, START);
    while let Some(due) = manager.next_due() {
        manager.run_due(due);
    }
    let Batches(sent, batches) = manager.listener_mut();
    assert!(*sent == output);
    // `surrogateSafeFlushEnd` ends one unit before 256 * 1024.
    assert_eq!(*batches, [(262_143, 262_143), (137_858, 400_001)]);
}

/// A terminal that answers its program's questions for an earlier session's output has a second screen. It has to
/// have the size of the terminal, or its answers are about another one.
#[test]
fn both_screens_of_a_terminal_that_answers_get_its_new_size() {
    let mut driver = Driver::new();
    driver.manager.will_answer("nobody");
    assert!(driver.manager.buffer_stats("nobody").is_none());
    driver.init("one", "an earlier session".to_owned(), 80, 24);
    driver.manager.will_answer("one");
    driver.log.lock().unwrap().clear();
    driver.manager.on_resize("one", 100, 30, driver.now);
    let sized = json!(["screen-size", 100, 30]);
    let log = driver.log.lock().unwrap();
    assert_eq!(
        log.iter().filter(|entry| **entry == sized).count(),
        2,
        "{log:?}"
    );
}

/// A screen that asks after a session that is gone, or never was, gets no output and nothing is sent for it.
#[test]
fn a_session_that_is_not_there_has_no_output() {
    let mut driver = Driver::new();
    assert_eq!(driver.manager.scrollback("nobody"), "");
    assert_eq!(*driver.log.lock().unwrap(), Vec::<Value>::new());
}
