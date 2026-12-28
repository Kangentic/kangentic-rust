//! The windows that open on their own, with nothing behind them, and the buttons that open one.
//!
//! What other crates draw is an empty box here. Each request the core got shows in `data-asked` of the page.

mod quiet_app;

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    PopOutChangesFileParams, PopOutDescriptor, PopOutKind, PopOutProjectParams, PopOutTaskDetailParams,
    PopOutTaskParams,
};
use kangentic_ui_kit::icon::{CHART_COLUMN, Icon};
use kangentic_ui_kit::pages::{Page, Pages};
use kangentic_ui_stores_board::pop_out::app::use_pop_out_app_provider;
use kangentic_ui_stores_board::pop_out::detachable_surface_header::DetachableSurfaceHeader;
use kangentic_ui_stores_board::pop_out::pop_out_button::PopOutButton;
use kangentic_ui_stores_board::pop_out::pop_out_surface_root::{PopOutSurfaceRoot, PopOutWarmShell};
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, show_store};
use serde_json::{Value, json};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    let pages = vec![
        Page {
            name: "usage",
            show: Usage,
        },
        Page {
            name: "task-gone",
            show: TaskGone,
        },
        Page {
            name: "file-gone",
            show: FileGone,
        },
        Page {
            name: "changes-gone",
            show: ChangesGone,
        },
        Page {
            name: "no-page",
            show: NoPage,
        },
        Page {
            name: "shell-gone",
            show: ShellGone,
        },
        Page {
            name: "terminals-gone",
            show: TerminalsGone,
        },
        Page {
            name: "built-ahead",
            show: BuiltAhead,
        },
        Page {
            name: "buttons",
            show: Buttons,
        },
    ];
    let app = use_pop_out_app_provider(quiet_app::quiet_app);
    // Kept as long as the page.
    use_hook(|| {
        let sessions = show_store(app.sessions.store(), &SESSIONS);
        Rc::new((sessions, show_store(app.board.store(), &BOARD)))
    });
    rsx! {
        Pages { pages }
    }
}

fn read<T: serde::de::DeserializeOwned>(value: Value) -> Option<T> {
    serde_json::from_value(value).ok()
}

fn task() -> Option<PopOutTaskParams> {
    read(json!({ "taskId": "t1", "projectId": "project-1" }))
}

fn window(descriptor: Option<PopOutDescriptor>) -> Element {
    match descriptor {
        Some(descriptor) => rsx! { PopOutSurfaceRoot { descriptor } },
        None => rsx! { "This page has wrong parameters" },
    }
}

#[component]
fn Usage() -> Element {
    window(Some(PopOutDescriptor::Stats {}))
}

#[component]
fn TaskGone() -> Element {
    let params: Option<PopOutTaskDetailParams> = read(json!({
        "taskId": "t1", "projectId": "project-1", "taskDisplayId": 7, "taskTitle": "Fix the parser",
    }));
    window(params.map(PopOutDescriptor::TaskDetail))
}

#[component]
fn FileGone() -> Element {
    let params: Option<PopOutChangesFileParams> = read(json!({
        "taskId": "t1", "projectId": "project-1", "taskDisplayId": 7, "taskTitle": "Fix the parser",
        "filePath": "src/a.ts", "projectPath": "/repo", "baseBranch": "main", "status": "M", "binary": false,
    }));
    window(params.map(PopOutDescriptor::ChangesFile))
}

#[component]
fn ChangesGone() -> Element {
    window(task().map(PopOutDescriptor::Changes))
}

#[component]
fn NoPage() -> Element {
    window(task().map(PopOutDescriptor::Browser))
}

#[component]
fn ShellGone() -> Element {
    window(task().map(PopOutDescriptor::Shell))
}

#[component]
fn TerminalsGone() -> Element {
    let params: Option<PopOutProjectParams> =
        read(json!({ "projectId": "project-1", "projectName": "Repo" }));
    window(params.map(PopOutDescriptor::CommandTerminal))
}

#[component]
fn BuiltAhead() -> Element {
    rsx! { PopOutWarmShell { kind: PopOutKind::Stats } }
}

#[component]
fn Buttons() -> Element {
    let Some(params) = task() else {
        return rsx! { "This page has wrong parameters" };
    };
    rsx! {
        // As the Usage page has it, beside the app rail, and as a narrow panel has it.
        div { class: "ml-16 flex flex-col",
            DetachableSurfaceHeader {
                descriptor: PopOutDescriptor::Stats {},
                class: "h-[51px] px-4",
                pop_out_labeled: true,
                Icon { icon: CHART_COLUMN, size: 18.0, class: "text-fg-muted flex-shrink-0" }
                h1 { class: "text-sm font-semibold text-fg", "Usage" }
            }
        }
        DetachableSurfaceHeader { descriptor: PopOutDescriptor::Changes(params.clone()),
            span { class: "text-xs font-medium text-fg-secondary", "Changes" }
        }
        div { class: "flex items-center gap-2 p-3",
            PopOutButton { descriptor: PopOutDescriptor::Shell(params.clone()), subtle: true }
            PopOutButton { descriptor: PopOutDescriptor::Browser(params) }
            PopOutButton { descriptor: PopOutDescriptor::KnowledgeGraph {} }
        }
    }
}
