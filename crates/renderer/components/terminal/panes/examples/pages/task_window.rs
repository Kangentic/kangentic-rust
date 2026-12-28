//! In place of a task's window, which another crate has: it says what it was given, and has a button for each thing
//! its host does. `TaskDetailWindow.tsx` under `fixtures/stand-ins/` is the same for the original.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::page::{is_key, use_document_bubble};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_stores_board::{Running, Subscription};
use kangentic_ui_task_detail::use_task_detail_host;
use kangentic_ui_window_manager::{BoardTaskDetail, use_windows_app};
use serde::Serialize;
use serde_json::{Value, json};

use super::board::read;
use super::play::TerminalPlay;

const WRITES: [&str; 6] = [
    "update",
    "delete",
    "move",
    "unarchive",
    "backlog",
    "refresh",
];

/// Tells how a write ended.
async fn tell<T: Serialize>(
    play: Rc<TerminalPlay>,
    name: &'static str,
    write: Running<Result<T, CaughtError>>,
) {
    play.hear(match write.await {
        Ok(_) => json!(["host", name, "done"]),
        Err(error) => json!(["host", name, error.message]),
    });
}

#[component]
pub fn TaskWindow(of: BoardTaskDetail) -> Element {
    let (host, play) = (use_task_detail_host(), use_context::<Rc<TerminalPlay>>());
    let app = use_windows_app();
    let request_close = of.request_close;
    use_effect_on(of.window_id.clone(), move |window_id| {
        let closers = app.layers.closers.clone();
        let window_id = window_id.clone();
        closers.register(&window_id, move || request_close.call(()));
        Subscription::new(move || closers.unregister(&window_id))
    });
    use_document_bubble(
        of.is_focused && !host.shortcuts_suppressed,
        "keydown",
        move |event| {
            if is_key(&event, "Escape") {
                request_close.call(());
            }
        },
    );
    let task_id = of.task.id.clone();
    let writes = host.actions.clone();
    // A promise of the original goes on when the window is gone.
    let screens = Screens::here();
    let write = use_callback(move |name: &'static str| {
        let (play, id) = (play.clone(), task_id.as_str());
        match name {
            "update" => {
                let input: Value = json!({ "id": id, "title": "Renamed" });
                screens.spawn(tell(play, name, writes.update_task(read(&input))));
            }
            "delete" => {
                screens.spawn(tell(play, name, writes.delete_task(id)));
            }
            "move" => {
                let input =
                    json!({ "taskId": id, "targetSwimlaneId": "lane-review", "targetPosition": 0 });
                screens.spawn(tell(play, name, writes.move_task(read(&input), false)));
            }
            "unarchive" => {
                let input = json!({ "id": id, "targetSwimlaneId": "lane-review" });
                screens.spawn(tell(play, name, writes.unarchive_task(read(&input))));
            }
            "backlog" => {
                screens.spawn(tell(play, name, writes.send_to_backlog(id)));
            }
            _ => {
                let refreshed = writes.refresh();
                screens.spawn(async move {
                    refreshed.await;
                    play.hear(json!(["host", name, "done"]));
                });
            }
        }
    });
    let given = json!([
        of.window_id,
        of.is_focused,
        of.is_maximized,
        of.initial_edit,
        host.shortcuts_suppressed,
        host.project_id,
        host.swimlanes.len(),
    ]);
    let title_bar_pointer_down = of.title_bar_pointer_down;
    rsx! {
        div { "data-testid": "task-detail-dialog", "data-detail-task-id": "{of.task.id}", height: "100%",
            div {
                "data-testid": "task-detail-titlebar",
                height: "32px",
                onpointerdown: move |event| title_bar_pointer_down.call(event),
                {of.task.title.clone()}
            }
            p { "data-testid": "task-detail-given", "{given}" }
            for name in WRITES {
                button { key: "{name}", "data-testid": "host-{name}", onclick: move |_| write.call(name), {name} }
            }
            button { "data-testid": "task-detail-close", onclick: move |_| request_close.call(()), "Close" }
        }
    }
}
