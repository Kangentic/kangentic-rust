//! The helpers of a terminal that keep state, driven by the steps the original was driven by.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use indexmap::IndexSet;
use kangentic_shared_types::GpuGraphicsStatus;
use kangentic_ui_utils_text::page::{Frames, Microtasks, Timers};
use kangentic_ui_utils_text::registration::Registration;
use kangentic_ui_utils_text::terminal::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_utils_text::terminal::terminal_font::schedule_font_apply;
use kangentic_ui_utils_text::terminal::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::{
    HiddenFrameCount, LayoutElement, TerminalLayouts, next_frame, terminal_layout_scope_of,
};
use kangentic_ui_utils_text::terminal::terminal_mount_registry::MountedTerminals;
use kangentic_ui_utils_text::terminal::terminal_typing::TerminalTyping;
use kangentic_ui_utils_text::terminal::terminal_webgl::{
    AttachWebglOptions, CreateWebglAddon, WebglAddon, WebglAttachments,
};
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

/// A queue, and what it has built by name.
struct Builds {
    timers: Rc<FakeTimers>,
    typing: Rc<TerminalTyping>,
    queue: Rc<TerminalInitQueue>,
    log: Log,
}

impl Builds {
    fn new() -> Self {
        let timers = FakeTimers::new();
        let typing = Rc::new(TerminalTyping::default());
        let queue = queue_of(&timers, &typing);
        Self {
            timers,
            typing,
            queue,
            log: Log::default(),
        }
    }

    fn note(&self, name: &str) -> impl FnOnce() + 'static {
        let (log, name) = (self.log.clone(), name.to_owned());
        move || log.add(name)
    }

    fn after_frame(&self) -> Vec<String> {
        self.timers.draw_frame();
        self.log.take()
    }
}

#[test]
fn the_panels_next_terminal_is_built_after_the_one_the_user_opened() {
    let builds = Builds::new();
    // The panel asks first, as it does when a window takes the terminal it showed.
    let _panel = builds.queue.enqueue_behind(builds.note("panel"));
    let shows = builds.queue.arriving();
    let _window = builds.queue.enqueue(builds.note("window"));
    assert_eq!(builds.after_frame(), ["window"]);
    // The window's is built, and waits for what its program printed.
    builds.timers.advance(50.0);
    assert!(builds.after_frame().is_empty());
    drop(shows);
    // This frame shows the window's terminal, and the next one has time for the other.
    assert!(builds.after_frame().is_empty());
    assert_eq!(builds.after_frame(), ["panel"]);
}

#[test]
fn the_panels_next_terminal_waits_for_one_that_is_not_asked_for_yet() {
    let builds = Builds::new();
    let _panel = builds.queue.enqueue_behind(builds.note("panel"));
    let _shows = builds.queue.arriving();
    assert!(builds.after_frame().is_empty());
    let _window = builds.queue.enqueue(builds.note("window"));
    assert_eq!(builds.after_frame(), ["window"]);
}

#[test]
fn a_terminal_that_steps_back_is_built_at_once_when_no_other_one_comes() {
    let builds = Builds::new();
    let _panel = builds.queue.enqueue_behind(builds.note("panel"));
    assert_eq!(builds.after_frame(), ["panel"]);
}

#[test]
fn terminals_that_step_back_keep_their_order_and_one_taken_back_is_not_built() {
    let builds = Builds::new();
    let _shows = builds.queue.arriving();
    let gone = builds.queue.enqueue_behind(builds.note("gone"));
    let _first = builds.queue.enqueue_behind(builds.note("first"));
    let _second = builds.queue.enqueue_behind(builds.note("second"));
    assert!(builds.after_frame().is_empty());
    drop(gone);
    builds.timers.advance(250.0);
    assert_eq!(builds.after_frame(), ["first"]);
    assert_eq!(builds.after_frame(), ["second"]);
    assert_eq!(builds.queue.pending_count(), 0);
}

#[test]
fn a_terminal_that_never_shows_holds_the_panels_for_a_quarter_of_a_second() {
    let builds = Builds::new();
    let _shows = builds.queue.arriving();
    let _panel = builds.queue.enqueue_behind(builds.note("panel"));
    assert!(builds.after_frame().is_empty());
    builds.timers.advance(249.0);
    assert!(builds.after_frame().is_empty());
    builds.timers.advance(1.0);
    assert_eq!(builds.after_frame(), ["panel"]);
}

#[test]
fn the_wait_of_the_panel_does_not_lengthen_the_wait_for_a_key() {
    let builds = Builds::new();
    let _shows = builds.queue.arriving();
    let _panel = builds.queue.enqueue_behind(builds.note("panel"));
    assert!(builds.after_frame().is_empty());
    let key = serde_json::from_value(json!({ "key": "a" })).unwrap();
    builds
        .typing
        .note_terminal_keydown(&key, builds.timers.now());
    let _window = builds.queue.enqueue(builds.note("window"));
    assert!(builds.after_frame().is_empty());
    builds.timers.advance(40.0);
    assert_eq!(builds.after_frame(), ["window"]);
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
