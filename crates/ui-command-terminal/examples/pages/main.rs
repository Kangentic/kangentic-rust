//! The Command Terminal over an empty page, with made-up terminals. What other crates draw is a plain part with a
//! name, and nothing here reaches an app. The page `walks` is the stage that `scripts/port-walk.ts` plays on.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "an example whose data does not read as expected shows nothing useful"
)]

mod app;
#[path = "../../../ui-board/examples/pages/app/mod.rs"]
mod board;
mod main_process;
#[path = "../../../ui-common/examples/pages/outside.rs"]
mod outside;
mod pop_outs;
#[path = "../../../ui-stores-board/examples/pages/quiet_app.rs"]
mod quiet_app;
#[path = "../../tests/shared/mod.rs"]
mod shared;
mod stage;

use dioxus::prelude::*;
use kangentic_ui_kit::pages::{Page, Pages};
use serde_json::{Value, json};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(all);
}

fn all() -> Element {
    let pages = vec![
        Page {
            name: "panel",
            show: Panel,
        },
        Page {
            name: "empty",
            show: Empty,
        },
        Page {
            name: "detached",
            show: Detached,
        },
        Page {
            name: "walks",
            show: stage::Walks,
        },
    ];
    use_hook(set_theme);
    rsx! {
        Pages { pages }
    }
}

/// `&theme=light` shows the light look.
fn set_theme() {
    let window = web_sys::window().unwrap();
    let search = window.location().search().unwrap();
    if search.contains("theme=light") {
        let root = window.document().unwrap().document_element().unwrap();
        root.class_list().add_1("theme-light").unwrap();
    }
}

fn terminal(slot: u32) -> Value {
    json!({
        "id": format!("s{slot}"), "taskId": format!("tag-{slot}"), "projectId": "p", "pid": 100,
        "status": "running", "shell": "bash", "cwd": "/work/p", "startedAt": "2026-04-30T00:00:00Z",
        "exitCode": null, "resuming": false, "agentSessionId": null, "transient": true,
        "commandTerminalSlot": format!("slot-{slot}"), "commandTerminalBranch": "main",
    })
}

/// A panel, or a window of its own, with this many terminals.
fn walk(draw: &str, terminals: u32) -> Value {
    let pair = |slot| json!({ "projectId": "p", "slot": format!("slot-{slot}"), "sessionId": format!("s{slot}"), "branch": "main" });
    json!({
        "draw": draw,
        "answers": {
            "sessions.waitForCommandTerminalRestore": { "ok": null },
            "sessions.listCommandTerminalHistory": { "ok": [] },
            "browser.getCommandTerminalState": { "ok": null },
        },
        "state": {
            "sessions": (1..=terminals).map(terminal).collect::<Vec<_>>(),
            "pairs": (1..=terminals).map(pair).collect::<Vec<_>>(),
        },
    })
}

fn shown(walk: &Value) -> Element {
    use_hook(|| stage::show(&walk.to_string()));
    rsx! {
        stage::Walks {}
    }
}

#[component]
fn Panel() -> Element {
    shown(&walk("Panel", 2))
}

#[component]
fn Empty() -> Element {
    shown(&walk("Panel", 0))
}

#[component]
fn Detached() -> Element {
    shown(&walk("Detached", 2))
}
