//! How output gets into a terminal and keys out of it, and the wait for the agent's frame after a new size. They are
//! driven by the steps the original was driven by.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use kangentic_ui_app::hooks::use_terminal::incoming_write_queue::{
    DEFAULT_INCOMING_CHUNK, IncomingWriteQueue, IncomingWrites, OutputTerminal,
    write_chunked_to_terminal,
};
use kangentic_ui_app::hooks::use_terminal::terminal_repaint_wait::{
    self, TerminalRepaintWait, is_agent_finished_frame, ms_until_repaint_settles,
};
use kangentic_ui_app::hooks::use_terminal::write_batcher::WriteBatcher;
use kangentic_ui_utils_text::page::{Microtasks, Timers};
use serde_json::{Value, json};

use crate::cases;
use crate::page::{
    FakeMicrotasks, FakeSpawn, FakeTimers, Log, drive, no_trace, number, step_name, text,
};

/// Answers each step with what was written down during it.
fn drive_log(steps: &[Value], log: &Log, mut run: impl FnMut(&Value)) -> Vec<Vec<String>> {
    let mut answer = |step| {
        run(step);
        log.take()
    };
    steps.iter().map(&mut answer).collect()
}

/// The clock of these tests moves by whole milliseconds, which the recording holds as whole numbers.
fn whole(ms: f64) -> i64 {
    #[expect(clippy::cast_possible_truncation, reason = "a whole number already")]
    let whole = ms as i64;
    whole
}

/// A number as JSON writes it in JavaScript, where a whole one has no decimal point.
fn shown(number: f64) -> Value {
    serde_json::from_str(&number.to_string()).unwrap()
}

#[test]
fn times_the_agents_frame() {
    for case in cases("repaint-settles") {
        let settles = ms_until_repaint_settles(
            case.argument(0),
            case.argument(1),
            case.argument(2),
            case.argument(3),
        );
        case.assert_returns(&shown(settles));
    }
    for case in cases("agent-finished-frame") {
        case.assert_returns(&is_agent_finished_frame(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
}

#[test]
fn waits_for_the_agents_frame() {
    for case in cases("terminal-repaint-wait") {
        let timers = FakeTimers::new();
        let spawn = FakeSpawn::default();
        let wait = TerminalRepaintWait::new(Rc::clone(&timers) as Rc<dyn Timers>, no_trace());
        let log = Log::default();
        let mut begun = 0;
        let steps: Vec<Value> = case.argument(0);
        let mut run = |step: &Value| {
            match step_name(step) {
                "begin" => {
                    let (landed, log, clock, index) =
                        (wait.begin(), log.clone(), Rc::clone(&timers), begun);
                    begun += 1;
                    let note = move |()| log.add(format!("landed {index} at {}", clock.now()));
                    kangentic_ui_utils_board::page::Spawn::spawn(
                        &spawn,
                        landed.map(note).boxed_local(),
                    );
                }
                "resize" => wait.note_pty_resize(),
                "output" => wait.note_output(text(&step[1])),
                "release" => wait.release(),
                "dispose" => wait.dispose(),
                _ => {
                    // The recorder lets promises run after each timer, so go a millisecond at a time.
                    for _ in 0..whole(number(&step[1])) {
                        timers.advance(1.0);
                        spawn.run();
                    }
                }
            }
            spawn.run();
        };
        let answer = |step| {
            run(step);
            json!({ "log": log.take() })
        };
        case.assert_returns(&steps.iter().map(answer).collect::<Vec<_>>());
    }
}

#[test]
fn joins_what_is_written_in_one_go() {
    for case in cases("write-batcher") {
        let microtasks = Rc::new(FakeMicrotasks::default());
        let log = Log::default();
        let written = log.clone();
        let write = move |payload: String| written.add(payload);
        let batcher = WriteBatcher::new(Rc::clone(&microtasks) as Rc<dyn Microtasks>, write);
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive_log(&steps, &log, |step| match step_name(step) {
            "schedule" => batcher.schedule(text(&step[1])),
            "flush" => batcher.flush(),
            _ => microtasks.run(),
        }));
    }
}

type Done = Box<dyn FnOnce()>;

/// A terminal that takes a write in when a test says so.
struct SlowTerminal {
    log: Log,
    written: RefCell<Vec<Done>>,
}

impl SlowTerminal {
    fn new(log: &Log) -> Rc<Self> {
        Rc::new(Self {
            log: log.clone(),
            written: RefCell::default(),
        })
    }

    /// Takes the oldest write in. False when there was none.
    fn take_in(&self) -> bool {
        let done = {
            let mut written = self.written.borrow_mut();
            (!written.is_empty()).then(|| written.remove(0))
        };
        done.map(|done| done()).is_some()
    }
}

impl OutputTerminal for SlowTerminal {
    fn write(&self, data: &str, done: Done) {
        self.log.add(format!("write {data}"));
        self.written.borrow_mut().push(done);
    }
}

#[derive(Clone)]
struct Pane {
    log: Log,
    terminal: Rc<SlowTerminal>,
    is_mounted: Rc<Cell<bool>>,
    drops: Rc<Cell<bool>>,
    holds: Rc<Cell<bool>>,
}

impl IncomingWrites for Pane {
    fn terminal(&self) -> Option<Rc<dyn OutputTerminal>> {
        self.is_mounted
            .get()
            .then(|| Rc::clone(&self.terminal) as _)
    }

    fn should_drop(&self) -> bool {
        self.drops.get()
    }

    fn should_hold(&self) -> bool {
        self.holds.get()
    }

    fn ack(&self, length: usize) {
        self.log.add(format!("ack {length}"));
    }

    fn slice_parsed(&self, length: usize) {
        self.log.add(format!("parsed {length}"));
    }
}

#[test]
fn feeds_output_in_slices() {
    for case in cases("incoming-write-queue") {
        let log = Log::default();
        let pane = Pane {
            log: log.clone(),
            terminal: SlowTerminal::new(&log),
            is_mounted: Rc::new(Cell::new(true)),
            drops: Rc::default(),
            holds: Rc::default(),
        };
        let (microtasks, spawn) = (Rc::new(FakeMicrotasks::default()), FakeSpawn::default());
        let queue = IncomingWriteQueue::new(
            Box::new(pane.clone()),
            Rc::clone(&microtasks) as Rc<dyn Microtasks>,
            case.argument(0),
        );
        let mut waits = 0;
        let settled: Rc<RefCell<Vec<usize>>> = Rc::default();
        let steps: Vec<Value> = case.argument(1);
        let mut run = |step: &Value| match step_name(step) {
            "push" => queue.push(text(&step[1])),
            "parsed" => {
                pane.terminal.take_in();
            }
            "kick" => queue.kick(),
            "reset" => {
                let dropped = queue.reset();
                log.add(format!("dropped {dropped}"));
            }
            "settled" => {
                let (settled, index) = (Rc::clone(&settled), waits);
                waits += 1;
                let note = queue
                    .settled()
                    .map(move |()| settled.borrow_mut().push(index));
                kangentic_ui_utils_board::page::Spawn::spawn(&spawn, note.boxed_local());
            }
            "terminal" => pane.is_mounted.set(step[1] == true),
            "drop" => pane.drops.set(step[1] == true),
            "hold" => pane.holds.set(step[1] == true),
            _ => {
                microtasks.run();
                spawn.run();
            }
        };
        case.assert_returns(&drive(&steps, &log, |step| {
            run(step);
            json!(settled.take())
        }));
    }
}

/// More than one slice's worth read from the front, so the queue gives the space back.
#[test]
fn a_flood_keeps_its_order() {
    struct Collected(RefCell<String>, RefCell<Option<Done>>);
    impl OutputTerminal for Collected {
        fn write(&self, data: &str, done: Done) {
            self.0.borrow_mut().push_str(data);
            *self.1.borrow_mut() = Some(done);
        }
    }
    struct Mounted(Rc<Collected>);
    impl IncomingWrites for Mounted {
        fn terminal(&self) -> Option<Rc<dyn OutputTerminal>> {
            Some(Rc::clone(&self.0) as _)
        }
        fn should_drop(&self) -> bool {
            false
        }
        fn ack(&self, _length: usize) {}
    }
    let terminal = Rc::new(Collected(RefCell::default(), RefCell::default()));
    let pane = Box::new(Mounted(Rc::clone(&terminal)));
    let queue = IncomingWriteQueue::new(pane, Rc::new(FakeMicrotasks::default()), 7);
    let mut sent = String::new();
    for round in 0..200 {
        let output = format!("line {round} \u{1f680}\n");
        queue.push(&output);
        sent.push_str(&output);
        let done = terminal.1.take();
        done.unwrap()();
    }
    while let Some(done) = terminal.1.take() {
        done();
    }
    assert_eq!(*terminal.0.borrow(), sent);
}

#[test]
fn writes_a_replay_in_slices() {
    for case in cases("write-chunked") {
        let log = Log::default();
        let terminal = SlowTerminal::new(&log);
        let done = log.clone();
        let (asks, asks_before_abort) = (Cell::new(0), case.argument::<Option<u32>>(2));
        let should_abort = move || {
            asks.set(asks.get() + 1);
            asks_before_abort.is_some_and(|allowed| asks.get() > allowed)
        };
        write_chunked_to_terminal(
            Rc::clone(&terminal) as Rc<dyn OutputTerminal>,
            case.argument(0),
            move || done.add("done"),
            case.argument(1),
            should_abort,
        );
        while terminal.take_in() {}
        case.assert_returns(&log.take());
    }
}

#[test]
fn keeps_the_originals_numbers() {
    for case in cases("terminal-output-constants") {
        #[expect(clippy::cast_precision_loss, reason = "small numbers")]
        let chunk = DEFAULT_INCOMING_CHUNK as f64;
        case.assert_returns(&json!({
            "AGENT_FRAME_EARLIEST_MS": shown(terminal_repaint_wait::AGENT_FRAME_EARLIEST_MS),
            "AGENT_FRAME_SETTLE_MS": shown(terminal_repaint_wait::AGENT_FRAME_SETTLE_MS),
            "DEFAULT_INCOMING_CHUNK": shown(chunk),
            "REPAINT_WAIT_MAX_MS": shown(terminal_repaint_wait::REPAINT_WAIT_MAX_MS),
            "REPAINT_WAIT_MIN_MS": shown(terminal_repaint_wait::REPAINT_WAIT_MIN_MS),
            "REPAINT_WAIT_QUIET_MS": shown(terminal_repaint_wait::REPAINT_WAIT_QUIET_MS),
            "REPAINT_WAIT_UNSENT_MS": shown(terminal_repaint_wait::REPAINT_WAIT_UNSENT_MS),
        }));
    }
}
