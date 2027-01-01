//! What a workflow asks before it starts, goes away, loses a task or gets another name.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, Workflow, WorkflowStartedWaiter, WorkflowState, WorkflowSummary, WorkflowTaskPlace,
    WorkflowViewTask,
};
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{PENCIL, PLAY, WORKFLOW};
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::canvas::workflow_graph::{task_label, workflow_color};
use crate::workflow_text::count;

#[component]
fn TintedWorkflowIcon(color_slot: Number) -> Element {
    rsx! {
        Icon { icon: WORKFLOW, size: 16.0, style: "color: {workflow_color(color_slot)};" }
    }
}

/// A started task that goes back to To Do when the workflow starts.
#[derive(Debug, Clone, PartialEq)]
pub struct WaiterLine {
    pub task_id: String,
    pub display_id: Number,
    /// The name of its board, when it is known.
    pub board_name: Option<String>,
}

impl WaiterLine {
    #[must_use]
    pub fn new(waiter: &WorkflowStartedWaiter, board_name: Option<String>) -> Self {
        Self {
            task_id: waiter.task_id.clone(),
            display_id: waiter.display_id,
            board_name: board_name.filter(|name| !name.is_empty()),
        }
    }
}

#[component]
pub fn StartWorkflowDialog(
    summary: WorkflowSummary,
    started_waiters: Vec<WaiterLine>,
    source_task_label: Option<String>,
    onconfirm: EventHandler<()>,
    oncancel: EventHandler<()>,
) -> Element {
    let reset_count = started_waiters.len();
    let source_task_label = source_task_label.filter(|label| !label.is_empty());
    let message = rsx! {
        if reset_count > 0 {
            p {
                {
                    t!(
                        "{resetCount, plural, one {Resets # running task. Any progress will be lost.} other {Resets # running tasks. Any progress will be lost.}}",
                        resetCount = reset_count
                    )
                }
            }
            ul {
                class: "list-disc list-inside text-fg space-y-1",
                "data-testid": "workflow-start-resets",
                for waiter in started_waiters {
                    li { key: "{waiter.task_id}",
                        {t!("Task #{displayId}", displayId = waiter.display_id.get())}
                        if let Some(board_name) = waiter.board_name {
                            " ({board_name})"
                        }
                    }
                }
            }
        } else {
            p {
                {
                    t!(
                        "{taskCount, plural, one {Creates # task. It starts automatically.} other {Creates # tasks. They start automatically in the order this workflow sets.}}",
                        taskCount = count(summary.task_count)
                    )
                }
            }
        }
        if let Some(source_task_label) = source_task_label {
            p { class: "mt-2.5",
                {t!("Task {sourceTaskLabel} moves to Done.", sourceTaskLabel = source_task_label)}
            }
        }
    };
    rsx! {
        ConfirmDialog {
            title: t!("Start {workflowTitle}?", workflowTitle = summary.workflow.title),
            variant: if reset_count > 0 { ConfirmVariant::Danger } else { ConfirmVariant::Default },
            icon: rsx! {
                TintedWorkflowIcon { color_slot: summary.workflow.color_slot }
            },
            message,
            confirm_label: t!("Start workflow"),
            confirm_icon: rsx! {
                Icon {
                    icon: PLAY,
                    size: 12.0,
                    class: "shrink-0",
                    "data-testid": "workflow-start-confirm-icon",
                }
            },
            test_id: "workflow-start-confirm",
            onconfirm: move |_| onconfirm.call(()),
            oncancel,
        }
    }
}

/// `onconfirm` hears whether the tasks that never started go with it.
#[component]
pub fn DeleteWorkflowDialog(
    summary: WorkflowSummary,
    onconfirm: EventHandler<bool>,
    oncancel: EventHandler<()>,
) -> Element {
    let mut delete_never_started = use_signal(|| false);
    let state = &summary.workflow.state;
    let is_draft = *state == WorkflowState::Draft;
    let is_paused = *state == WorkflowState::Paused;
    let task_count = count(summary.task_count);
    let never_started = if is_draft {
        0
    } else {
        count(summary.never_started_count)
    };
    let deletes_never_started = delete_never_started() && never_started > 0;
    let message = if is_draft {
        rsx! {
            p {
                if task_count > 0 {
                    {
                        t!(
                            "{taskCount, plural, one {Deletes its # planned task and the agent conversation. Nothing else changes.} other {Deletes its # planned tasks and the agent conversation. Nothing else changes.}}",
                            taskCount = task_count
                        )
                    }
                } else {
                    {t!("Deletes the agent conversation. Nothing else changes.")}
                }
            }
        }
    } else {
        let taken = if deletes_never_started {
            never_started
        } else {
            0
        };
        let unfinished = task_count - count(summary.done_count) - taken;
        rsx! {
            p {
                if deletes_never_started {
                    {
                        t!(
                            "{unfinished, plural, =0 {The agent conversation is deleted.} one {Its # other unfinished task stays where it is, as an ordinary task. The agent conversation is deleted.} other {Its # other unfinished tasks stay where they are, as ordinary tasks. The agent conversation is deleted.}}",
                            unfinished = unfinished
                        )
                    }
                } else {
                    {
                        t!(
                            "{unfinished, plural, =0 {Its tasks are done and stay where they are. The agent conversation is deleted.} one {Its # unfinished task stays where it is, as an ordinary task. The agent conversation is deleted.} other {Its # unfinished tasks stay where they are, as ordinary tasks. The agent conversation is deleted.}}",
                            unfinished = unfinished
                        )
                    }
                }
            }
            if is_paused && unfinished > 0 {
                p { class: "mt-2.5",
                    {
                        t!(
                            "{unfinished, plural, one {It stays paused until you resume it.} other {They stay paused until you resume them.}}",
                            unfinished = unfinished
                        )
                    }
                }
            }
            if never_started > 0 {
                label { class: "mt-2.5 flex items-center gap-2 cursor-pointer select-none",
                    input {
                        r#type: "checkbox",
                        checked: delete_never_started(),
                        onchange: move |event| delete_never_started.set(event.checked()),
                        class: "accent-accent rounded border-edge-input bg-surface",
                        "data-testid": "workflow-delete-never-started",
                    }
                    span {
                        {
                            t!(
                                "{neverStarted, plural, one {Also delete its # task that never started} other {Also delete its # tasks that never started}}",
                                neverStarted = never_started
                            )
                        }
                    }
                }
            }
        }
    };
    rsx! {
        ConfirmDialog {
            title: t!("Delete {workflowTitle}?", workflowTitle = summary.workflow.title),
            message,
            confirm_label: t!("Delete"),
            variant: ConfirmVariant::Danger,
            test_id: "workflow-delete-confirm",
            onconfirm: move |_| onconfirm.call(deletes_never_started),
            oncancel,
        }
    }
}

#[component]
pub fn RemoveTaskDialog(
    workflow: Workflow,
    task: WorkflowViewTask,
    onconfirm: EventHandler<()>,
    oncancel: EventHandler<()>,
) -> Element {
    let what_happens = if task.place == WorkflowTaskPlace::Planned {
        t!("It exists only in this workflow, so it is gone for good.")
    } else {
        t!("It stays where it is, as an ordinary task.")
    };
    rsx! {
        ConfirmDialog {
            title: t!(
                "Remove {label} from {workflowTitle}?", label = task_label(& task), workflowTitle = workflow
                .title
            ),
            icon: rsx! {
                TintedWorkflowIcon { color_slot: workflow.color_slot }
            },
            message: rsx! {
                p { {what_happens} }
            },
            confirm_label: t!("Remove"),
            test_id: "workflow-remove-confirm",
            onconfirm: move |_| onconfirm.call(()),
            oncancel,
        }
    }
}

#[component]
pub fn RenameWorkflowDialog(
    name: String,
    onrename: EventHandler<String>,
    oncancel: EventHandler<()>,
) -> Element {
    let mut value = use_signal(|| name.clone());
    let input = use_element_ref();
    let can_rename = !js::trim(&value.read()).is_empty();
    let submit = use_callback(move |()| {
        let trimmed = js::trim(&value.peek()).to_owned();
        if trimmed.is_empty() {
            return;
        }
        if trimmed == name {
            oncancel.call(());
        } else {
            onrename.call(trimmed);
        }
    });
    use_effect({
        let input = input.clone();
        move || {
            let Some(input) = input.get() else { return };
            page::focus(&input);
            if let Some(input) = input.dyn_ref::<HtmlInputElement>() {
                input.select();
            }
        }
    });
    rsx! {
        BaseDialog {
            title: rsx! {
                {t!("Rename workflow")}
            },
            icon: rsx! {
                Icon {
                    icon: PENCIL,
                    size: 16.0,
                    class: "text-fg-muted",
                    "data-testid": "workflow-rename-icon",
                }
            },
            onclose: oncancel,
            test_id: "workflow-rename-dialog",
            save: DialogSaveAction {
                onsave: submit,
                disabled: !can_rename,
            },
            footer: rsx! {
                div { class: "flex justify-end gap-3",
                    button {
                        r#type: "button",
                        onclick: move |_| oncancel.call(()),
                        class: "px-4 py-1.5 text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors",
                        "data-testid": "workflow-rename-cancel",
                        {t!("Cancel")}
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| submit.call(()),
                        disabled: !can_rename,
                        class: "px-4 py-1.5 text-xs rounded transition-colors bg-accent-emphasis enabled:hover:bg-accent text-accent-on disabled:opacity-40 disabled:cursor-not-allowed",
                        "data-testid": "workflow-rename-confirm",
                        {t!("Rename")}
                    }
                }
            },
            input {
                onmounted: move |event| input.keep(&event),
                r#type: "text",
                value: "{value}",
                maxlength: "120",
                oninput: move |event| value.set(event.value()),
                onkeydown: move |event| {
                    if event.key() == Key::Enter {
                        event.prevent_default();
                        submit.call(());
                    }
                },
                "aria-label": t!("Workflow name"),
                class: "w-full px-3 py-2 bg-surface-control border border-edge-input rounded text-sm text-fg-tertiary placeholder-fg-muted focus:outline-none focus:border-accent",
                "data-testid": "workflow-rename-input",
            }
        }
    }
}
