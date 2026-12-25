//! What the app's root loads, and what it does with everything the main process tells it.

use std::cell::RefCell;

use dioxus::prelude::*;
use kangentic_ui_app::App;
use serde_json::{Value, json};

use crate::app_stores::compare;
use crate::hooks::on_page;

fn plays(fixture: &str) {
    let mounted = RefCell::new(Vec::new());
    compare(fixture, |scene, step, values| {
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
    });
}

#[test]
fn a_launch_loads_what_the_original_loads() {
    plays("app-launch");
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
    plays("app-by-agents");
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
