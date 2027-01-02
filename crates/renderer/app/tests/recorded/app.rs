//! What the app's root loads, and what it does with everything the main process tells it.

use std::cell::RefCell;

use dioxus::prelude::*;
use kangentic_ui_app::App;
use serde_json::{Value, json};

use crate::app_stores::{Scene, compare, lines_of};
use crate::hooks::on_page;

/// How long the original waits for more pushes before it loads the lists again.
const REST_MS: f64 = 250.0;

fn plays(fixture: &str) {
    compare(fixture, acts());
}

/// The steps that only a scene of the whole app has.
fn acts() -> impl Fn(&Scene, &str, &[Value]) -> bool {
    let mounted = RefCell::new(Vec::new());
    move |scene, step, values| {
        match step {
            "mount" => {
                let dom = VirtualDom::new(App)
                    .with_root_context(scene.app.clone())
                    .with_root_context(scene.frame());
                mounted.borrow_mut().push(on_page(&scene.window, dom));
            }
            "push" => scene.push(values[0].as_str().unwrap(), &values[1..]),
            "online" => scene.window.push("online", &Value::Null),
            "dark" => scene.window.push("dark", &values[0]),
            "unload" => {
                scene.window.push("beforeunload", &Value::Null);
                let closing = scene.app.windows.closing.is_closing();
                scene.window.note(json!(["closing", closing]));
            }
            _ => return false,
        }
        true
    }
}

/// The lines with each load that came at a push moved to where the original loads: once the pushes have rested.
/// Where the port loads there too, that load stands for both.
fn as_late_as_the_original(steps: &[Vec<Value>], lines: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    let is_load = |line: &Value| {
        let lists = [
            "tasks.list",
            "swimlanes.list",
            "tasks.listArchivedPreview",
            "backlog.list",
        ];
        let asks = line[0] == "call" && lists.iter().any(|list| line[1] == *list);
        asks || *line == json!(["board", { "loading": true }])
    };
    let (mut early, mut waited) = (Vec::new(), 0.0);
    let mut moved = Vec::new();
    for (step, lines) in steps.iter().zip(lines) {
        moved.push(match step[0].as_str().unwrap() {
            "push" => {
                let (loads, others): (Vec<Value>, Vec<Value>) =
                    lines.into_iter().partition(is_load);
                waited = 0.0;
                early.extend(loads);
                others
            }
            "wait" => {
                waited += step[1].as_f64().unwrap();
                if lines.iter().any(is_load) {
                    early.clear();
                    lines
                } else if waited >= REST_MS {
                    [std::mem::take(&mut early), lines].concat()
                } else {
                    lines
                }
            }
            _ => lines,
        });
    }
    moved
}

#[test]
fn a_launch_loads_what_the_original_loads() {
    plays("app-launch");
}

/// They come from the desktop app after 0.74.0: the boards of every project, and a list of projects that brings its groups.
#[test]
fn the_boards_of_the_projects_load_and_are_followed() {
    plays("newer/app-launch");
}

#[test]
fn sessions_do_what_the_original_did() {
    plays("app-sessions");
}

#[test]
fn a_slow_start_is_told_as_the_original_did() {
    plays("app-stalls");
}

#[test]
fn news_of_tasks_shows_as_in_the_original() {
    plays("app-tasks");
}

#[test]
fn what_agents_did_shows_as_in_the_original() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "app-by-agents") {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let lines = lines_of(&case, acts());
        case.assert_returns(&as_late_as_the_original(&steps, lines));
    }
}

#[test]
fn news_of_automations_shows_as_in_the_original() {
    plays("app-automations");
}

#[test]
fn news_of_workflows_shows_as_in_the_original() {
    plays("app-workflows");
}

#[test]
fn every_other_notice_does_what_the_original_did() {
    plays("app-notices");
}
