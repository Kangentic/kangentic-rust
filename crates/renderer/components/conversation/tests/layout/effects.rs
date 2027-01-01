//! What the layout does by itself, step by step: `fixtures/record/layout-effects.ts`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{AttributeValue, ElementId, Mutation, Mutations, NoOpMutations, ScopeId};
use dioxus::prelude::*;
use dioxus_html::{
    PlatformEventData, SerializedHtmlEventConverter, SerializedMouseData, set_event_converter,
};
use futures_util::FutureExt;
use kangentic_shared_types::Number;
use kangentic_ui_board::toolbar::prompts_button::PromptLaunch;
use kangentic_ui_conversation::layout::app_layout::AppLayout;
use kangentic_ui_hooks::input::{InputKind, InputPage, InputTarget};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_window_manager::store::window_store::OpenWindow;
use kangentic_ui_window_manager::window_managers;
use serde_json::{Value, json};

use super::draw::{Shows, ShowsProps};
use super::markup::{answer, each_case};
use super::pieces::pieces;
use super::play::{FakeWindow, play};
use super::shared::dialogs::FakeApp;
use super::shared::{Build, FakeLayout, Page};

/// The parts whose coming and going is written down.
const PARTS: [&str; 12] = [
    "KanbanBoard",
    "BacklogView",
    "TerminalPanel",
    "StatsPage",
    "MonitorPage",
    "KnowledgeGraphPage",
    "WorkflowsPage",
    "UpdatesPage",
    "SettingsPanel",
    "CommandTerminalLayer",
    "SearchPalette",
    "WelcomeChecklistDialog",
];

/// The parts that are drawn for real, by an element of each.
const DRAWN: [(&str, &str); 2] = [
    ("welcome-open-project", "WelcomeScreen"),
    ("announcements-page", "AnnouncementsPage"),
];

/// The value of an attribute in a piece of markup.
fn attribute<'a>(piece: &'a str, name: &str) -> Option<&'a str> {
    let mut attributes = piece.split(" | ").skip(1);
    attributes.find_map(|attribute| attribute.strip_prefix(name)?.strip_prefix('='))
}

struct Scene {
    app: FakeLayout,
    dom: RefCell<VirtualDom>,
}

impl Scene {
    fn new(window: &Rc<FakeWindow>, state: &Value, build: Build) -> Self {
        let page = Page {
            timers: window.clone(),
            frames: window.clone(),
            clock: window.clone(),
            input: window.clone(),
        };
        let spawns = window.clone();
        let dialogs = FakeApp::new(Box::new(move |work| Spawn::spawn(&*spawns, work)));
        let app = FakeLayout::new(dialogs, &page, build);
        app.fill(state);
        let draw = Rc::new(|| rsx! { AppLayout {} });
        let dom = VirtualDom::new_with_props(
            Shows,
            ShowsProps {
                app: app.clone(),
                draw,
            },
        );
        Self {
            app,
            dom: RefCell::new(dom),
        }
    }

    /// Runs effects and draws until nothing is left to do.
    fn draw(&self) {
        let mut dom = self.dom.borrow_mut();
        while dom.wait_for_work().now_or_never().is_some() {
            dom.render_immediate(&mut NoOpMutations);
        }
    }

    /// In the page, where the callbacks and the windows are.
    fn within<T>(&self, run: impl FnOnce() -> T) -> T {
        self.dom.borrow().in_scope(ScopeId::ROOT, run)
    }

    fn act(&self, window: &FakeWindow, name: &str, values: &[Value]) {
        match name {
            "start" => self.dom.borrow_mut().rebuild_in_place(),
            "draw" => self.draw(),
            "look" => {
                for (name, given) in self.app.dialogs.window.asked.take() {
                    if matches!(name, "popOut.focus" | "config.set" | "selects" | "opens") {
                        window.note(json!([name, given[0]]));
                    }
                }
                window.note(json!(["look", self.look()]));
            }
            "fill" => self.app.fill(&values[0]),
            "answers" => answer(&self.app, &values[0]),
            "press" => {
                let letter = values[0].as_str().unwrap();
                let with_shift = values.get(1) != Some(&json!(false));
                let key = if with_shift {
                    letter.to_owned()
                } else {
                    letter.to_lowercase()
                };
                let fields = json!({
                    "key": key, "code": format!("Key{letter}"), "ctrlKey": true, "metaKey": false,
                    "altKey": false, "shiftKey": with_shift, "repeat": false,
                });
                window.send("keydown", &fields);
            }
            "tab" => {
                let fields = json!({
                    "key": "Tab", "code": "Tab", "ctrlKey": true, "metaKey": false, "altKey": false,
                    "shiftKey": false, "repeat": false,
                });
                window.send("keydown", &fields);
            }
            "form" => {
                let is_open = values[0].as_bool().unwrap();
                self.app
                    .elsewhere
                    .answer(|answers| answers.is_form_open = is_open);
            }
            "button" => {
                let toggle = self.app.elsewhere.toggle_command_terminal.get().unwrap();
                self.within(|| toggle.call(()));
            }
            "launch" => {
                let launch = self.app.elsewhere.launch_prompt.get().unwrap();
                let [project_id, prompt_id] =
                    [0, 1].map(|at| values[at].as_str().unwrap().to_owned());
                self.within(|| {
                    launch.call(PromptLaunch {
                        project_id,
                        prompt_id,
                    });
                });
            }
            "hide" => {
                let hide = self.app.elsewhere.hide_command_terminal.get().unwrap();
                self.within(|| hide.call(()));
            }
            "search closes" => {
                let close = self.app.elsewhere.close_search.get().unwrap();
                self.within(|| close.call(()));
            }
            // A key, which comes from outside the page.
            "find" => {
                let find = self.app.elsewhere.find_on_board.borrow().clone().unwrap();
                window.note(json!(["finds", find()]));
            }
            "given" => {
                let app = &self.app.app;
                let launches: Vec<Value> = app
                    .sessions
                    .get()
                    .command_terminal_prompt_launches
                    .iter()
                    .map(|launch| json!({ "projectId": launch.project_id, "promptId": launch.prompt_id }))
                    .collect();
                let (is_visible, width) = self.app.elsewhere.saved_sidebar.get();
                let searches = app.board.get().board_search_focus_nonce;
                window.note(json!([
                    "given",
                    searches,
                    launches,
                    is_visible,
                    Number::new(width)
                ]));
            }
            "window" => self.open_window(&values[0]),
            "window and fill" => {
                self.open_window(&values[0]);
                self.app.fill(&values[1]);
            }
            "window goes" | "window parks" => self.within(|| {
                let board = window_managers().board;
                let state = board.get();
                for window in state
                    .windows
                    .values()
                    .filter(|window| values[0] == window.anchor)
                {
                    if name == "window goes" {
                        board.close_window(&window.id);
                    } else {
                        board.park_window(&window.id);
                    }
                }
            }),
            _ => unreachable!("{name}"),
        }
    }

    fn open_window(&self, task_id: &Value) {
        let task_id = task_id.as_str().unwrap().to_owned();
        let opened = OpenWindow {
            title: task_id.clone(),
            anchor: task_id,
            ..OpenWindow::default()
        };
        self.within(|| window_managers().board.open_window(opened));
    }

    fn look(&self) -> Value {
        let app = &self.app.app;
        let configs = app.configs.get();
        let open = [
            ("stats", app.usage.get().stats_open),
            ("monitor", app.monitor.get().monitor_open),
            ("graph", app.knowledge_graph.get().graph_open),
            ("workflows", app.workflows_page.get().page_open),
            ("news", app.announcements.get().page_open),
            ("updates", app.updater.get().page_open),
            ("settings", configs.settings_open),
            ("checklist", configs.onboarding_checklist_open),
            ("command bar", app.sessions.get().command_bar_visible),
        ];
        let open: Vec<&str> = open
            .into_iter()
            .filter(|(_, is_open)| *is_open)
            .map(|(name, _)| name)
            .collect();
        let drawn = pieces(&dioxus_ssr::render(&self.dom.borrow()));
        let shown = drawn.iter().filter_map(|piece| {
            let test_id = attribute(piece, "data-testid");
            let part = attribute(piece, "data-part").filter(|part| PARTS.contains(part));
            part.or_else(|| Some(DRAWN.iter().find(|(id, _)| Some(*id) == test_id)?.1))
        });
        let mut look = json!({
            "open": open,
            "shown": shown.collect::<Vec<_>>(),
            "settingsOf": configs.project_settings_path,
            "step": configs.walkthrough_step,
            "done": configs.onboarding_steps_completed,
            "newTasks": app.board.get().new_task_request_nonce,
        });
        let is_sidebar = |piece: &&String| attribute(piece, "data-testid") == Some("sidebar-area");
        if let Some(sidebar) = drawn.iter().find(is_sidebar) {
            look["sidebar"] = json!(attribute(sidebar, "data-open"));
        }
        let is_panel = |piece: &&String| attribute(piece, "data-part") == Some("TerminalPanel");
        if let Some(panel) = drawn.iter().find(is_panel) {
            look["panel"] = serde_json::from_str(attribute(panel, "data-given").unwrap()).unwrap();
        }
        look
    }
}

#[test]
fn does_what_the_original_does_by_itself() {
    each_case("layout-effects", |case| {
        let window = Rc::new(FakeWindow::default());
        let scene = Scene::new(&window, &case.argument(0), Build::default());
        let steps: Vec<Vec<Value>> = case.argument(1);
        // What was asked is answered between two drawings, and the last one shows it.
        const AFTER: [&str; 5] = ["draw", "draw", "draw", "draw", "look"];
        let steps: Vec<Vec<Value>> = std::iter::once(vec![json!("start")])
            .chain(steps)
            .flat_map(|step| std::iter::once(step).chain(AFTER.map(|name| vec![json!(name)])))
            .collect();
        let lines = play(&window, &steps, |name, values| {
            scene.act(&window, name, values)
        });
        let lines: Vec<Vec<Value>> = lines.chunks(1 + AFTER.len()).map(<[_]>::concat).collect();
        case.assert_returns(&lines);
    });
}

/// A toast asks from outside the page. The walks have what a key does.
#[test]
fn restarts_a_development_build_from_outside() {
    let restarts = |activity: &str| {
        let build = Build {
            is_dev: true,
            ..Build::default()
        };
        let window = Rc::new(FakeWindow::default());
        let scene = Scene::new(&window, &one_agent(activity), build);
        scene.dom.borrow_mut().rebuild_in_place();
        scene.draw();
        scene.app.restart.borrow().as_ref().unwrap()();
        scene.draw();
        let asked = scene.app.dialogs.window.asked.take();
        let is_restarted = asked.iter().any(|(name, _)| *name == "app.restart");
        let page = dioxus_ssr::render(&scene.dom.borrow());
        (is_restarted, page.contains("dev-restart-confirm"))
    };
    assert_eq!(restarts("idle"), (true, false));
    assert_eq!(restarts("thinking"), (false, true));
}

/// The state with one agent, which does what `activity` says.
fn one_agent(activity: &str) -> Value {
    let session = json!({
        "id": "session-1", "taskId": "task-1", "projectId": "project-1", "pid": 1, "status": "running", "shell": "pwsh",
        "cwd": "/mock/sample", "startedAt": "2026-01-02T11:00:00.000Z", "exitCode": null, "resuming": false, "agentSessionId": null,
    });
    json!({ "sessions": [session], "sessionActivity": { "session-1": activity } })
}

/// Draws until nothing is left to do, and gives the new element with this name.
fn drawn_element(scene: &Scene, name: &str) -> Option<ElementId> {
    let mut drawn = Mutations::default();
    let mut dom = scene.dom.borrow_mut();
    while dom.wait_for_work().now_or_never().is_some() {
        dom.render_immediate(&mut drawn);
    }
    drawn.edits.iter().find_map(|edit| match edit {
        Mutation::SetAttribute {
            name: "data-testid",
            value: AttributeValue::Text(value),
            id,
            ..
        } if value == name => Some(*id),
        _ => None,
    })
}

fn click(scene: &Scene, element: ElementId) {
    set_event_converter(Box::new(SerializedHtmlEventConverter));
    let data = PlatformEventData::new(Box::new(SerializedMouseData::default()));
    let event = Event::new(Rc::new(data) as Rc<dyn std::any::Any>, true);
    let runtime = scene.dom.borrow().runtime();
    runtime.handle_event("click", event, element);
}

/// Else a restart cuts off the turn of an agent, or the agent gets the key as input.
#[test]
fn a_restart_waits_for_an_answer_while_an_agent_works() {
    let build = Build {
        is_dev: true,
        ..Build::default()
    };
    let window = Rc::new(FakeWindow::default());
    let scene = Scene::new(&window, &one_agent("thinking"), build);
    scene.dom.borrow_mut().rebuild_in_place();
    scene.draw();

    // Listens where a terminal does, which is after everything that listens first.
    let typed = Rc::new(Cell::new(0));
    let hears = Rc::clone(&typed);
    let _terminal = window.listen(
        InputTarget::Document,
        InputKind::KeyDown,
        false,
        Rc::new(move |_| hears.set(hears.get() + 1)),
    );
    let press = || {
        let fields = json!({
            "key": "F5", "code": "F5", "ctrlKey": true, "metaKey": false, "altKey": false, "shiftKey": true, "repeat": false,
        });
        window.send("keydown", &fields);
    };
    let restarts = || {
        let asked = scene.app.dialogs.window.asked.borrow();
        asked
            .iter()
            .filter(|(name, _)| *name == "app.restart")
            .count()
    };
    let page = || dioxus_ssr::render(&scene.dom.borrow());

    press();
    let cancel = drawn_element(&scene, "dev-restart-confirm-cancel").unwrap();
    assert!(page().contains("1 agent is working"), "{}", page());
    click(&scene, cancel);
    scene.draw();
    assert!(!page().contains("dev-restart-confirm"), "{}", page());
    assert_eq!(restarts(), 0);

    press();
    let confirm = drawn_element(&scene, "dev-restart-confirm-confirm").unwrap();
    // The turn ends while the question is open. A second press counts nobody at work, and still waits for the answer.
    scene.app.fill(&one_agent("idle"));
    scene.draw();
    press();
    scene.draw();
    assert!(page().contains("dev-restart-confirm"), "{}", page());
    assert_eq!(restarts(), 0);

    click(&scene, confirm);
    scene.draw();
    assert!(!page().contains("dev-restart-confirm"), "{}", page());
    assert_eq!(restarts(), 1);
    assert_eq!(typed.get(), 0);
}
