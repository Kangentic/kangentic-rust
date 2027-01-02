//! The bottom panel's height, when a pane's terminal is built, and the pixels of the screen.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{ConfigPatch, Session};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::input::panel_drag::PanelDrag;
use kangentic_ui_hooks::terminal::page_element::SizedElement;
use kangentic_ui_hooks::terminal::use_deferred_terminal_init::{
    DeferredTerminalInit, TerminalInitCallbacks, use_deferred_terminal_init,
};
use kangentic_ui_hooks::terminal::use_terminal_resize::{
    TerminalPanel, TerminalPanelGiven, TerminalPanelPage, TerminalPanelWindow, TerminalResize,
    resolve_content_action, use_terminal_resize,
};
use kangentic_ui_hooks::use_device_pixel_ratio::{
    DevicePixelRatio, PixelRatioPage, use_device_pixel_ratio,
};
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::drag::Point;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::{Store, Subscription, rows};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::terminal::terminal_init_queue::TerminalInitQueue;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::check;
use crate::drawing::draw_twice;
use crate::play::{FakeWindow, maybe_text, play, read};

type Watcher = (u32, Rc<dyn Fn(f64)>);
type Watchers = Rc<RefCell<Vec<Watcher>>>;
type Waits = Rc<RefCell<Vec<Box<dyn FnOnce()>>>>;

/// An element with a size. A clone is the same one.
#[derive(Clone)]
struct Sized {
    window: Rc<FakeWindow>,
    size: Rc<Cell<(f64, f64)>>,
    watchers: Watchers,
    next_id: Rc<Cell<u32>>,
    /// Whether its height moves, and who waits for the end of it.
    is_moving: Rc<Cell<bool>>,
    waits: Waits,
}

impl Sized {
    fn new(window: &Rc<FakeWindow>, width: f64, height: f64) -> Self {
        Self {
            window: Rc::clone(window),
            size: Rc::new(Cell::new((width, height))),
            watchers: Rc::default(),
            next_id: Rc::default(),
            is_moving: Rc::default(),
            waits: Rc::default(),
        }
    }

    fn resize(&self, width: f64, height: f64) {
        self.size.set((width, height));
        let watchers = self.watchers.borrow().clone();
        watchers.into_iter().for_each(|(_, run)| run(height));
    }
}

impl PartialEq for Sized {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.size, &other.size)
    }
}

impl SizedElement for Sized {
    fn has_room(&self) -> bool {
        let (width, height) = self.size.get();
        width > 0.0 && height > 0.0
    }
    fn height(&self) -> f64 {
        self.size.get().1
    }
    fn on_resize(&self, run: Box<dyn Fn(f64)>) -> Subscription {
        self.window.note(json!(["watches"]));
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        self.watchers.borrow_mut().push((id, run.into()));
        let this = self.clone();
        Subscription::new(move || {
            this.window.note(json!(["watches no more"]));
            this.watchers.borrow_mut().retain(|(known, _)| *known != id);
        })
    }
    fn after_height_transition(&self, run: Box<dyn FnOnce()>) -> bool {
        if self.is_moving.get() {
            self.waits.borrow_mut().push(run);
        }
        self.is_moving.get()
    }
}

// ---- The panel ----

#[derive(Clone, Deserialize)]
struct PanelProps {
    height: f64,
    collapsed: bool,
    force: bool,
    key: Option<String>,
}

#[derive(Deserialize)]
struct PanelStart {
    #[serde(flatten)]
    props: PanelProps,
    loaded: bool,
    column: Option<f64>,
    container: bool,
    sessions: Vec<Session>,
    project: Option<String>,
}

struct PanelHost {
    window: Rc<FakeWindow>,
    claim: RefCell<Option<String>>,
}

impl Spawn for PanelHost {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }
}

impl HooksWindow for PanelHost {
    fn current_project_id(&self) -> Option<String> {
        self.window.current_project_id()
    }
    fn add_toast(&self, toast: NewToast) {
        self.window.add_toast(toast);
    }
    fn open_task(&self, project_id: &str, task_id: &str) {
        self.window.open_task(project_id, task_id);
    }
    fn local_time(&self) -> LocalTime {
        self.window.local_time()
    }
}

impl TerminalPanelWindow for PanelHost {
    fn save_config(&self, patch: &ConfigPatch) {
        drop(self.window.call::<Value>("config.set", &[json!(patch)]));
    }
    fn claim_arrival_focus(&self, session_id: Option<&str>) {
        self.claim.replace(session_id.map(str::to_owned));
    }
    fn run_panel_layout_change(&self, change: Box<dyn FnOnce()>) {
        self.window.note(json!(["looks for", true]));
        change();
    }
    fn refit_terminals(&self) {
        self.window
            .note(json!(["page hears", "terminal-panel-resize"]));
    }
}

/// The layout around the panel, which draws when the panel asks for it.
struct Layout {
    window: Rc<FakeWindow>,
    host: Rc<PanelHost>,
    config: Store<ConfigState>,
    sessions: Store<SessionState>,
    props: RefCell<PanelProps>,
    column: Option<Sized>,
    container: Sized,
    has_container: bool,
    panel: RefCell<Option<TerminalResize<Sized>>>,
    shown: Cell<Option<TerminalPanel>>,
    drag: RefCell<Option<PanelDrag>>,
}

impl Layout {
    fn given(&self) -> TerminalPanelGiven<Sized> {
        let props = self.props.borrow().clone();
        TerminalPanelGiven {
            saved_height: props.height,
            saved_collapsed: props.collapsed,
            content_column: self.column.clone(),
            container: self.has_container.then(|| self.container.clone()),
            is_force_collapsed: props.force,
            switch_key: props.key,
        }
    }

    fn draw(&self) {
        let Some(panel) = self.panel.borrow().clone() else {
            return;
        };
        let given = self.given();
        let shown = panel.draw(&given);
        self.shown.set(Some(shown));
        panel.after_draw(&given, shown);
    }

    fn change(&self, change: &Value) {
        let mut props = self.props.borrow_mut();
        let change = change.as_object().unwrap();
        for (name, value) in change {
            match name.as_str() {
                "height" => props.height = read(value),
                "collapsed" => props.collapsed = read(value),
                "force" => props.force = read(value),
                "key" => props.key = maybe_text(value),
                other => unreachable!("no field {other}"),
            }
        }
    }

    fn panel(&self) -> TerminalResize<Sized> {
        self.panel.borrow().clone().unwrap()
    }

    fn act(&self, name: &str, values: &[Value]) {
        let number = || values[0].as_f64().unwrap();
        match name {
            "given" => {
                self.change(&values[0]);
                self.draw();
            }
            "loaded" => {
                self.change(&values[0]);
                self.config.set(|config| config.config_loaded = true);
                self.draw();
            }
            "sessions" => {
                let sessions: Vec<Session> = read(&values[0]);
                self.sessions
                    .set(|state| state.sessions = rows(sessions).into());
            }
            "toggle" => self.panel().toggle_collapse(),
            "press" => {
                let drag = self.panel().begin_resize(Point::new(0.0, number()));
                self.drag.replace(Some(drag));
            }
            "move" => {
                if let Some(drag) = &*self.drag.borrow() {
                    (drag.on_move)(Point::new(0.0, number()));
                }
            }
            "up" => {
                let drag = self.drag.take();
                if let Some(drag) = drag {
                    (drag.on_release)();
                }
            }
            "column" => self.column.as_ref().unwrap().resize(1.0, number()),
            "moves" => self.container.is_moving.set(values[0] == "height"),
            "settles" => {
                self.container.is_moving.set(false);
                let waits = self.container.waits.take();
                waits.into_iter().for_each(|run| run());
            }
            "unmount" => {
                if let Some(panel) = self.panel.take() {
                    panel.leave();
                }
            }
            "look" => {
                let claim = self.host.claim.borrow().clone();
                self.window
                    .note(json!(["panel", self.shown.get().unwrap(), claim]));
            }
            other => unreachable!("no step {other}"),
        }
    }
}

#[test]
fn the_panel_keeps_its_height_and_its_terminal() {
    check("terminal-panel", |case| {
        let (start, steps): (PanelStart, Vec<Vec<Value>>) = (case.argument(0), case.argument(1));
        let window = Rc::new(FakeWindow::default());
        window.project.replace(start.project);
        let host = Rc::new(PanelHost {
            window: Rc::clone(&window),
            claim: RefCell::default(),
        });
        let (sessions, config) = (
            Store::<SessionState>::default(),
            Store::<ConfigState>::default(),
        );
        sessions.set(|state| state.sessions = rows(start.sessions).into());
        config.set(|config| config.config_loaded = start.loaded);
        let page = TerminalPanelPage {
            window: Rc::clone(&host) as _,
            board: Store::default(),
            sessions: sessions.clone(),
            config: config.clone(),
            timers: Rc::clone(&window) as _,
            frames: Rc::clone(&window) as _,
        };
        let layout = Rc::new(Layout {
            host,
            config,
            sessions,
            props: RefCell::new(start.props),
            column: start.column.map(|height| Sized::new(&window, 1.0, height)),
            container: Sized::new(&window, 1.0, 1.0),
            has_container: start.container,
            panel: RefCell::default(),
            shown: Cell::default(),
            drag: RefCell::default(),
            window: Rc::clone(&window),
        });
        let draws = Rc::downgrade(&layout);
        let redraw = window.redraws(move || {
            if let Some(layout) = draws.upgrade() {
                layout.draw();
            }
        });
        let panel = TerminalResize::new(page, &layout.given(), redraw);
        layout.panel.replace(Some(panel));
        layout.draw();
        let looked = |step| [step, vec![json!("look")]];
        let steps: Vec<_> = steps.into_iter().flat_map(looked).collect();
        play(&window, &steps, |name, values| layout.act(name, values))
    });
}

#[test]
fn the_terminal_waits_for_a_height_that_moves() {
    check("content-reveal", |case| {
        resolve_content_action(case.argument(0), case.argument(1), case.argument(2))
    });
}

// ---- A pane's terminal ----

struct Pane {
    element: Sized,
    is_there: bool,
    made: String,
    callbacks: Option<String>,
    init: Option<DeferredTerminalInit<Sized, String>>,
    is_built: Rc<Cell<bool>>,
}

impl Pane {
    fn draw(&self, window: &Rc<FakeWindow>, name: &str) {
        let noted = |what: &'static str| {
            let callbacks = self.callbacks.clone()?;
            let (window, name) = (Rc::clone(window), name.to_owned());
            Some(Rc::new(move || window.note(json!([what, name, callbacks]))) as Rc<dyn Fn()>)
        };
        let callbacks = TerminalInitCallbacks {
            on_init: noted("built"),
            on_cleanup: noted("cleaned"),
            steps_back: false,
        };
        let (builds, name, made) = (Rc::clone(window), name.to_owned(), self.made.clone());
        let is_built = Rc::clone(&self.is_built);
        let build = Box::new(move || builds.note(json!(["builds", name, made, is_built.get()])));
        let element = self.is_there.then(|| self.element.clone());
        self.init
            .as_ref()
            .unwrap()
            .after_draw(element, self.made.clone(), build, callbacks);
    }
}

#[test]
fn a_pane_gets_its_terminal_on_a_frame_of_its_own() {
    check("deferred-terminal", |case| {
        let window = Rc::new(FakeWindow::default());
        let mut steps: Vec<Vec<Value>> = case.argument(0);
        steps.push(vec![json!("wait"), json!(200)]);
        let queue = TerminalInitQueue::new(
            Rc::clone(&window) as _,
            Rc::clone(&window) as _,
            Rc::default(),
            Box::new(|| false),
        );
        let panes: RefCell<HashMap<String, Pane>> = RefCell::default();
        play(&window, &steps, |name, values| {
            let pane_name: String = read(&values[0]);
            let size = || (values[1].as_f64().unwrap(), values[2].as_f64().unwrap());
            match name {
                "open" => {
                    let (width, height) = size();
                    let init = DeferredTerminalInit::new(Rc::clone(&queue));
                    let pane = Pane {
                        element: Sized::new(&window, width, height),
                        is_there: values.get(3).is_none_or(read),
                        made: "one".to_owned(),
                        callbacks: Some("first".to_owned()),
                        is_built: init.is_initialized(),
                        init: Some(init),
                    };
                    pane.draw(&window, &pane_name);
                    panes.borrow_mut().insert(pane_name, pane);
                }
                "size" => {
                    let (width, height) = size();
                    let element = panes.borrow()[&pane_name].element.clone();
                    element.resize(width, height);
                }
                "given" => {
                    let mut panes = panes.borrow_mut();
                    let pane = panes.get_mut(&pane_name).unwrap();
                    if let Some(made) = values[1].get("made") {
                        pane.made = read(made);
                    }
                    if let Some(callbacks) = values[1].get("callbacks") {
                        pane.callbacks = maybe_text(callbacks);
                    }
                    pane.draw(&window, &pane_name);
                }
                "close" => {
                    let init = panes.borrow_mut().get_mut(&pane_name).unwrap().init.take();
                    drop(init);
                }
                "look" => {
                    let is_built = panes.borrow()[&pane_name].is_built.get();
                    window.note(json!(["is built", pane_name, is_built]));
                }
                other => panic!("no step {other}"),
            }
        })
    });
}

#[test]
fn a_pane_that_steps_back_lets_the_one_the_user_opened_go_first() {
    let window = Rc::new(FakeWindow::default());
    let queue = TerminalInitQueue::new(
        Rc::clone(&window) as _,
        Rc::clone(&window) as _,
        Rc::default(),
        Box::new(|| false),
    );
    let draw = |name: &'static str, steps_back| {
        let init = DeferredTerminalInit::<Sized, String>::new(Rc::clone(&queue));
        let builds = Rc::clone(&window);
        init.after_draw(
            Some(Sized::new(&window, 80.0, 30.0)),
            "one".to_owned(),
            Box::new(move || builds.note(json!(["builds", name]))),
            TerminalInitCallbacks {
                steps_back,
                ..TerminalInitCallbacks::default()
            },
        );
        init
    };
    let _panel = draw("panel", true);
    let _opened = draw("opened", false);
    window.wait(200.0);
    let mut built = window.take_lines();
    built.retain(|line| line[0] == "builds");
    assert_eq!(
        built,
        [json!(["builds", "opened"]), json!(["builds", "panel"])]
    );
}

// ---- The screen's pixels ----

type Queries = Rc<RefCell<Vec<(u32, Rc<dyn Fn()>)>>>;

struct Screen {
    window: Rc<FakeWindow>,
    ratio: Rc<Cell<f64>>,
    answers: bool,
    queries: Queries,
    next_id: Cell<u32>,
}

impl PixelRatioPage for Screen {
    fn device_pixel_ratio(&self) -> f64 {
        self.ratio.get()
    }
    fn on_query_change(&self, query: &str, run: Box<dyn Fn()>) -> Option<Subscription> {
        if !self.answers {
            return None;
        }
        self.window.note(json!(["asks", "change", query]));
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        self.queries.borrow_mut().push((id, run.into()));
        let (window, queries, query) = (
            Rc::clone(&self.window),
            Rc::clone(&self.queries),
            query.to_owned(),
        );
        Some(Subscription::new(move || {
            window.note(json!(["asks no more", query]));
            queries.borrow_mut().retain(|(known, _)| *known != id);
        }))
    }
}

/// Who follows the pixels, by name.
struct Subscribers {
    window: Rc<FakeWindow>,
    ratio: DevicePixelRatio,
    all: RefCell<HashMap<String, Subscription>>,
}

impl Subscribers {
    /// When it hears of a change it takes `leaver` away, and then brings `joiner` in.
    fn enter(self: &Rc<Self>, name: String, leaver: Option<String>, joiner: Option<String>) {
        let (subscribers, own_name) = (Rc::downgrade(self), name.clone());
        let subscription = self.ratio.subscribe(Rc::new(move || {
            let subscribers = subscribers.upgrade().unwrap();
            let ratio = subscribers.ratio.get();
            subscribers.window.note(json!(["hears", own_name, ratio]));
            if let Some(leaver) = &leaver {
                subscribers.leave(leaver);
            }
            if let Some(joiner) = &joiner
                && !subscribers.all.borrow().contains_key(joiner)
            {
                subscribers.enter(joiner.clone(), None, None);
            }
        }));
        self.all.borrow_mut().insert(name, subscription);
    }

    fn leave(&self, name: &str) {
        let subscription = self.all.borrow_mut().remove(name);
        drop(subscription);
    }
}

#[test]
fn one_query_follows_the_pixels_for_everybody() {
    check("device-pixel-ratio", |case| {
        let window = Rc::new(FakeWindow::default());
        let (value, queries) = (Rc::new(Cell::new(case.argument(0))), Queries::default());
        let ratio = DevicePixelRatio::new(Box::new(Screen {
            window: Rc::clone(&window),
            ratio: Rc::clone(&value),
            answers: case.argument(1),
            queries: Rc::clone(&queries),
            next_id: Cell::new(0),
        }));
        let subscribers = Rc::new(Subscribers {
            window: Rc::clone(&window),
            ratio: ratio.clone(),
            all: RefCell::default(),
        });
        let steps: Vec<Vec<Value>> = case.argument(2);
        play(&window, &steps, |name, values| match name {
            "enter" => {
                let given = |place: usize| values.get(place).and_then(maybe_text);
                subscribers.enter(read(&values[0]), given(1), given(2));
            }
            "leave" => subscribers.leave(values[0].as_str().unwrap()),
            "ratio" => {
                value.set(read(&values[0]));
                let queries = queries.borrow().clone();
                queries.into_iter().for_each(|(_, run)| run());
            }
            "look" => window.note(json!(["is", ratio.get()])),
            other => panic!("no step {other}"),
        })
    });
}

#[test]
fn the_hooks_of_a_terminal_are_drawn() {
    let window = Rc::new(FakeWindow::default());
    let panel = TerminalPanelPage {
        window: Rc::new(PanelHost {
            window: Rc::clone(&window),
            claim: RefCell::default(),
        }),
        board: Store::default(),
        sessions: Store::default(),
        config: Store::default(),
        timers: Rc::clone(&window) as _,
        frames: Rc::clone(&window) as _,
    };
    let given = TerminalPanelGiven {
        saved_height: 250.0,
        saved_collapsed: false,
        content_column: None,
        container: None,
        is_force_collapsed: false,
        switch_key: None,
    };
    draw_twice(
        |dom| dom.with_root_context(panel),
        move || assert_eq!(use_terminal_resize(given.clone()).shown.height, 250.0),
    );

    let queue = TerminalInitQueue::new(
        Rc::clone(&window) as _,
        Rc::clone(&window) as _,
        Rc::default(),
        Box::new(|| false),
    );
    draw_twice(
        |dom| dom.with_root_context(queue),
        || {
            let is_built =
                use_deferred_terminal_init(None, (), || {}, TerminalInitCallbacks::default());
            assert!(!is_built.get());
        },
    );

    let ratio = DevicePixelRatio::new(Box::new(Screen {
        window,
        ratio: Rc::new(Cell::new(2.0)),
        answers: true,
        queries: Queries::default(),
        next_id: Cell::new(0),
    }));
    draw_twice(
        |dom| dom.with_root_context(ratio),
        || assert_eq!(use_device_pixel_ratio(), 2.0),
    );
}
