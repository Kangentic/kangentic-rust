use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Swimlane;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{EYE, ROTATE_CCW, TRASH_2};
use kangentic_ui_stores_board::Rows;

use crate::completed_tasks::restore_popover::RestorePopover;

/// The buttons of one row: open the task, put it back on the board, delete it.
#[component]
pub fn RowActions(
    task_id: String,
    swimlanes: Rows<Swimlane>,
    /// The task whose menu of columns is open.
    restore_popover_id: Option<String>,
    ontogglerestore: Callback<String>,
    oncloserestore: Callback<()>,
    /// Hears the id of the task and that of the column.
    onrestore: Callback<(String, String)>,
    ondelete: Callback<String>,
    onviewdetail: Callback<String>,
) -> Element {
    let view_details_label = t!("View details");
    let restore_to_board_label = t!("Restore to board");
    let delete_task_label = t!("Delete task");
    let restore_button = use_element_ref();
    let trigger = restore_button.clone();
    let is_open = restore_popover_id.as_ref() == Some(&task_id);
    let (viewed, toggled, restored, deleted) = (task_id.clone(), task_id.clone(), task_id.clone(), task_id);
    rsx! {
        div {
            class: "flex items-center justify-end gap-1.5 relative",
            onclick: move |event| page::stop(&event),
            Tooltip {
                label: view_details_label.clone(),
                draw: move |tip: Vec<Attribute>| {
                    let task_id = viewed.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onviewdetail.call(task_id.clone()),
                            class: "p-2 text-fg-disabled hover:text-fg-muted hover:bg-surface-hover/40 rounded transition-colors",
                            "aria-label": view_details_label.clone(),
                            "data-testid": "view-task-btn",
                            ..tip,
                            Icon { icon: EYE, size: 16.0 }
                        }
                    }
                },
            }
            div { class: "relative",
                // Shut while its own menu of columns is open.
                Tooltip {
                    label: restore_to_board_label.clone(),
                    enabled: !is_open,
                    draw: move |tip: Vec<Attribute>| {
                        let (task_id, button) = (toggled.clone(), restore_button.clone());
                        rsx! {
                            button {
                                onmounted: move |event| button.keep(&event),
                                r#type: "button",
                                onclick: move |_| ontogglerestore.call(task_id.clone()),
                                class: "p-2 text-fg-disabled hover:text-fg-muted hover:bg-surface-hover/40 rounded transition-colors",
                                "aria-label": restore_to_board_label.clone(),
                                "data-testid": "restore-task-btn",
                                ..tip,
                                Icon { icon: ROTATE_CCW, size: 16.0 }
                            }
                        }
                    },
                }
                if is_open {
                    RestorePopover {
                        trigger,
                        swimlanes,
                        onselect: move |swimlane_id| onrestore.call((restored.clone(), swimlane_id)),
                        onclose: move |()| oncloserestore.call(()),
                    }
                }
            }
            Tooltip {
                label: delete_task_label.clone(),
                draw: move |tip: Vec<Attribute>| {
                    let task_id = deleted.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| ondelete.call(task_id.clone()),
                            class: "p-2 text-fg-disabled hover:text-red-400 hover:bg-surface-hover/40 rounded transition-colors",
                            "aria-label": delete_task_label.clone(),
                            "data-testid": "delete-task-btn",
                            ..tip,
                            Icon { icon: TRASH_2, size: 16.0 }
                        }
                    }
                },
            }
        }
    }
}
