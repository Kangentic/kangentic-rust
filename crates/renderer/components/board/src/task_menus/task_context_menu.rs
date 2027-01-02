//! The menu of a right click on a task's card.

use std::collections::HashMap;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{BoardName, Number, Swimlane, SwimlaneRole, Task};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::menu_flyout::use_press_outside_menu;
use kangentic_ui_common::overlays::move_to_rows::{MOVE_HEADER_CLASS, MoveToRows};
use kangentic_ui_common::page::{self, use_element_ref, use_escape};
use kangentic_ui_kit::icon::{
    ARCHIVE, BAN, CIRCLE_PAUSE, CIRCLE_PLAY, COLUMNS_3_COG, COPY, GIT_COMPARE, INBOX, PENCIL,
    TRASH_2, WORKFLOW,
};
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::board::{board_id_of_lane, move_targets_of};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{Rows, Shared};
use kangentic_ui_utils_text::tasks::session_toggle::{
    SessionToggleDirection, SessionToggleRow, SessionToggleState,
};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::board_page::{BoardPage, lane_role, use_board_page};
use kangentic_ui_common::overlays::context_menu_placement::{
    MenuPlacement, MenuSize, Pointer, place_context_menu,
};

const LIVE_ROW_CLASS: &str = "w-full px-3 py-1.5 text-sm text-left flex items-center gap-2 text-fg-secondary hover:bg-surface-hover/40";
const DISABLED_ROW_CLASS: &str = "w-full px-3 py-1.5 text-sm text-left flex items-center gap-2 text-fg-secondary opacity-40 cursor-not-allowed";
pub(crate) const MENU_ROW_CLASS: &str = "w-full px-3 py-1.5 text-sm text-fg-secondary text-left hover:bg-surface-hover/40 flex items-center gap-2";
pub(crate) const COPY_ID_CLASS: &str = "w-full px-3 py-1.5 text-sm font-mono text-fg-faint hover:text-fg-secondary transition-colors flex items-center gap-2 cursor-pointer";
pub(crate) const DELETE_ROW_CLASS: &str =
    "w-full px-3 py-1.5 text-sm text-red-400 text-left hover:bg-red-400/10 flex items-center gap-2";

/// Puts "Task #12" on the clipboard and says so.
pub(crate) fn copy_task_id(page: &BoardPage, display_id: Number) {
    if let Some(window) = page::window() {
        // The original waits for no answer either.
        let _ = window
            .navigator()
            .clipboard()
            .write_text(&format!("Task #{display_id}"));
    }
    page.toasts.add_toast(NewToast::timed(
        ToastVariant::Info,
        t!("Task ID copied"),
        format!("#{display_id}"),
    ));
}

fn session_state_name(state: SessionToggleState) -> &'static str {
    match state {
        SessionToggleState::Active => "active",
        SessionToggleState::Queued => "queued",
        SessionToggleState::Suspended => "suspended",
    }
}

/// The row that pauses or resumes a task's session.
#[derive(Clone, PartialEq)]
pub struct MenuSessionToggle {
    pub row: SessionToggleRow,
    pub ontoggle: EventHandler<SessionToggleDirection>,
}

/// A row that says why it does nothing, when it does nothing.
#[component]
fn RefusableRow(
    refusal: Option<String>,
    onclick: EventHandler<()>,
    test_id: &'static str,
    #[props(default)] session_state: Option<&'static str>,
    children: Element,
) -> Element {
    let is_refused = refusal.as_ref().is_some_and(|refusal| !refusal.is_empty());
    rsx! {
        Tooltip {
            label: refusal.unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| {
                        if !is_refused {
                            onclick.call(());
                        }
                    },
                    aria_disabled: if is_refused { "true" },
                    class: if is_refused { DISABLED_ROW_CLASS } else { LIVE_ROW_CLASS },
                    "data-testid": test_id,
                    "data-session-state": session_state,
                    ..tip,
                    {children.clone()}
                }
            },
        }
    }
}

#[component]
fn RowIcon(icon: IconData) -> Element {
    rsx! {
        Icon { icon, size: 14.0, class: "text-fg-faint" }
    }
}

#[component]
pub fn TaskContextMenu(
    position: Pointer,
    task: Shared<Task>,
    /// Every column of the task's project, on whatever board.
    swimlanes: Rows<Swimlane>,
    /// The boards of that project.
    boards: Vec<BoardName>,
    onedit: EventHandler<()>,
    onshowchanges: EventHandler<()>,
    /// Hears the id of the column.
    onmoveto: EventHandler<String>,
    onsendtobacklog: EventHandler<()>,
    onarchive: EventHandler<()>,
    ondelete: EventHandler<()>,
    onclose: EventHandler<()>,
    /// A row for where the menu is shown, such as one that opens the task's workflow.
    navigation_item: Option<Element>,
    /// Why the task may not go to a column.
    move_refusal: Option<Callback<String, Option<String>>>,
    /// Why the task may not leave the board.
    send_away_refusal: Option<String>,
    onnewworkflow: Option<EventHandler<()>>,
    ontoggleautomations: Option<EventHandler<()>>,
    session_toggle: Option<MenuSessionToggle>,
    #[props(default = "task-context-menu")] test_id: &'static str,
) -> Element {
    let page = use_board_page();
    let menu = use_element_ref();
    use_press_outside_menu(true, [&menu], move || onclose.call(()));
    use_escape(true, move |_| onclose.call(()));
    let mut placement = use_signal(|| MenuPlacement {
        left: position.x,
        top: position.y,
        max_height: None,
    });
    let placed = menu.clone();
    use_effect_on(position, move |position| {
        let element = placed
            .get()
            .and_then(|menu| menu.dyn_into::<HtmlElement>().ok());
        let Some(element) = element else {
            return;
        };
        let border_height = element.offset_height() - element.client_height();
        let (width, height) = page::window_size();
        placement.set(place_context_menu(
            *position,
            MenuSize {
                width: f64::from(element.offset_width()),
                height: f64::from(element.scroll_height() + border_height),
            },
            MenuSize { width, height },
        ));
    });
    let own_board = board_id_of_lane(&swimlanes, &task.swimlane_id);
    let targets = move_targets_of(&swimlanes, &boards, own_board, |lane| {
        // Archive is the row for the Done of the task's own board.
        let is_other_done = lane_role(lane) == Some(SwimlaneRole::Done)
            && own_board.is_some_and(|own_board| lane.board_id != own_board);
        lane.id != task.swimlane_id && !lane.is_ghost && (!lane.is_archived || is_other_done)
    });
    let refusals: HashMap<String, String> = move_refusal
        .into_iter()
        .flat_map(|refusal| {
            let refused =
                |lane: &Shared<Swimlane>| Some((lane.id.clone(), refusal.call(lane.id.clone())?));
            targets.lanes().filter_map(refused).collect::<Vec<_>>()
        })
        .collect();
    let display_id = task.display_id;
    let automations_disabled = task.automations_disabled;
    let has_worktree = task
        .worktree_path
        .as_ref()
        .is_some_and(|path| !path.is_empty());
    let MenuPlacement {
        left,
        top,
        max_height,
    } = placement();
    let max_height = max_height.map(|height| format!("{height}px"));
    rsx! {
        div {
            class: "fixed z-50 bg-surface-raised border border-edge rounded-lg shadow-xl py-1 min-w-[180px] overlay-popover-in",
            left: "{left}px",
            top: "{top}px",
            overflow_y: if max_height.is_some() { "auto" },
            max_height,
            transform_origin: "top left",
            "data-dismissable-layer": "true",
            "data-testid": test_id,
            onmounted: move |event| menu.keep(&event),
            button {
                r#type: "button",
                onclick: move |_| {
                    copy_task_id(&page, display_id);
                    onclose.call(());
                },
                class: COPY_ID_CLASS,
                "data-testid": "context-copy-task-id",
                Icon { icon: COPY, size: 14.0 }
                {t!("Task #{displayId}", displayId = display_id.to_string())}
            }
            div { class: "border-t border-edge my-1" }
            button {
                r#type: "button",
                onclick: move |_| {
                    onedit.call(());
                    onclose.call(());
                },
                class: MENU_ROW_CLASS,
                "data-testid": "context-edit-task",
                RowIcon { icon: PENCIL }
                {t!("Edit")}
            }
            if has_worktree {
                button {
                    r#type: "button",
                    onclick: move |_| {
                        onshowchanges.call(());
                        onclose.call(());
                    },
                    class: MENU_ROW_CLASS,
                    "data-testid": "context-show-changes",
                    RowIcon { icon: GIT_COMPARE }
                    {t!("Show changes")}
                }
            }
            if let Some(MenuSessionToggle { row, ontoggle }) = session_toggle {
                RefusableRow {
                    refusal: row.refusal.clone(),
                    onclick: move |()| {
                        ontoggle.call(row.direction);
                        onclose.call(());
                    },
                    test_id: "context-toggle-session",
                    session_state: session_state_name(row.session_state),
                    if row.direction == SessionToggleDirection::Pause {
                        RowIcon { icon: CIRCLE_PAUSE }
                        {t!("Pause session")}
                    } else {
                        RowIcon { icon: CIRCLE_PLAY }
                        {t!("Resume session")}
                    }
                }
            }
            if let Some(ontoggleautomations) = ontoggleautomations {
                button {
                    r#type: "button",
                    onclick: move |_| {
                        ontoggleautomations.call(());
                        onclose.call(());
                    },
                    class: LIVE_ROW_CLASS,
                    "data-testid": "context-toggle-automations",
                    "data-automations-disabled": if automations_disabled { "true" } else { "false" },
                    if automations_disabled {
                        RowIcon { icon: COLUMNS_3_COG }
                        {t!("Resume automations")}
                    } else {
                        RowIcon { icon: BAN }
                        {t!("Pause automations")}
                    }
                }
            }
            {navigation_item}
            if let Some(onnewworkflow) = onnewworkflow {
                button {
                    r#type: "button",
                    onclick: move |_| {
                        onnewworkflow.call(());
                        onclose.call(());
                    },
                    class: LIVE_ROW_CLASS,
                    "data-testid": "context-new-workflow",
                    RowIcon { icon: WORKFLOW }
                    {t!("New workflow")}
                }
            }
            if !targets.is_empty() {
                div { class: "border-t border-edge my-1" }
                if !targets.own.is_empty() {
                    div { class: MOVE_HEADER_CLASS, {t!("Move to")} }
                }
                MoveToRows {
                    targets,
                    refusals,
                    onpick: move |lane_id| {
                        onmoveto.call(lane_id);
                        onclose.call(());
                    },
                    row_test_id: "context-move-to",
                }
            }
            div { class: "border-t border-edge my-1" }
            RefusableRow {
                refusal: send_away_refusal.clone(),
                onclick: move |()| onsendtobacklog.call(()),
                test_id: "context-send-to-backlog",
                RowIcon { icon: INBOX }
                {t!("Backlog", context: "Action")}
            }
            RefusableRow {
                refusal: send_away_refusal,
                onclick: move |()| {
                    onarchive.call(());
                    onclose.call(());
                },
                test_id: "context-archive-task",
                RowIcon { icon: ARCHIVE }
                {t!("Archive")}
            }
            button {
                r#type: "button",
                onclick: move |_| {
                    ondelete.call(());
                    onclose.call(());
                },
                class: DELETE_ROW_CLASS,
                "data-testid": "context-delete-task",
                Icon { icon: TRASH_2, size: 14.0 }
                {t!("Delete")}
            }
        }
    }
}
