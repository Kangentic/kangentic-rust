//! The state a window shares. Each case is a list of steps, and what can be seen after every one.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use futures_util::{FutureExt, future::Shared};
use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{ActivityReason, GitBranchChoice};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::board::activity_reason_start::*;
use kangentic_ui_utils_board::browser::browser_navigation_registry::*;
use kangentic_ui_utils_board::chunk_loader::ChunkLoader;
use kangentic_ui_utils_board::git_branches::*;
use kangentic_ui_utils_board::input::overlay_gate::*;
use kangentic_ui_utils_board::terminal::focused_terminals::*;
use kangentic_ui_utils_board::terminal::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_utils_board::terminal::terminal_capture_registry::*;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use serde_json::{Value, json};

use crate::check;
use crate::fake_page::FakePage;
use crate::fakes::{Background, FakeClock, Requests, failure};

type Step = Vec<Value>;

fn text(step: &Step, index: usize) -> Option<&str> {
    step.get(index)?.as_str()
}

fn number(step: &Step, index: usize) -> Option<i64> {
    step.get(index)?.as_i64()
}

#[test]
fn overlay_gate() {
    check("overlay-gate", |case| {
        let gate = OverlayGate::default();
        let calls = Rc::new(Cell::new(0));
        let counter = Rc::clone(&calls);
        let _listener = gate.subscribe(Rc::new(move || counter.set(counter.get() + 1)));
        let mut entries: BTreeMap<String, OverlayEntry> = BTreeMap::new();
        let steps: Vec<Step> = case.argument(0);
        let seen = steps.iter().map(|step| {
            let name = text(step, 1).unwrap();
            if text(step, 0) == Some("new") {
                entries.remove(name);
                entries.insert(name.to_owned(), gate.create_overlay_entry());
            } else if let Some(entry) = entries.get(name) {
                match text(step, 0).unwrap() {
                    "open" => entry.open(),
                    "close" => entry.close(),
                    _ => entry.deactivate(),
                }
            }
            let on_top: Vec<&String> = entries
                .iter()
                .filter(|(_, entry)| entry.is_top())
                .map(|(name, _)| name)
                .collect();
            json!([gate.is_any_overlay_open(), on_top, calls.get()])
        });
        seen.collect::<Vec<_>>()
    });
}

/// Listeners by name, and which of them were called. What a listener does, it does to another one.
#[derive(Default)]
struct GateListeners {
    gate: OverlayGate,
    slots: RefCell<HashMap<String, Registration>>,
    called: RefCell<Vec<String>>,
}

impl GateListeners {
    fn listen(this: &Rc<Self>, name: &str, does: Option<&str>, other: Option<&str>) {
        let (all, own) = (Rc::downgrade(this), name.to_owned());
        let (does, other) = (does.map(str::to_owned), other.map(str::to_owned));
        let listener = Rc::new(move || {
            let all = all.upgrade().unwrap();
            all.called.borrow_mut().push(own.clone());
            let Some(other) = &other else { return };
            let has_other = all.slots.borrow().contains_key(other);
            if does.as_deref() == Some("leave") {
                let left = all.slots.borrow_mut().remove(other);
                drop(left);
            } else if !has_other {
                Self::listen(&all, other, None, None);
            }
        });
        let registration = this.gate.subscribe(listener);
        this.slots
            .borrow_mut()
            .insert(name.to_owned(), registration);
    }
}

#[test]
fn overlay_listeners_that_come_and_go() {
    check("overlay-listeners", |case| {
        let listeners = Rc::new(GateListeners::default());
        let entry = listeners.gate.create_overlay_entry();
        let steps: Vec<Step> = case.argument(0);
        let seen = steps.iter().map(|step| {
            match text(step, 0).unwrap() {
                "open" => entry.open(),
                "close" => entry.close(),
                _ => {
                    let name = text(step, 1).unwrap();
                    GateListeners::listen(&listeners, name, text(step, 2), text(step, 3));
                }
            }
            listeners.called.take()
        });
        seen.collect::<Vec<_>>()
    });
}

#[derive(Default)]
struct Pane {
    is_active: Cell<bool>,
    contents: Cell<Option<i64>>,
}

impl BrowserNavigationTarget for Pane {
    fn is_active(&self) -> bool {
        self.is_active.get()
    }
    fn web_contents_id(&self) -> Option<i64> {
        self.contents.get()
    }
    fn can_go_back(&self) -> bool {
        true
    }
    fn can_go_forward(&self) -> bool {
        true
    }
    fn go_back(&self) {}
    fn go_forward(&self) {}
}

#[test]
fn browser_navigation() {
    check("browser-navigation", |case| {
        let targets = BrowserNavigationTargets::default();
        let mut panes: HashMap<String, (Rc<Pane>, Registration)> = HashMap::new();
        let steps: Vec<Step> = case.argument(0);
        let seen = steps.iter().map(|step| {
            let name = text(step, 1).unwrap();
            match text(step, 0).unwrap() {
                "add" => {
                    panes.remove(name);
                    let pane = Rc::new(Pane::default());
                    let registration = targets.register(Rc::<Pane>::clone(&pane));
                    panes.insert(name.to_owned(), (pane, registration));
                }
                "release" => drop(panes.remove(name)),
                action => {
                    if let Some((pane, _)) = panes.get(name) {
                        if action == "active" {
                            pane.is_active.set(step[2].as_bool().unwrap());
                        } else {
                            pane.contents.set(number(step, 2));
                        }
                    }
                }
            }
            let found = [
                targets.resolve(),
                targets.resolve_for_guest(1),
                targets.resolve_for_guest(2),
                targets.resolve_for_guest(3),
            ];
            found.map(|target| {
                let target = Rc::as_ptr(&target?).cast::<()>();
                let mut names = panes.iter();
                let found = names.find(|(_, (pane, _))| Rc::as_ptr(pane).cast::<()>() == target);
                found.map(|(name, _)| name.clone())
            })
        });
        seen.collect::<Vec<_>>()
    });
}

#[test]
fn terminal_anchors() {
    check("terminal-anchors", |case| {
        let page = FakePage::new(case.argument(0));
        let anchors = TerminalAnchors::default();
        let mut slots: HashMap<i64, Registration> = HashMap::new();
        let steps: Vec<Step> = case.argument(1);
        let seen = steps.iter().map(|step| {
            let slot = number(step, 1).unwrap();
            slots.remove(&slot);
            if text(step, 0) == Some("add") {
                slots.insert(
                    slot,
                    anchors.register(text(step, 2), page.find(text(step, 3))),
                );
            }
            [Some("one"), Some("two"), Some(""), None]
                .map(|session| anchors.resolve(session).map(|element| element.id()))
        });
        seen.collect::<Vec<_>>()
    });
}

#[test]
fn activity_reasons() {
    let reason = |value: &Value| -> Option<ActivityReason> {
        serde_json::from_value(value.clone()).unwrap()
    };
    check("reason-signature", |case| {
        reason_signature(case.argument::<Option<ActivityReason>>(0).as_ref())
    });
    check("reason-starts", |case| {
        let starts = ReasonStarts::default();
        let steps: Vec<Step> = case.argument(0);
        let seen = steps.iter().map(|step| match text(step, 0).unwrap() {
            "note" => starts.note_reason_start(
                text(step, 1).unwrap(),
                reason(&step[2]).as_ref(),
                number(step, 3).unwrap(),
            ),
            "peek" => starts.peek_reason_start(text(step, 1).unwrap(), reason(&step[2]).as_ref()),
            "forget" => {
                starts.forget_reason_starts(
                    step[1].as_array().unwrap().iter().filter_map(Value::as_str),
                );
                None
            }
            _ => {
                starts.reset();
                None
            }
        });
        seen.collect::<Vec<_>>()
    });
    check("reason-waits", |case| {
        SettledReasonStarts::waits(&case.argument::<Vec<i64>>(0), case.argument(1))
    });
}

#[test]
fn a_settled_start_stays_settled() {
    let mut settled = SettledReasonStarts::default();
    assert!(!settled.has(5));
    assert!(settled.settle(5));
    assert!(!settled.settle(5) && settled.has(5));
}

fn no_trace() -> Rc<TerminalTrace> {
    Rc::new(TerminalTrace::new(false, Rc::new(FakeClock::default())))
}

/// Listeners by number, and which of them were called.
struct ViewListeners {
    terminals: FocusedTerminals,
    slots: RefCell<HashMap<i64, Registration>>,
    called: RefCell<Vec<i64>>,
}

impl ViewListeners {
    /// The listener takes `leaves` off while it runs, and brings `joins` when that is not there.
    fn listen(this: &Rc<Self>, slot: i64, session: &str, leaves: Option<i64>, joins: Option<i64>) {
        let (all, own_session) = (Rc::downgrade(this), session.to_owned());
        let listener = Rc::new(move || {
            let all = all.upgrade().unwrap();
            all.called.borrow_mut().push(slot);
            drop(leaves.and_then(|leaves| all.slots.borrow_mut().remove(&leaves)));
            let joins = joins.filter(|joins| !all.slots.borrow().contains_key(joins));
            if let Some(joins) = joins {
                Self::listen(&all, joins, &own_session, None, None);
            }
        });
        let registration = this.terminals.on_terminal_refocus(session, listener);
        this.slots.borrow_mut().insert(slot, registration);
    }
}

#[test]
fn terminals_in_view() {
    check("terminals-in-view", |case| {
        let listeners = Rc::new(ViewListeners {
            terminals: FocusedTerminals::new(no_trace()),
            slots: RefCell::default(),
            called: RefCell::default(),
        });
        let steps: Vec<Step> = case.argument(0);
        let seen = steps.iter().map(|step| {
            if text(step, 0) == Some("sync") {
                let focused: IndexSet<String> = serde_json::from_value(step[1].clone()).unwrap();
                listeners.terminals.sync(&focused);
            } else {
                let slot = number(step, 1).unwrap();
                drop(listeners.slots.borrow_mut().remove(&slot));
                if text(step, 0) == Some("listen") {
                    let session = text(step, 2).unwrap();
                    ViewListeners::listen(
                        &listeners,
                        slot,
                        session,
                        number(step, 3),
                        number(step, 4),
                    );
                }
            }
            let in_view =
                ["a", "b", "c"].map(|session| listeners.terminals.is_terminal_focused(session));
            json!([listeners.called.take(), in_view])
        });
        seen.collect::<Vec<_>>()
    });
    check("compute-refocused", |case| {
        compute_refocused(&case.argument(0), &case.argument(1))
    });
}

#[test]
fn terminal_text() {
    struct Lines {
        columns: usize,
        rows: usize,
        viewport_row: usize,
        lines: Vec<Option<String>>,
    }
    impl ReadableTerminal for Lines {
        fn columns(&self) -> usize {
            self.columns
        }
        fn rows(&self) -> usize {
            self.rows
        }
        fn buffer(&self) -> Option<TerminalBuffer> {
            Some(TerminalBuffer {
                length: self.lines.len(),
                viewport_row: self.viewport_row,
                is_alternate: false,
                cursor_row: 0,
                cursor_column: 0,
                scroll_top: None,
                scroll_bottom: None,
            })
        }
        fn line(&self, row: usize, columns: usize) -> Option<TerminalLine> {
            Some(TerminalLine {
                text: self
                    .lines
                    .get(row)?
                    .as_ref()?
                    .chars()
                    .take(columns)
                    .collect(),
                is_wrapped: false,
            })
        }
    }
    check("read-viewport-lines", |case| {
        let terminal: Value = case.argument(0);
        let size = |key: &str| usize::try_from(terminal[key].as_u64().unwrap()).unwrap();
        read_viewport_lines(&Lines {
            columns: size("cols"),
            rows: size("rows"),
            viewport_row: size("viewportY"),
            lines: serde_json::from_value(terminal["lines"].clone()).unwrap(),
        })
    });
    check("terminal-captures", |case| {
        let captures = TerminalCaptures::default();
        let readers: Vec<TerminalCaptureReader> = (1..=3)
            .map(|id| -> TerminalCaptureReader {
                Rc::new(move || {
                    (id != 3).then(|| TerminalScrollbackCapture {
                        visible_lines: vec![id.to_string()],
                        at_bottom: true,
                    })
                })
            })
            .collect();
        let steps: Vec<Step> = case.argument(0);
        let seen = steps.iter().map(|step| {
            let session = text(step, 1).unwrap();
            let reader = number(step, 2).map(|id| &readers[usize::try_from(id - 1).unwrap()]);
            if text(step, 0) == Some("add") {
                captures.register(session, Rc::clone(reader.unwrap()));
            } else {
                captures.unregister(session, reader);
            }
            [Some("a"), Some("b"), Some(""), None]
                .map(|session| Some(captures.capture(session)?.visible_lines.remove(0)))
        });
        seen.collect::<Vec<_>>()
    });
}

/// What a load has come to: nothing yet, a value or an error.
fn state<Loaded: Clone, Error: Clone>(
    load: &Shared<LocalBoxFuture<'static, Result<Loaded, Error>>>,
    show: impl Fn(Loaded) -> Value,
    message: impl Fn(Error) -> String,
) -> Value {
    match load.clone().now_or_never() {
        None => Value::Null,
        Some(Ok(value)) => json!({ "ok": show(value) }),
        Some(Err(error)) => json!({ "error": message(error) }),
    }
}

#[test]
fn chunk_loads() {
    check("chunk-loads", |case| {
        let requests: Rc<Requests<Result<String, String>>> = Rc::default();
        let background = Rc::new(Background::default());
        let asked = Rc::clone(&requests);
        let loader = ChunkLoader::new(move || asked.ask(), Rc::<Background>::clone(&background));
        let mut loads = Vec::new();
        let steps: Vec<Step> = case.argument(0);
        let mut seen = Vec::new();
        for step in &steps {
            let value = || text(step, 1).unwrap().to_owned();
            match text(step, 0).unwrap() {
                "start" => loader.start(),
                "load" => loads.push(loader.load()),
                action => {
                    requests.answer(
                        0,
                        if action == "land" {
                            Ok(value())
                        } else {
                            Err(value())
                        },
                    );
                    requests.forget_first();
                }
            }
            background.run();
            let states: Vec<Value> = loads
                .iter()
                .map(|load| state(load, Value::from, |message| message))
                .collect();
            seen.push(json!([requests.count(), loader.peek(), states]));
        }
        seen
    });
}

#[derive(Default)]
struct Repositories {
    project_id: RefCell<Option<String>>,
    asked: RefCell<Vec<Option<String>>>,
    requests: Requests<BranchesAnswer>,
}

impl BranchSource for Repositories {
    fn current_project_id(&self) -> Option<String> {
        self.project_id.borrow().clone()
    }
    fn list_branches(&self, project_id: Option<&str>) -> LocalBoxFuture<'static, BranchesAnswer> {
        self.asked.borrow_mut().push(project_id.map(str::to_owned));
        self.requests.ask()
    }
}

#[test]
fn git_branches() {
    check("git-branches", |case| {
        let source = Rc::new(Repositories::default());
        let clock = Rc::new(FakeClock::default());
        clock.0.set(1_000_000);
        let background = Rc::new(Background::default());
        let branches = GitBranches::new(
            Rc::<Repositories>::clone(&source),
            Rc::<FakeClock>::clone(&clock),
            Rc::<Background>::clone(&background),
        );
        let mut loads = Vec::new();
        let steps: Vec<Step> = case.argument(0);
        let mut seen = Vec::new();
        for step in &steps {
            let request = || usize::try_from(number(step, 1).unwrap()).unwrap();
            let name = || text(step, 2).unwrap().to_owned();
            match text(step, 0).unwrap() {
                "project" => *source.project_id.borrow_mut() = text(step, 1).map(str::to_owned),
                "fetch" => loads.push(branches.fetch(text(step, 1))),
                "advance" => clock.0.set(clock.0.get() + number(step, 1).unwrap()),
                "invalidate" => branches.invalidate(),
                "land" => {
                    let branch = GitBranchChoice {
                        name: name(),
                        local: true,
                    };
                    source.requests.answer(request(), Ok(vec![branch]));
                }
                _ => source.requests.answer(request(), Err(failure(&name()))),
            }
            background.run();
            let states: Vec<Value> = loads
                .iter()
                .map(|load| state(load, |value| json!(value), |error| error.message))
                .collect();
            seen.push(json!([*source.asked.borrow(), states]));
        }
        seen
    });
}

#[test]
fn keeps_the_order_sessions_came_into_view() {
    let order: IndexMap<&str, ()> = [("b", ()), ("a", ())].into_iter().collect();
    let next: IndexSet<String> = order.keys().map(|id| (*id).to_owned()).collect();
    assert_eq!(compute_refocused(&IndexSet::new(), &next), ["b", "a"]);
}
