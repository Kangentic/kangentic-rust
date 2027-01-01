//! The menu of a right click on a finished task's card.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Swimlane, SwimlaneRole, Task};
use kangentic_ui_common::page::{self, use_element_ref, use_escape, use_outside_press};
use kangentic_ui_kit::icon::{COPY, FOLDER_OPEN, GIT_COMPARE, MESSAGE_SQUARE, ROTATE_CCW, TRASH_2};
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_stores_board::{Rows, Shared};

use crate::board_page::{lane_role, use_board_page};
use crate::task_menus::task_context_menu::{
    COPY_ID_CLASS, DELETE_ROW_CLASS, MENU_ROW_CLASS, copy_task_id,
};
use kangentic_ui_common::overlays::context_menu_placement::Pointer;

#[component]
fn Row(icon: IconData, onclick: EventHandler<()>, test_id: &'static str, label: String) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onclick.call(()),
            class: MENU_ROW_CLASS,
            "data-testid": test_id,
            Icon { icon, size: 14.0, class: "text-fg-faint" }
            {label}
        }
    }
}

#[component]
pub fn ArchivedTaskContextMenu(
    position: Pointer,
    task: Shared<Task>,
    swimlanes: Rows<Swimlane>,
    onopen: EventHandler<()>,
    onviewconversation: EventHandler<()>,
    onshowchanges: EventHandler<()>,
    /// Hears the id of the column.
    onrestoreto: EventHandler<String>,
    ondelete: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let page = use_board_page();
    let menu = use_element_ref();
    use_outside_press(true, [&menu], move || onclose.call(()));
    use_escape(true, move |_| onclose.call(()));
    let restore_targets: Vec<&Shared<Swimlane>> = swimlanes
        .iter()
        .filter(|lane| {
            lane_role(lane) != Some(SwimlaneRole::Done) && !lane.is_archived && !lane.is_ghost
        })
        .collect();
    let (width, height) = page::window_size();
    let left = position.x.min(width - 200.0);
    let top = position.y.min(height - 300.0);
    let display_id = task.display_id;
    rsx! {
        div {
            class: "fixed z-50 bg-surface-raised border border-edge rounded-lg shadow-xl py-1 min-w-[180px] overlay-popover-in",
            left: "{left}px",
            top: "{top}px",
            transform_origin: "top left",
            "data-dismissable-layer": "true",
            onmounted: move |event| menu.keep(&event),
            button {
                r#type: "button",
                onclick: move |_| {
                    copy_task_id(&page, display_id);
                    onclose.call(());
                },
                class: COPY_ID_CLASS,
                "data-testid": "archived-context-copy-task-id",
                Icon { icon: COPY, size: 14.0 }
                {t!("Task #{displayId}", displayId = display_id.to_string())}
            }
            div { class: "border-t border-edge my-1" }
            Row {
                icon: FOLDER_OPEN,
                onclick: move |()| {
                    onopen.call(());
                    onclose.call(());
                },
                test_id: "archived-context-open-task",
                label: t!("Open", context: "Action"),
            }
            Row {
                icon: MESSAGE_SQUARE,
                onclick: move |()| {
                    onviewconversation.call(());
                    onclose.call(());
                },
                test_id: "archived-context-view-conversation",
                label: t!("View conversation"),
            }
            Row {
                icon: GIT_COMPARE,
                onclick: move |()| {
                    onshowchanges.call(());
                    onclose.call(());
                },
                test_id: "archived-context-show-changes",
                label: t!("Show changes"),
            }
            if !restore_targets.is_empty() {
                div { class: "border-t border-edge my-1" }
                div { class: "px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-faint flex items-center gap-1.5",
                    Icon { icon: ROTATE_CCW, size: 11.0 }
                    {t!("Restore to")}
                }
                for lane in restore_targets {
                    button {
                        key: "{lane.id}",
                        r#type: "button",
                        onclick: {
                            let lane_id = lane.id.clone();
                            move |_| {
                                onrestoreto.call(lane_id.clone());
                                onclose.call(());
                            }
                        },
                        class: MENU_ROW_CLASS,
                        "data-testid": "archived-context-restore-to",
                        div {
                            class: "w-2 h-2 rounded-full flex-shrink-0",
                            background_color: lane.color.clone(),
                        }
                        {lane.name.clone()}
                    }
                }
            }
            div { class: "border-t border-edge my-1" }
            button {
                r#type: "button",
                onclick: move |_| {
                    ondelete.call(());
                    onclose.call(());
                },
                class: DELETE_ROW_CLASS,
                "data-testid": "archived-context-delete-task",
                Icon { icon: TRASH_2, size: 14.0 }
                {t!("Delete")}
            }
        }
    }
}
