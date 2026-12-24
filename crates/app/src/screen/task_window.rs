//! The window over the board: a new task, or one that is there with its terminal. `ui-dialogs` ports the real ones.

use dioxus::prelude::*;
use kangentic_core_link::Failure;
use kangentic_i18n::{Message, msg, t};

use kangentic_ui_kit::{Icon, icon, use_core};

use super::terminal::TerminalPane;
use super::{BOARD, OPEN, Opened, tell_failure};
use crate::messages::{CreateTask, DeleteTask, UpdateTask};

const FIELD: &str = "bg-surface-control border border-edge-input rounded px-3 py-2 text-sm text-fg placeholder-fg-faint focus:outline-none focus:border-accent";
const QUIET: &str = "px-6 py-1.5 min-w-[96px] text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors";
const MAIN: &str = "px-6 py-1.5 min-w-[96px] text-xs font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50";

fn close() {
    *OPEN.write() = None;
}

/// A message that could not be made. Its fields are plain text, so this has not been seen.
fn unwritten(error: &serde_json::Error) -> Failure {
    Failure::new("LinkError", error.to_string())
}

/// Says why, or closes the window.
fn close_after<T>(title: Message, answer: Result<T, Failure>) {
    match answer {
        Ok(_) => close(),
        Err(failure) => tell_failure(title, &failure),
    }
}

#[component]
pub fn TaskWindow() -> Element {
    match OPEN() {
        None => rsx! {},
        Some(Opened::New { column }) => rsx! {
            NewTask { column }
        },
        Some(Opened::Task(id)) => rsx! {
            OpenTask { key: "{id}", id }
        },
    }
}

#[component]
fn Frame(title: String, class: &'static str, children: Element) -> Element {
    // A press that began inside, such as a selection, closes nothing.
    let mut began_outside = use_signal(|| false);
    rsx! {
        div {
            class: "fixed inset-0 bg-black/60 flex items-center justify-center z-50",
            onmousedown: move |_| began_outside.set(true),
            onclick: move |_| {
                if began_outside() {
                    close();
                }
            },
            onkeydown: |event| {
                if event.key() == Key::Escape {
                    close();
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
                        onclick: |_| close(),
                        Icon { icon: icon::X, size: 16.0 }
                    }
                }
                {children}
            }
        }
    }
}

#[component]
fn Fields(title: Signal<String>, description: Signal<String>, is_new: bool) -> Element {
    rsx! {
        input {
            class: "{FIELD} w-full",
            r#type: "text",
            placeholder: t!("Task title"),
            "aria-label": t!("Task title"),
            "data-testid": "task-title",
            value: "{title}",
            oninput: move |event| title.set(event.value()),
            onmounted: move |event: MountedEvent| async move {
                if is_new {
                    // Fails only when the field is gone again.
                    let _ = event.set_focus(true).await;
                }
            },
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
fn NewTask(column: String) -> Element {
    let core = use_core();
    let title = use_signal(String::new);
    let description = use_signal(String::new);
    let mut is_asking = use_signal(|| false);
    let create = move |_| {
        let project = BOARD.peek().project_id();
        let ask = CreateTask::new(title.read().trim(), description.read().trim(), &column, project);
        let core = core.clone();
        is_asking.set(true);
        spawn(async move {
            let answer = match ask {
                Ok(ask) => core.request(&ask).await,
                Err(error) => Err(unwritten(&error)),
            };
            is_asking.set(false);
            close_after(msg!("Couldn't create task"), answer);
        });
    };
    rsx! {
        Frame { title: t!("New Task"), class: "w-[560px]",
            div { class: "px-4 py-4 space-y-3",
                Fields { title, description, is_new: true }
            }
            div { class: "px-4 py-3 border-t border-edge flex items-center justify-end gap-3",
                button { r#type: "button", class: QUIET, onclick: |_| close(), {t!("Cancel")} }
                button {
                    r#type: "button",
                    class: MAIN,
                    "data-testid": "save-task",
                    disabled: is_asking() || title.read().trim().is_empty(),
                    onclick: create,
                    {t!("Create")}
                }
            }
        }
    }
}

#[component]
fn OpenTask(id: String) -> Element {
    let core = use_core();
    let task = use_memo({
        let id = id.clone();
        move || BOARD.read().task(&id).cloned()
    });
    let title = use_signal(|| {
        task.peek()
            .as_ref()
            .map(|task| task.title.clone())
            .unwrap_or_default()
    });
    let description = use_signal(|| {
        let task = task.peek();
        task.as_ref()
            .map(|task| task.description.clone())
            .unwrap_or_default()
    });
    // Another window can delete it while it is open here.
    let Some(now) = task() else {
        return rsx! {};
    };
    // The original trims a new task's fields, and saves an edit as it was typed.
    let is_changed = *title.read() != now.title || *description.read() != now.description;
    let save = {
        let (core, id) = (core.clone(), id.clone());
        move |_| {
            let project = BOARD.peek().project_id();
            let ask = UpdateTask::new(&id, &title.read(), &description.read(), project);
            let core = core.clone();
            spawn(async move {
                let answer = match ask {
                    Ok(ask) => core.request(&ask).await,
                    Err(error) => Err(unwritten(&error)),
                };
                if let Err(failure) = answer {
                    tell_failure(msg!("Couldn't save task"), &failure);
                }
            });
        }
    };
    let delete = {
        let id = id.clone();
        move |_| {
            let ask = DeleteTask {
                id: id.clone(),
                project_id: BOARD.peek().project_id(),
            };
            let core = core.clone();
            spawn(async move {
                close_after(msg!("Couldn't delete task"), core.request(&ask).await);
            });
        }
    };
    rsx! {
        Frame { title: "#{now.display_id} {now.title}", class: "w-[95vw] h-[95vh]",
            div { class: "px-4 py-3 space-y-2 flex-shrink-0 border-b border-edge",
                Fields { title, description, is_new: false }
                div { class: "flex items-center justify-between",
                    button {
                        r#type: "button",
                        class: "flex items-center gap-1.5 px-3 py-1.5 text-xs text-danger hover:bg-danger/10 rounded transition-colors",
                        "data-testid": "delete-task",
                        onclick: delete,
                        Icon { icon: icon::TRASH_2, size: 14.0 }
                        {t!("Delete")}
                    }
                    button {
                        r#type: "button",
                        class: MAIN,
                        "data-testid": "save-task",
                        disabled: !is_changed || title.read().trim().is_empty(),
                        onclick: save,
                        {t!("Save")}
                    }
                }
            }
            TerminalPane { task_id: id }
        }
    }
}
