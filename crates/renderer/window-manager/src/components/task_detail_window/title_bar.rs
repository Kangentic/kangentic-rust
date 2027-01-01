//! The title bar while the edit form is up. Otherwise it is `TaskDetailHeader`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Task;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::controls::header_action_button::HeaderActionButton;
use kangentic_ui_common::dialogs::dialog_maximize::MaximizeToggleButton;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, COPY, PENCIL, WORKFLOW, X};
use kangentic_ui_pop_out::pop_out_window_controls::PopOutWindowControls;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_task_detail::task_detail_header::artifacts_header_button::TaskArtifactsButton;

const CLOSE_CLASS: &str = "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0";

/// A To Do task opens on its form, so what it waits for, its route and its artifacts are a click away here too.
#[component]
pub(super) fn EditTitleBar(
    task: Shared<Task>,
    artifacts_project_id: String,
    artifacts_shown: bool,
    ontoggleartifacts: EventHandler<()>,
    /// Whether the panel is open. `None` for a task in no workflow.
    workflow_open: Option<bool>,
    ontoggleworkflow: EventHandler<()>,
    is_maximized: bool,
    ontogglemaximized: EventHandler<()>,
    onclose: Callback<()>,
    pop_out_button: Option<Element>,
    owns_os_window: bool,
    copied: bool,
    oncopy: Callback<()>,
) -> Element {
    let is_mac = use_outside().is_mac();
    let display_id = task.display_id;
    let close_label = t!("Close window");
    rsx! {
        div { class: "flex items-center gap-3 px-4 py-3 min-w-0",
            Icon { icon: PENCIL, size: 14.0, class: "text-fg-muted flex-shrink-0" }
            h3 { class: "text-sm font-semibold text-fg flex items-center gap-2 min-w-0",
                span { class: "flex-shrink-0", {t!("Edit Task")} }
                Tooltip {
                    label: t!("Copy task ID"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            class: "flex items-center gap-1 text-sm font-mono text-fg-muted hover:text-fg-secondary transition-colors font-normal",
                            "data-testid": "task-display-id",
                            onclick: move |_| oncopy.call(()),
                            ..tip,
                            if copied {
                                Icon { icon: CHECK, size: 12.0, class: "text-green-400" }
                            } else {
                                Icon { icon: COPY, size: 12.0, class: "text-fg-disabled" }
                            }
                            "#"
                            "{display_id}"
                        }
                    },
                }
            }
            div { class: "flex-1" }
            TaskArtifactsButton {
                project_id: artifacts_project_id,
                task_id: task.id.clone(),
                open: artifacts_shown,
                ontoggle: ontoggleartifacts,
            }
            if let Some(is_open) = workflow_open {
                HeaderActionButton {
                    icon: WORKFLOW,
                    onclick: move |_| ontoggleworkflow.call(()),
                    active: is_open,
                    tip: if is_open { t!("Hide workflow") } else { t!("Show workflow") },
                    aria_label: t!("Toggle workflow"),
                    test_id: "workflow-toggle",
                }
            }
            // macOS draws the controls of a window of the system itself, at the other end.
            if !(owns_os_window && is_mac) {
                div {
                    class: "w-px h-5 bg-surface-hover flex-shrink-0",
                    "data-testid": "edit-titlebar-divider",
                }
            }
            if owns_os_window {
                PopOutWindowControls { on_close: onclose }
            } else {
                {pop_out_button}
                MaximizeToggleButton {
                    is_maximized,
                    ontoggle: ontogglemaximized,
                    test_id: "task-detail-maximize",
                }
                Tooltip {
                    label: close_label.clone(),
                    keys: "panel.close",
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onclose.call(()),
                            "data-testid": "task-detail-close",
                            "aria-label": close_label.clone(),
                            class: CLOSE_CLASS,
                            ..tip,
                            Icon { icon: X, size: 16.0 }
                        }
                    },
                }
            }
        }
    }
}
