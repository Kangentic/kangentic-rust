//! Plays the recorded steps on the windows of `src/`. `fixtures/record/pop-out.ts` says what each step
//! and each part of a result means.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod drawn;
#[path = "../../../stores/board/tests/recorded/fake_window.rs"]
mod fake_window;
mod parts;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../stores/board/tests/recorded/play.rs"]
mod play;
#[path = "../../../stores/board/tests/recorded/rows.rs"]
mod rows;

use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};
use std::thread;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::*;
use kangentic_ui_kit::link::Core;
use kangentic_ui_pop_out::app::{PopOutApp, PopOutParts, use_pop_out_app_provider, window_closing};
use kangentic_ui_pop_out::detachable_surface_header::DetachableSurfaceHeader;
use kangentic_ui_pop_out::page::KeyPress;
use kangentic_ui_pop_out::pop_out_button::PopOutButton;
use kangentic_ui_pop_out::pop_out_changed::receive_pop_out_open_set;
use kangentic_ui_pop_out::pop_out_surface_root::{PopOutSurfaceRoot, PopOutWarmShell};
use kangentic_ui_pop_out::pop_out_window_controls::PopOutWindowControls;
use kangentic_ui_pop_out::read_descriptor::{
    is_pop_out_window, read_pop_out_descriptor, read_warm_pop_out_kind,
};
use kangentic_ui_pop_out::surface_registry::get_surface;
use kangentic_ui_pop_out::task_popped_out::{is_task_popped_out, use_task_popped_out};
use kangentic_ui_pop_out::use_pop_out::use_pop_out;
use kangentic_ui_pop_out::use_pop_out_prewarm::use_pop_out_prewarm;
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, show_store};
use kangentic_ui_stores_board::{Board, Sessions, Shared, Store};
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_window_api::window_start::WindowStart;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use self::parts::{
    COMMAND_SLOTS, CONFIG, FakeLink, IS_CONFIG_LOADED, OPEN_POP_OUTS, PROJECT_PATH, TASK_CHANGES,
    TASK_WINDOW, page, plain,
};
use crate::fake_window::FakeWindow;
use crate::play::{fill_board, fill_sessions, members, project, session_changes, started};
use crate::rows::grow;

const TERMINALS: [&str; 3] = ["s1", "s2", "shell-1"];

/// What a scenario shows, and its properties.
static MOUNTED: GlobalSignal<Option<(String, Value)>> = Signal::global(|| None);

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(grow(value.clone())).unwrap_or_else(|error| panic!("{value}: {error}"))
}

/// Shows what a `mount` step names. The small ones are around what the main window uses of these files.
#[component]
fn Stage(app: PopOutApp) -> Element {
    use_pop_out_app_provider(|| app);
    let Some((name, with)) = MOUNTED() else {
        return rsx! {};
    };
    let text = |key: &str| with[key].as_str().map(str::to_owned);
    let is = |key: &str| with[key] == true;
    let seed = with.get("seed").cloned();
    match name.as_str() {
        "surface" => {
            rsx! { PopOutSurfaceRoot { descriptor: read::<PopOutDescriptor>(&with["descriptor"]), seed } }
        }
        "warm" => rsx! { PopOutWarmShell { kind: read::<PopOutKind>(&with["kind"]) } },
        "button" => {
            let on_open = is("opens").then(|| Callback::new(|()| parts::say("onOpen", vec![])));
            rsx! {
                PopOutButton {
                    descriptor: read::<PopOutDescriptor>(&with["descriptor"]),
                    label: text("label"),
                    labeled: is("labeled"),
                    subtle: is("subtle"),
                    on_open,
                }
            }
        }
        "header" => {
            let descriptor: PopOutDescriptor = read(&with["descriptor"]);
            let actions = text("actions").map(|actions| rsx! { "{actions}" });
            match text("className") {
                Some(class) => rsx! {
                    DetachableSurfaceHeader {
                        descriptor,
                        class,
                        pop_out_labeled: is("popOutLabeled"),
                        actions,
                        "A title"
                    }
                },
                None => rsx! { DetachableSurfaceHeader { descriptor, actions, "A title" } },
            }
        }
        "window" => rsx! { Window { descriptor: read::<PopOutDescriptor>(&with["descriptor"]) } },
        "controls" => {
            let on_close = is("closes").then(|| Callback::new(|()| parts::say("onClose", vec![])));
            rsx! { PopOutWindowControls { on_close } }
        }
        "prewarm" => {
            rsx! { Prewarm { kind: read::<PopOutKind>(&with["kind"]), wanted: is("wanted") } }
        }
        "poppedOut" => {
            rsx! { PoppedOut { project_id: text("projectId"), task_id: text("taskId").unwrap() } }
        }
        _ => panic!("mount {name}"),
    }
}

#[component]
fn Window(descriptor: PopOutDescriptor) -> Element {
    let window = use_pop_out(&descriptor);
    let shown = if window.is_open { "open" } else { "closed" };
    rsx! {
        button { "data-testid": "close", onclick: move |_| window.close(), "{shown}" }
    }
}

#[component]
fn Prewarm(kind: PopOutKind, wanted: bool) -> Element {
    use_pop_out_prewarm(kind, wanted);
    rsx! {}
}

#[component]
fn PoppedOut(project_id: Option<String>, task_id: String) -> Element {
    let app = kangentic_ui_pop_out::app::use_pop_out_app();
    let shown = use_task_popped_out(project_id.as_deref(), &task_id);
    let is = is_task_popped_out(
        &*app.stores,
        project_id.as_deref().unwrap_or_default(),
        &task_id,
    );
    rsx! { "{shown} {is}" }
}

/// Nothing here draws a terminal, so no timer of the WebGL renderers is ever set.
struct NoTime;

impl Clock for NoTime {
    fn now(&self) -> i64 {
        0
    }
}

impl Timers for NoTime {
    fn now(&self) -> f64 {
        0.0
    }

    fn set_timeout(&self, _delay_ms: f64, _run: Box<dyn FnOnce()>) -> TimerId {
        panic!("a terminal was drawn")
    }

    fn clear_timeout(&self, _timer: TimerId) {}
}

struct Key<'a>(&'a Value);

impl KeyPress for Key<'_> {
    fn key(&self) -> String {
        self.0["key"].as_str().unwrap().to_owned()
    }

    fn is_repeat(&self) -> bool {
        self.0["repeat"] == true
    }

    fn is_escape_owned_elsewhere(&self) -> bool {
        self.0["owned"] == true
    }
}

struct Playing {
    dom: VirtualDom,
    window: Rc<FakeWindow>,
    app: PopOutApp,
}

impl Playing {
    fn new(scenario: &Value, is_mac: bool) -> Self {
        let start = &scenario["start"];
        let session_store = Store::new(started(fill_sessions, &start["sessions"]));
        let window = Rc::new(FakeWindow::new(session_store.clone(), scenario));
        let board = Board::new(
            Store::new(started(fill_board, &start["board"])),
            session_store.clone(),
            window.clone(),
        );
        page().window.replace(Some(window.clone()));
        page().start.replace(Some(window_start(
            &scenario["window"]["descriptor"],
            &scenario["window"]["warmKind"],
        )));
        let trace = Rc::new(TerminalTrace::new(false, Rc::new(NoTime)));
        let app = PopOutApp::new(PopOutParts {
            core: Core::new(FakeLink(window.clone())),
            sessions: Sessions::new(session_store, window.clone()),
            board,
            stores: window.clone(),
            windows: window.clone(),
            screens: window.clone(),
            pushes: window.clone(),
            page: window.clone(),
            focused_terminals: Rc::new(FocusedTerminals::new(trace.clone())),
            webgl: WebglAttachments::new(
                Rc::new(NoTime),
                trace,
                Rc::new(RendererFailures::new(String::new)),
            ),
            is_mac,
        });
        let dom = VirtualDom::new_with_props(Stage, StageProps { app: app.clone() });
        let playing = Self { dom, window, app };
        // What was there before the window is not in the recording.
        playing.set(start, false);
        playing
    }

    /// Runs something where the screens run.
    fn inside<T>(&self, run: impl FnOnce() -> T) -> T {
        self.dom.in_scope(ScopeId::ROOT, run)
    }

    fn set(&self, set: &Value, with_stores: bool) {
        for (name, value) in members(set) {
            self.set_one(&name, &value, with_stores);
        }
    }

    fn set_one(&self, name: &str, value: &Value, with_stores: bool) {
        match name {
            // From outside, as a message changes them.
            "sessions" if with_stores => {
                drop(self.app.sessions.set(|state| fill_sessions(state, value)))
            }
            "board" if with_stores => {
                drop(self.app.board.store().set(|state| fill_board(state, value)))
            }
            "sessions" | "board" => {}
            "project" => {
                let open = project(value);
                self.inside(|| *PROJECT_PATH.write() = open.as_ref().map(|open| open.path.clone()));
                self.window.project.replace(open);
            }
            "config" => {
                let mut config = json!(&*self.inside(|| CONFIG.read().clone()));
                for (key, value) in members(value) {
                    match value {
                        Value::Object(fields) => {
                            config[&key].as_object_mut().unwrap().extend(fields)
                        }
                        value => config[&key] = value,
                    }
                }
                self.inside(|| *CONFIG.write() = Shared::new(read(&config)));
                self.tell_config();
            }
            "configLoaded" => {
                self.inside(|| *IS_CONFIG_LOADED.write() = read(value));
                self.tell_config();
            }
            "openPopOuts" => self.inside(|| *OPEN_POP_OUTS.write() = Shared::new(read(value))),
            "commandSlots" => self.inside(|| *COMMAND_SLOTS.write() = read(value)),
            "taskWindow" => self.inside(|| *TASK_WINDOW.write() = read(value)),
            "watchedWorkflows" => drop(page().watched_workflows.replace(read(value))),
            "taskChanges" => self.inside(|| {
                let mut changes = TASK_CHANGES.write();
                for (key, value) in members(value) {
                    match key.as_str() {
                        "loading" => changes.is_loading = read(&value),
                        "error" => changes.error = read(&value),
                        "changes" => changes.changes = read(&value),
                        _ => panic!("task changes {key}"),
                    }
                }
            }),
            "windowInALayer" => drop(page().has_window_in_a_layer.replace(read(value))),
            _ => panic!("set {name}"),
        }
    }

    fn tell_config(&self) {
        for listener in page().config_changes.all() {
            listener();
        }
    }

    fn step(&self, step: &Value) {
        let (name, value) = step.as_object().unwrap().iter().next().unwrap();
        let text = || value.as_str().unwrap();
        let with = || step["with"].as_array().cloned().unwrap_or_default();
        match name.as_str() {
            "mount" => {
                self.inside(|| *MOUNTED.write() = Some((text().to_owned(), step["with"].clone())))
            }
            "unmount" => self.inside(|| *MOUNTED.write() = None),
            // These four come from outside, as they do in a browser.
            "push" => page().push(text(), &with()),
            "key" => {
                for listener in page().keys.all() {
                    listener(&Key(step));
                }
            }
            "unload" => {
                for listener in page().unloads.all() {
                    listener();
                }
            }
            "wait" => self.window.wait(value.as_i64().unwrap()),
            "click" => drawn::click(&self.dom, text()),
            "act" => {
                let act = page().acts.borrow().get(text()).cloned();
                let act = act.unwrap_or_else(|| panic!("no {value}"));
                self.inside(|| act(&with()));
            }
            "openSet" => self.inside(|| receive_pop_out_open_set(&self.app, read(value))),
            "set" => self.set(value, true),
            "answer" => self.answer(text(), Ok(step.get("value").cloned().unwrap_or_default())),
            "fail" => {
                let is_message = !["config.load", "session.", "diff."]
                    .iter()
                    .any(|start| text().starts_with(start));
                let message = step["message"].as_str().unwrap();
                let message = if is_message {
                    format!("Error invoking remote method '{}': {message}", text())
                } else {
                    message.to_owned()
                };
                self.answer(text(), Err(message));
            }
            _ => panic!("step {name}"),
        }
    }

    fn answer(&self, name: &str, outcome: Result<Value, String>) {
        assert!(
            self.window.settle_call(name, outcome),
            "nothing waits for {name}"
        );
    }

    /// Draws, and lets all work that can go on, go on.
    fn settle(&mut self) {
        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..6 {
            while pin!(self.dom.wait_for_work()).poll(&mut context).is_ready() {
                self.dom.render_immediate(&mut NoOpMutations);
            }
            self.inside(|| self.window.run());
        }
    }

    fn shows(&self) -> (String, String, Vec<&'static str>, Option<String>) {
        let focused = TERMINALS
            .into_iter()
            .filter(|terminal| self.app.focused_terminals.is_terminal_focused(terminal));
        let title = page().title.borrow().clone();
        let project = self
            .window
            .project
            .borrow()
            .as_ref()
            .map(|open| open.path.clone());
        (drawn::written(&self.dom), title, focused.collect(), project)
    }
}

fn window_start(descriptor: &Value, warm_kind: &Value) -> WindowStart {
    let mut start = WindowStart::read::<&str>(&[]);
    start.pop_out = read(descriptor);
    start.warm_kind = read(warm_kind);
    start
}

/// A call as the recording writes it.
fn logged(entry: Value) -> Value {
    let Value::Array(mut entry) = entry else {
        panic!("{entry}")
    };
    // A missing value and `null` at the end say the same.
    while entry.last().is_some_and(Value::is_null) {
        entry.pop();
    }
    entry.into_iter().map(plain).collect()
}

const DESIGN_GUIDE_CHANGED: &str = "localArtifacts.onDesignGuideChanged";

fn play(case: &Case, is_mac: bool) {
    let scenario: Value = case.argument(0);
    let mut playing = Playing::new(&scenario, is_mac);
    let _sessions = playing.inside(|| show_store(playing.app.sessions.store(), &SESSIONS));
    let _board = playing.inside(|| show_store(playing.app.board.store(), &BOARD));
    playing.dom.rebuild_in_place();
    playing.settle();
    let mut before = playing.shows();
    let mut parts = Vec::new();
    for step in scenario["steps"].as_array().unwrap() {
        let sessions_before = playing.app.sessions.get();
        let was_closing = playing.inside(|| window_closing().is_closing());
        playing.step(step);
        playing.settle();
        assert_eq!(page().needless_links.get(), 0, "new links after {step}");
        let now = playing.shows();
        let mut part = Map::new();
        let mut put = |name: &str, is_there: bool, value: Value| {
            if is_there {
                part.insert(name.to_owned(), value);
            }
        };
        let log: Vec<_> = playing.window.log.take().into_iter().map(logged).collect();
        put("log", !log.is_empty(), json!(log));
        for (name, pushes) in [("hears", &page().hears), ("stops", &page().stops)] {
            let mut pushes = pushes.take();
            // A task's window hears it since 0.74.0: `a_tasks_window_says_what_its_agent_changed_in_the_guide`.
            pushes.retain(|push| push != DESIGN_GUIDE_CHANGED);
            pushes.sort_unstable();
            put(name, !pushes.is_empty(), json!(pushes));
        }
        put("html", now.0 != before.0, json!(now.0));
        put("title", now.1 != before.1, json!(now.1));
        put("focused", now.2 != before.2, json!(now.2));
        let sessions = session_changes(&playing.app.sessions.get(), &sessions_before);
        put("sessions", !sessions.is_empty(), json!(sessions));
        put(
            "closing",
            playing.inside(|| window_closing().is_closing()) && !was_closing,
            json!(true),
        );
        put("project", now.3 != before.3, json!(now.3));
        parts.push(part);
        // The preload of the original remembers this by itself.
        let adoption = &step["value"]["descriptor"];
        if step["answer"] == "popOut.awaitAdoption" && !adoption.is_null() {
            let became = read_pop_out_descriptor(&*playing.window);
            assert_eq!(became, Some(read(adoption)));
        }
        before = now;
    }
    case.assert_returns(&parts);
}

fn play_all(recording: &str, is_mac: bool) {
    let cases = load(env!("CARGO_MANIFEST_DIR"), recording);
    // What a page has once is once in a thread here.
    let differ: Vec<String> = thread::scope(|scope| {
        let playing: Vec<_> = cases
            .iter()
            .map(|case| (case, scope.spawn(move || play(case, is_mac))))
            .collect();
        let differ = playing.into_iter().filter_map(|(case, played)| {
            let scenario: Value = case.argument(0);
            played
                .join()
                .is_err()
                .then(|| scenario["about"].to_string())
        });
        differ.collect()
    });
    assert!(
        differ.is_empty(),
        "{} differ:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

#[test]
fn every_window_does_what_the_original_does() {
    play_all("pop-out-scenarios", false);
}

/// The owner has the canvas in a window of its own, and would not see the notice of the main one.
#[test]
fn a_tasks_window_says_what_its_agent_changed_in_the_guide() {
    let params = json!({ "taskId": "t1", "projectId": "project-1", "taskDisplayId": 7, "taskTitle": "Fix the parser" });
    let descriptor = json!({ "kind": "task-detail", "params": params });
    let mut playing = Playing::new(&json!({}), false);
    playing.dom.rebuild_in_place();
    playing.step(&json!({ "mount": "surface", "with": { "descriptor": descriptor } }));
    playing.settle();
    assert!(
        page()
            .hears
            .borrow()
            .iter()
            .any(|push| push == DESIGN_GUIDE_CHANGED)
    );
    playing.window.log.take();
    let changed =
        |task_id: &str| json!({ "summary": "Recommended option first", "taskId": task_id });
    for event in [
        changed("t2"),
        json!({ "summary": "From a terminal" }),
        changed("t1"),
    ] {
        playing.step(&json!({ "push": DESIGN_GUIDE_CHANGED, "with": [event] }));
        playing.settle();
    }
    let shown = json!(["call", "artifacts.showDesignGuideToast", changed("t1")]);
    assert_eq!(playing.window.log.take(), [shown]);
}

#[test]
fn a_window_on_macos_leaves_its_buttons_to_the_system() {
    play_all("pop-out-mac", true);
}

#[test]
fn a_window_reads_what_it_is() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "pop-out-windows") {
        let (descriptor, warm_kind): (Value, Value) = (case.argument(0), case.argument(1));
        page()
            .start
            .replace(Some(window_start(&descriptor, &warm_kind)));
        page().hash.replace(case.argument(2));
        let window = FakeWindow::new(Store::default(), &json!({}));
        case.assert_returns(&json!([
            read_pop_out_descriptor(&window),
            read_warm_pop_out_kind(&window),
            is_pop_out_window(&window),
        ]));
    }
}

#[test]
fn a_kind_of_window_has_what_it_registers() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "pop-out-surfaces") {
        let surface = get_surface(case.argument(0));
        case.assert_returns(&json!({
            "ownsTitleBar": surface.owns_title_bar,
            "asksToClose": surface.request_close.is_some(),
            "prewarms": surface.warms_diff_editor,
        }));
    }
}
