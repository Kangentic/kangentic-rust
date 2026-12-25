//! The window of one task: its fields and its terminal. `ui-task-window` ports the real one.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{Task, TaskUpdateInput};
use kangentic_ui_board::board_page::{BoardPage, use_board_page};
use kangentic_ui_helpers_board::open::Toasts as _;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_kit::{Icon, icon};
use kangentic_ui_stores::sessions::DetailOptions;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, Screens, use_shown};
use serde_json::json;

use super::terminal::TerminalPane;

const FIELD: &str = "bg-surface-control border border-edge-input rounded px-3 py-2 text-sm text-fg placeholder-fg-faint focus:outline-none focus:border-accent";
const MAIN: &str = "px-6 py-1.5 min-w-[96px] text-xs font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50";

fn close(page: &BoardPage) {
    page.session_replica
        .set_detail_task_id(None, DetailOptions::default());
}

/// Saves the two fields, and leaves every other one as it is.
async fn save(page: BoardPage, id: String, title: String, description: String) {
    let input = json!({ "id": id, "title": title, "description": description });
    let answer = match serde_json::from_value::<TaskUpdateInput>(input) {
        Ok(input) => page.board.update_task(input).await.map(drop),
        Err(error) => Err(CaughtError {
            message: error.to_string(),
            ..CaughtError::default()
        }),
    };
    if let Err(error) = answer {
        page.add_toast(ipc_failure_toast_fields(&error).into_toast(t!("Couldn't save task")));
    }
}

/// A card that is there or in the archive, whichever the open window is of.
#[component]
pub fn TaskWindow() -> Element {
    let open = use_shown(&SESSIONS, (), |state, ()| state.detail_task_id.clone());
    let task = use_shown(&BOARD, open, |state, open| {
        let id = open.as_deref()?;
        let mut tasks = state.tasks.iter().chain(state.archived_tasks.iter());
        tasks.find(|task| task.id == id).cloned()
    });
    // Another window can delete it while it is open here.
    let Some(task) = task else {
        return VNode::empty();
    };
    rsx! {
        OpenTask { key: "{task.id}", task }
    }
}

#[component]
fn Frame(title: String, class: &'static str, children: Element) -> Element {
    let page = use_board_page();
    let close = use_callback(move |()| close(&page));
    // A press that began inside, such as a selection, closes nothing.
    let mut began_outside = use_signal(|| false);
    rsx! {
        div {
            class: "fixed inset-0 bg-black/60 flex items-center justify-center z-50",
            onmousedown: move |_| began_outside.set(true),
            onclick: move |_| {
                if began_outside() {
                    close.call(());
                }
            },
            onkeydown: move |event| {
                if event.key() == Key::Escape {
                    close.call(());
                }
            },
            div {
                class: "bg-surface-raised border border-edge rounded-lg shadow-2xl flex flex-col overflow-hidden {class}",
                role: "dialog",
                "data-testid": "task-window",
                onmousedown: move |event| {
                    began_outside.set(false);
                    event.stop_propagation();
                },
                onclick: |event| event.stop_propagation(),
                div { class: "flex items-center gap-3 px-4 py-3 border-b border-edge flex-shrink-0",
                    h3 { class: "text-sm font-semibold text-fg flex-1 min-w-0 truncate", {title} }
                    button {
                        r#type: "button",
                        class: "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0",
                        "aria-label": t!("Close"),
                        "data-testid": "close-window",
                        onclick: move |_| close.call(()),
                        Icon { icon: icon::X, size: 16.0 }
                    }
                }
                {children}
            }
        }
    }
}

#[component]
fn Fields(title: Signal<String>, description: Signal<String>) -> Element {
    rsx! {
        input {
            class: "{FIELD} w-full",
            r#type: "text",
            placeholder: t!("Task title"),
            "aria-label": t!("Task title"),
            "data-testid": "task-title",
            value: "{title}",
            oninput: move |event| title.set(event.value()),
        }
        textarea {
            class: "{FIELD} w-full resize-none",
            rows: 3,
            placeholder: t!("Describe the task for the agent..."),
            "aria-label": t!("Describe the task for the agent..."),
            "data-testid": "task-description",
            value: "{description}",
            oninput: move |event| description.set(event.value()),
        }
    }
}

#[component]
fn OpenTask(task: Shared<Task>) -> Element {
    let page = use_board_page();
    let title = use_signal(|| task.title.clone());
    let description = use_signal(|| task.description.clone());
    let id = task.id.clone();
    // The original trims a new task's fields, and saves an edit as it was typed.
    let is_changed = *title.read() != task.title || *description.read() != task.description;
    let screens = use_hook(Screens::here);
    let on_save = {
        let (page, id) = (page.clone(), id.clone());
        // The window can close before the core has answered, and a failure is still told then.
        move |_| {
            screens.spawn(save(page.clone(), id.clone(), title(), description()));
        }
    };
    let on_delete = {
        let id = id.clone();
        move |_| {
            close(&page);
            // It tells of a failure itself.
            drop(page.board.delete_task(&id));
        }
    };
    rsx! {
        Frame { title: "#{task.display_id} {task.title}", class: "w-[95vw] h-[95vh]",
            div { class: "px-4 py-3 space-y-2 flex-shrink-0 border-b border-edge",
                Fields { title, description }
                div { class: "flex items-center justify-between",
                    button {
                        r#type: "button",
                        class: "flex items-center gap-1.5 px-3 py-1.5 text-xs text-danger hover:bg-danger/10 rounded transition-colors",
                        "data-testid": "delete-task",
                        onclick: on_delete,
                        Icon { icon: icon::TRASH_2, size: 14.0 }
                        {t!("Delete")}
                    }
                    button {
                        r#type: "button",
                        class: MAIN,
                        "data-testid": "save-task",
                        disabled: !is_changed || title.read().trim().is_empty(),
                        onclick: on_save,
                        {t!("Save")}
                    }
                }
            }
            TerminalPane { task_id: id }
        }
    }
}
