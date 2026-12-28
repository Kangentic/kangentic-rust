//! The helpers of a terminal that keep state, driven by the steps the original was driven by.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use indexmap::IndexSet;
use kangentic_shared_types::GpuGraphicsStatus;
use kangentic_ui_utils_text::incoming_write_queue::{
    IncomingWriteQueue, IncomingWrites, OutputTerminal, write_chunked_to_terminal,
};
use kangentic_ui_utils_text::page::{Frames, Microtasks, Timers};
use kangentic_ui_utils_text::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::registration::Registration;
use kangentic_ui_utils_text::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_utils_text::terminal_font::schedule_font_apply;
use kangentic_ui_utils_text::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_utils_text::terminal_layout_transition::{
    HiddenFrameCount, LayoutElement, TerminalLayouts, next_frame, terminal_layout_scope_of,
};
use kangentic_ui_utils_text::terminal_mount_registry::MountedTerminals;
use kangentic_ui_utils_text::terminal_repaint_wait::TerminalRepaintWait;
use kangentic_ui_utils_text::terminal_typing::TerminalTyping;
use kangentic_ui_utils_text::terminal_webgl::{
    AttachWebglOptions, CreateWebglAddon, WebglAddon, WebglAttachments,
};
use kangentic_ui_utils_text::write_batcher::WriteBatcher;
use serde_json::{Value, json};

use crate::cases;
use crate::page::{
    FakeMicrotasks, FakeSpawn, FakeTimers, Log, drive, index, leave, logged_failures, no_trace,
    number, step_name, text, texts, with_logged_lines,
};

/// The same for a recording that keeps only what was written down.
fn drive_log(steps: &[Value], log: &Log, mut run: impl FnMut(&Value)) -> Vec<Vec<String>> {
    let mut answer = |step| {
        run(step);
        log.take()
    };
    steps.iter().map(&mut answer).collect()
}

/// Whether `wanted` is in `all` in this order, with others between them or not.
fn is_part_of(wanted: &[&str], all: &[&str]) -> bool {
    let mut rest = all.iter();
    wanted.iter().all(|one| rest.any(|other| other == one))
}

/// While somebody types the original holds a new terminal back for up to 6 s, because xterm takes long to build. Here
/// it is 500 ms at most. So each terminal is built in the same order, and never later than in the original.
fn assert_no_later(recorded: &Value, played: &[Value], label: &str) {
    let (mut original, mut ours) = (Vec::new(), Vec::new());
    for (index, (recorded, played)) in recorded.as_array().unwrap().iter().zip(played).enumerate() {
        original.extend(texts(&recorded["log"]));
        ours.extend(texts(&played["log"]));
        assert!(
            is_part_of(&original, &ours),
            "{label}, step {index}: the original has built {original:?}, the port {ours:?}"
        );
        assert_eq!(
            recorded["state"][1], played["state"][1],
            "{label}, step {index}"
        );
    }
}

fn queue_of(timers: &Rc<FakeTimers>, typing: &Rc<TerminalTyping>) -> Rc<TerminalInitQueue> {
    TerminalInitQueue::new(
        Rc::clone(timers) as Rc<dyn Timers>,
        Rc::clone(timers) as Rc<dyn Frames>,
        Rc::clone(typing),
        Box::new(|| false),
    )
}

#[test]
fn a_terminal_takes_the_first_gap_between_two_keys() {
    let timers = FakeTimers::new();
    let typing = Rc::new(TerminalTyping::default());
    let queue = queue_of(&timers, &typing);
    let log = Log::default();
    let press = || {
        let key = serde_json::from_value(json!({ "key": "a" })).unwrap();
        typing.note_terminal_keydown(&key, timers.now());
    };
    let ask = |name: &str| {
        let (log, name) = (log.clone(), name.to_owned());
        queue.enqueue(move || log.add(name))
    };
    // Ten keys a second. The echo of the last one is on the screen after 40 ms.
    press();
    let _first = ask("first");
    timers.draw_frame();
    timers.advance(39.0);
    timers.draw_frame();
    assert!(log.take().is_empty());
    timers.advance(1.0);
    timers.draw_frame();
    assert_eq!(log.take(), ["first"]);

    // A key that is held down leaves no gap, so it holds the terminal for half a second.
    let _second = ask("second");
    for _ in 0..16 {
        press();
        timers.advance(30.0);
        timers.draw_frame();
    }
    assert!(log.take().is_empty());
    press();
    timers.advance(20.0);
    timers.draw_frame();
    assert_eq!(log.take(), ["second"]);
}

#[test]
fn builds_one_terminal_a_frame() {
    let recording: Value =
        serde_json::from_str(include_str!("../../fixtures/terminal-init-queue.json")).unwrap();
    let mut held = 0;
    for (case, recorded) in cases("terminal-init-queue")
        .into_iter()
        .zip(recording["cases"].as_array().unwrap())
    {
        let timers = FakeTimers::new();
        let typing = Rc::new(TerminalTyping::default());
        let is_dragging = Rc::new(Cell::new(false));
        let dragging = Rc::clone(&is_dragging);
        let queue = TerminalInitQueue::new(
            Rc::clone(&timers) as Rc<dyn Timers>,
            Rc::clone(&timers) as Rc<dyn Frames>,
            Rc::clone(&typing),
            Box::new(move || dragging.get()),
        );
        let log = Log::default();
        let mut places = Vec::new();
        let steps: Vec<Value> = case.argument(0);
        let played = drive(&steps, &log, |step| {
            match step_name(step) {
                "enqueue" => {
                    let (log, name) = (log.clone(), text(&step[1]).to_owned());
                    places.push(Some(queue.enqueue(move || log.add(name))));
                }
                "cancel" => leave(&mut places, step),
                "key" => {
                    let event = serde_json::from_value(step[1].clone()).unwrap();
                    typing.note_terminal_keydown(&event, timers.now());
                }
                "pointer" => typing.note_pointer_down(),
                "drag" => {
                    is_dragging.set(step[1] == true);
                    if step[1] == false {
                        queue.board_drag_ended();
                    }
                }
                "wait" => timers.advance(number(&step[1])),
                _ => timers.draw_frame(),
            }
            let since_key = typing.ms_since_keydown(timers.now());
            json!([
                queue.pending_count(),
                Some(since_key).filter(|since| since.is_finite()).map(whole)
            ])
        });
        if steps.iter().any(|step| step_name(step) == "key") {
            assert_no_later(&recorded["output"], &played, &recorded["input"].to_string());
            held += 1;
        } else {
            case.assert_returns(&played);
        }
    }
    assert!(held > 0);
}

/// The clock of these tests moves by whole milliseconds, which the recording holds as whole numbers.
fn whole(ms: f64) -> i64 {
    #[expect(clippy::cast_possible_truncation, reason = "a whole number already")]
    let whole = ms as i64;
    whole
}

/// The top of each scope's terminal, by the scope's name.
type Tops = Rc<RefCell<HashMap<String, f64>>>;

/// An element named by its place, such as `A/1` for one inside the scope `A`.
#[derive(Clone)]
struct Place {
    name: String,
    tops: Tops,
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl LayoutElement for Place {
    fn is_connected(&self) -> bool {
        !self.name.starts_with("gone")
    }

    fn contains(&self, other: &Self) -> bool {
        let inside = other.name.strip_prefix(&self.name);
        inside.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    fn closest_layout_scope(&self) -> Option<Self> {
        let scope = self.name.split('/').next()?;
        Some(Self {
            name: scope.to_owned(),
            tops: Rc::clone(&self.tops),
        })
    }

    fn terminal_boxes(&self) -> Vec<[f64; 4]> {
        let top = self
            .tops
            .borrow()
            .get(&self.name)
            .copied()
            .unwrap_or_default();
        vec![[0.0, top, 100.0, 50.0]]
    }

    fn trace_name(&self) -> String {
        "DIV".to_owned()
    }
}

#[test]
fn holds_frames_while_a_layout_change_lands() {
    for case in cases("terminal-layouts") {
        let timers = FakeTimers::new();
        let is_hidden = Rc::new(Cell::new(false));
        let hidden = Rc::clone(&is_hidden);
        let layouts = TerminalLayouts::new(
            Rc::clone(&timers) as Rc<dyn Timers>,
            Rc::clone(&timers) as Rc<dyn Frames>,
            no_trace(),
            Box::new(move || hidden.get()),
        );
        let tops = Tops::default();
        let at = |name: &Value| {
            name.as_str().map(|name| Place {
                name: name.to_owned(),
                tops: Rc::clone(&tops),
            })
        };
        let log = Log::default();
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive(&steps, &log, |step| {
            match step_name(step) {
                "change" => {
                    let scope = terminal_layout_scope_of(at(&step[1]).as_ref());
                    layouts.run_layout_change(scope.as_ref(), || {
                        log.add("changed");
                        if let Some(scope) = &scope {
                            tops.borrow_mut()
                                .insert(scope.name.clone(), number(&step[2]));
                        }
                    });
                }
                "move" => {
                    tops.borrow_mut()
                        .insert(text(&step[1]).to_owned(), number(&step[2]));
                }
                "fit" => layouts.note_terminal_fit(at(&step[1]).as_ref()),
                "frame" => {
                    timers.advance(number(&step[1]));
                    timers.draw_frame();
                }
                "wait" => timers.advance(number(&step[1])),
                _ => is_hidden.set(step[1] == true),
            }
            let places = json!([null, "A", "A/1", "A/2", "B", "B/1", "gone", "gone/1"]);
            let landing = |place: &&Value| layouts.is_landing_for(at(place).as_ref());
            json!(
                places
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(landing)
                    .collect::<Vec<_>>()
            )
        }));
    }
}

#[test]
fn counts_frames_drawn_while_hidden() {
    for case in cases("terminal-frames") {
        let clock = FakeTimers::new();
        let (timers, frames): (Rc<dyn Timers>, Rc<dyn Frames>) =
            (Rc::clone(&clock) as _, Rc::clone(&clock) as _);
        let log = Log::default();
        let shown_at = Rc::new(Cell::new(None));
        let mut counts: Vec<Option<HiddenFrameCount>> = Vec::new();
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive(&steps, &log, |step| {
            let mut hidden = None;
            match step_name(step) {
                "count" => counts.push(Some(HiddenFrameCount::start(&frames))),
                "finish" => {
                    let count = counts.get_mut(index(&step[1])).and_then(Option::take);
                    let shown_at = shown_at.get().filter(|_| step[2] == true);
                    hidden = count.map(|count| count.finish(shown_at));
                }
                "next" => {
                    let (log, shown_at) = (log.clone(), Rc::clone(&shown_at));
                    next_frame(&timers, &*frames, move |time| {
                        shown_at.set(time);
                        log.add(
                            time.map_or_else(
                                || "next null".to_owned(),
                                |time| format!("next {time}"),
                            ),
                        );
                    });
                }
                "frame" => {
                    clock.advance(number(&step[1]));
                    clock.draw_frame();
                }
                _ => clock.advance(number(&step[1])),
            }
            json!(hidden)
        }));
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
fn tells_which_sessions_have_a_terminal() {
    for case in cases("terminal-mounts") {
        let microtasks = Rc::new(FakeMicrotasks::default());
        let log = Log::default();
        let told = log.clone();
        let set_mounted = move |mounted: Vec<String>| told.add(mounted.join(" "));
        let terminals =
            MountedTerminals::new(Rc::clone(&microtasks) as Rc<dyn Microtasks>, set_mounted);
        let mut places = Vec::new();
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive_log(&steps, &log, |step| match step_name(step) {
            "mount" => places.push(Some(terminals.register(step[1].as_str()))),
            "unmount" => leave(&mut places, step),
            _ => microtasks.run(),
        }));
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

#[test]
fn tells_a_terminal_that_it_is_back() {
    for case in cases("parked-terminals") {
        let parked = ParkedTerminals::new(no_trace());
        let log = Log::default();
        let mut places: Vec<Option<Registration>> = Vec::new();
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive(&steps, &log, |step| {
            match step_name(step) {
                "sync" => {
                    let sessions: IndexSet<String> =
                        texts(&step[1]).into_iter().map(str::to_owned).collect();
                    parked.sync(sessions);
                }
                "listen" => {
                    let session = text(&step[1]);
                    let (log, line) = (log.clone(), format!("{} {session}", places.len()));
                    places.push(Some(
                        parked.on_reveal(session, move || log.add(line.clone())),
                    ));
                }
                _ => leave(&mut places, step),
            }
            let sessions = ["a", "b", "c"];
            json!(
                sessions
                    .into_iter()
                    .filter(|session| parked.is_parked(session))
                    .collect::<Vec<_>>()
            )
        }));
    }
}

#[test]
fn opens_a_find_bar_from_a_header() {
    for case in cases("terminal-find-registry") {
        let registry = TerminalFindRegistry::default();
        let log = Log::default();
        let (mut bars, mut listeners) = (Vec::new(), Vec::new());
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive(&steps, &log, |step| {
            match step_name(step) {
                "register" => {
                    let (toggled, line) = (log.clone(), format!("toggle {}", bars.len()));
                    let toggle = move || toggled.add(line.clone());
                    bars.push(Some(registry.register(text(&step[1]), toggle)));
                }
                "leave" => leave(&mut bars, step),
                "open" => registry.set_open(text(&step[1]), step[2] == true),
                "toggle" => registry.toggle(step[1].as_str()),
                "subscribe" => {
                    let (changed, line) = (log.clone(), format!("changed {}", listeners.len()));
                    listeners.push(Some(registry.subscribe(move || changed.add(line.clone()))));
                }
                _ => leave(&mut listeners, step),
            }
            json!([Some("a"), Some("b"), None].map(|session| registry.state(session)))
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
fn applies_a_font_once_it_has_loaded() {
    for case in cases("font-apply") {
        let log = Log::default();
        let spawn = FakeSpawn::default();
        let (loading, applied) = (log.clone(), log.clone());
        // Whether it loads or fails, the future ends.
        let load = move || -> LocalBoxFuture<'static, ()> {
            loading.add("load");
            ready(()).boxed_local()
        };
        let pending =
            schedule_font_apply(case.argument(0), load, move || applied.add("apply"), &spawn);
        log.add("scheduled");
        if case.argument(2) {
            pending.cancel();
        }
        spawn.run();
        case.assert_returns(&log.take());
    }
}

struct LoggedAddon {
    log: Log,
    index: usize,
}

impl WebglAddon for LoggedAddon {
    fn clear_texture_atlas(&self) {
        self.log.add(format!("clear {}", self.index));
    }

    fn dispose(&self) {
        self.log.add(format!("dispose {}", self.index));
    }
}

type LoseContext = Rc<dyn Fn()>;

/// Makes the renderers of one case. `works` decides whether the next one does.
#[derive(Clone, Default)]
struct Maker {
    log: Log,
    how: Rc<RefCell<String>>,
    losers: Rc<RefCell<Vec<LoseContext>>>,
}

impl Maker {
    fn create(&self) -> CreateWebglAddon {
        let maker = self.clone();
        Box::new(move |on_context_loss| {
            let how = maker.how.borrow().clone();
            if how == "fails" {
                return None;
            }
            let index = maker.losers.borrow().len();
            maker.losers.borrow_mut().push(Rc::from(on_context_loss));
            maker.log.add(format!("make {index}"));
            let log = maker.log.clone();
            let addon = LoggedAddon { log, index };
            if how == "does not load" {
                addon.dispose();
                return None;
            }
            Some(Rc::new(addon) as Rc<dyn WebglAddon>)
        })
    }
}

#[test]
fn shares_webgl_between_terminals() {
    for case in cases("terminal-webgl") {
        let log = Log::default();
        let timers = FakeTimers::new();
        let page = WebglAttachments::new(
            Rc::clone(&timers) as Rc<dyn Timers>,
            no_trace(),
            logged_failures(&log),
        );
        let graphics = |software_rendering, webgl_available, status: &str| GpuGraphicsStatus {
            software_rendering,
            webgl_available,
            webgl_feature_status: status.to_owned(),
            notice_pending: false,
        };
        page.set_graphics_support(&graphics(false, true, "enabled"));
        let maker = Maker {
            log: log.clone(),
            ..Maker::default()
        };
        let (mut attached, mut reserved, mut listening) = (Vec::new(), Vec::new(), Vec::new());
        let mut run = |step: &Value| match step_name(step) {
            "attach" => {
                let key = text(&step[1]);
                let (drawn, session) = (log.clone(), key.to_owned());
                let on_change = move |renderer| {
                    let renderer = serde_json::to_value(renderer).unwrap();
                    drawn.add(format!("{session} draws with {}", text(&renderer)));
                };
                let options = AttachWebglOptions {
                    create_addon: maker.create(),
                    retry_delays_ms: case.argument::<Option<Vec<f64>>>(1).unwrap_or_default(),
                    attach_budget: case.argument(0),
                    on_renderer_change: Some(Box::new(on_change)),
                };
                attached.push(Some(page.attach(key, options)));
            }
            "detach" => leave(&mut attached, step),
            "lose" => {
                let lose = maker.losers.borrow().get(index(&step[1])).cloned();
                if let Some(lose) = lose {
                    lose();
                }
            }
            "make" => *maker.how.borrow_mut() = text(&step[1]).to_owned(),
            "wait" => timers.advance(number(&step[1])),
            "plan" => page.apply_plan(texts(&step[1]), texts(&step[2])),
            "font" => page.font_changed(text(&step[1])),
            "reserve" => reserved.push(Some(page.reserve_context(text(&step[1])))),
            "unreserve" => leave(&mut reserved, step),
            "graphics" => page.set_graphics_support(&graphics(
                step[1] == true,
                step[2] == true,
                "disabled_off",
            )),
            "listen" => {
                let (changed, line) = (log.clone(), format!("changed {}", listening.len()));
                listening.push(Some(page.on_changed(move || changed.add(line.clone()))));
            }
            _ => leave(&mut listening, step),
        };
        let steps: Vec<Value> = case.argument(2);
        case.assert_returns(&drive(&steps, &log, |step| {
            with_logged_lines(&log, || run(step));
            json!({ "report": page.report(), "reserved": page.reservation_count() })
        }));
    }
}
