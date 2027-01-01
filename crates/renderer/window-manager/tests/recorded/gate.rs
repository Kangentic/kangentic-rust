use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::page::{Microtasks, TimerId, Timers};
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_window_manager::terminal::browser::{BrowserWindow, PageElement};
use kangentic_ui_window_manager::terminal::manager_resize_gate::{
    GateEvent, GatePage, GatePointer, ManagerResizeGate, ManagerResizeGesture,
};
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use serde_json::{Value, json};

use super::cases;

type Listeners = Rc<RefCell<Vec<(u32, GateEvent, Rc<dyn Fn(Option<GatePointer>)>)>>>;

type Timer = (TimerId, f64, Box<dyn FnOnce()>);

/// A window whose clock moves only when a test says so.
#[derive(Default)]
pub struct FakeWindow {
    now: Cell<f64>,
    last_id: Cell<u32>,
    timers: RefCell<Vec<Timer>>,
    microtasks: RefCell<Vec<Box<dyn FnOnce()>>>,
    listeners: Listeners,
    log: RefCell<Vec<Value>>,
}

impl FakeWindow {
    fn next_id(&self) -> u32 {
        self.last_id.set(self.last_id.get() + 1);
        self.last_id.get()
    }

    pub fn send(&self, name: &str, pointer: Option<GatePointer>) {
        let listeners = self.listeners.borrow().clone();
        for (_, event, run) in listeners {
            if event.name() == name {
                run(pointer);
            }
        }
    }

    pub fn wait(&self, milliseconds: f64) {
        let end = self.now.get() + milliseconds;
        loop {
            let due = {
                let mut timers = self.timers.borrow_mut();
                timers.sort_by(|left, right| left.1.total_cmp(&right.1));
                let is_due = timers.first().is_some_and(|(_, at, _)| *at <= end);
                is_due.then(|| timers.remove(0))
            };
            let Some((_, at, run)) = due else {
                break;
            };
            self.now.set(at);
            run();
        }
        self.now.set(end);
    }

    pub fn run_microtasks(&self) {
        while !self.microtasks.borrow().is_empty() {
            for run in self.microtasks.take() {
                run();
            }
        }
    }

    fn hears(&self) -> BTreeSet<&'static str> {
        self.listeners
            .borrow()
            .iter()
            .map(|(_, event, _)| event.name())
            .collect()
    }

    fn note(&self, what: Value) {
        self.log.borrow_mut().push(what);
    }
}

impl GatePage for FakeWindow {
    fn listen(&self, event: GateEvent, run: Box<dyn Fn(Option<GatePointer>)>) -> Subscription {
        let id = self.next_id();
        self.listeners.borrow_mut().push((id, event, run.into()));
        let listeners = Rc::clone(&self.listeners);
        Subscription::new(move || listeners.borrow_mut().retain(|(other, ..)| *other != id))
    }

    fn resize_terminals(&self) {
        self.note(json!("resize terminals"));
    }
}

impl Timers for FakeWindow {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let id = self.next_id();
        self.timers
            .borrow_mut()
            .push((id, self.now.get() + delay_ms, run));
        id
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.timers.borrow_mut().retain(|(id, ..)| *id != timer);
    }
}

impl Microtasks for FakeWindow {
    fn queue_microtask(&self, run: Box<dyn FnOnce()>) {
        self.microtasks.borrow_mut().push(run);
    }
}

impl Clock for FakeWindow {
    /// The trace asks for the time of each event, which is where the event stands in the log.
    fn now(&self) -> i64 {
        self.note(Value::Null);
        0
    }
}

pub fn gate_of(window: &Rc<FakeWindow>, trace: &Rc<TerminalTrace>) -> ManagerResizeGate {
    ManagerResizeGate::new(
        Rc::clone(window) as _,
        Rc::clone(window) as _,
        Rc::clone(window) as _,
        Rc::clone(trace),
    )
}

/// What the app has for the terminals, on a page with no element.
pub fn resizes_of(
    window: &Rc<FakeWindow>,
) -> (WindowTerminalResizes, Rc<TerminalLayouts<PageElement>>) {
    let trace = Rc::new(TerminalTrace::new(false, Rc::clone(window) as _));
    let resizes = WindowTerminalResizes::new(
        gate_of(window, &trace),
        Rc::clone(window) as _,
        Rc::clone(window) as _,
    );
    let frames = Rc::new(BrowserWindow);
    let layouts = TerminalLayouts::new(Rc::clone(window) as _, frames, trace, Box::new(|| false));
    (resizes, layouts)
}

pub fn pointer(fields: &Value) -> Option<GatePointer> {
    fields.is_object().then(|| {
        let field = |name: &str| fields[name].as_i64().expect("a number");
        GatePointer {
            id: field("pointerId").try_into().expect("a pointer"),
            buttons: field("buttons").try_into().expect("buttons"),
            button: field("button").try_into().expect("a button"),
        }
    })
}

type Gestures = Rc<RefCell<HashMap<String, ManagerResizeGesture>>>;

fn end(gestures: &Gestures, name: &str) {
    let gesture = gestures.borrow().get(name).cloned();
    gesture.expect("a gesture that began").end();
}

#[test]
fn what_the_gate_does() {
    for case in cases("manager-resize-gate") {
        let window = Rc::new(FakeWindow::default());
        let trace = Rc::new(TerminalTrace::new(true, Rc::clone(&window) as _));
        let mut gate = Some(gate_of(&window, &trace));
        let gestures = Gestures::default();
        let mut traced = 0;
        let mut was_in_progress = false;
        let left: Vec<Value> = case
            .argument::<Vec<Vec<Value>>>(0)
            .into_iter()
            .map(|step| {
                let text = |index: usize| step[index].as_str().expect("a text").to_owned();
                match step[0].as_str().expect("a step starts with its name") {
                    "begin" => {
                        let name = text(1);
                        let ends_itself = step.get(4).is_some_and(|ends| ends == true);
                        let on_abandoned = {
                            let (window, gestures, name) =
                                (Rc::clone(&window), Rc::clone(&gestures), name.clone());
                            move || {
                                window.note(json!(format!("finish {name}")));
                                if ends_itself {
                                    end(&gestures, &name);
                                }
                            }
                        };
                        let owner: &'static str = text(2).leak();
                        let pointer_id = step[3]
                            .as_i64()
                            .expect("a pointer")
                            .try_into()
                            .expect("a pointer");
                        let gesture =
                            gate.as_ref()
                                .expect("a gate")
                                .begin(owner, pointer_id, on_abandoned);
                        gestures.borrow_mut().insert(name, gesture);
                    }
                    "end" => end(&gestures, &text(1)),
                    "defer" => {
                        let (window, name) = (Rc::clone(&window), text(1));
                        gate.as_ref()
                            .expect("a gate")
                            .defer_until_ends(move || window.note(json!(format!("run {name}"))));
                    }
                    "send" => window.send(&text(1), step.get(2).and_then(pointer)),
                    "wait" => window.wait(step[1].as_f64().expect("a time")),
                    "release" => {
                        let id = step[2]
                            .as_i64()
                            .expect("a pointer")
                            .try_into()
                            .expect("a pointer");
                        window.send(
                            "pointerup",
                            Some(GatePointer {
                                id,
                                buttons: 0,
                                button: 0,
                            }),
                        );
                        end(&gestures, &text(1));
                    }
                    "dispose" => gate = None,
                    other => panic!("no step {other}"),
                }
                window.run_microtasks();
                let mut events = trace.read().into_iter().skip(traced);
                let log: Vec<Value> = window
                    .log
                    .take()
                    .into_iter()
                    .map(|entry| match entry {
                        Value::Null => {
                            traced += 1;
                            let event = events.next().expect("an event for each time it asked");
                            json!([event.event, event.detail])
                        }
                        entry => entry,
                    })
                    .collect();
                // A gate that is gone says nothing more, where the original's kept what it said last.
                was_in_progress = gate
                    .as_ref()
                    .map_or(was_in_progress, ManagerResizeGate::is_in_progress);
                json!({ "log": log, "isInProgress": was_in_progress, "hears": window.hears() })
            })
            .collect();
        case.assert_returns(&left);
    }
}

#[test]
fn an_owner_that_keeps_its_drag_keeps_nothing_alive() {
    let window = Rc::new(FakeWindow::default());
    let trace = Rc::new(TerminalTrace::new(false, Rc::clone(&window) as _));
    let gate = gate_of(&window, &trace);
    let kept = Rc::new(());
    let gesture = gate.begin("panel", 1, {
        let kept = Rc::clone(&kept);
        move || drop(kept)
    });
    gesture.end();
    assert_eq!(Rc::strong_count(&kept), 1);
}

#[test]
fn asking_the_terminals_to_resize() {
    for case in cases("resize-coalescer") {
        let window = Rc::new(FakeWindow::default());
        let (resizes, _) = resizes_of(&window);
        let mut open = Vec::new();
        let left: Vec<usize> = case
            .argument::<Vec<String>>(0)
            .iter()
            .map(|step| {
                match step.as_str() {
                    "schedule" => resizes.schedule(),
                    "begin" => open.push(resizes.gate().begin("test", 1, || ())),
                    "end" => open.remove(0).end(),
                    "wait" => window.run_microtasks(),
                    other => panic!("no step {other}"),
                }
                window.log.take().len()
            })
            .collect();
        case.assert_returns(&left);
    }
}
