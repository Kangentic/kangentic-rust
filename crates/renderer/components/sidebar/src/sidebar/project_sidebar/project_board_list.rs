//! The rows of a project's boards, one step in from its own row (`ProjectBoardList.tsx` of 0.77.0).
//!
//! They have a drag area of their own. So a board is never dropped on another project, and a dragged project never lands
//! between two boards.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_types::ProjectBoardSummary;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{
    CollisionInput, Direction, DragArea, DragEvent, DragId, DragItemOptions, DragOverlay,
    SortableList, use_drag_item,
};
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;

use super::sidebar_drag_ghost::BoardDragGhost;
use super::sidebar_rename_input::SidebarRenameInput;
use super::sidebar_row::{
    SIDEBAR_ROW_CLASS, activate_row_on_key, board_name_class, board_row_indent,
};
use super::sidebar_row_menu_button::SidebarRowMenuButton;
use super::use_sidebar_row_counts::BoardCounts;

#[component]
pub fn ProjectBoardList(
    project_id: String,
    boards: Vec<ProjectBoardSummary>,
    /// The board on the screen. `None` when this project is not the open one.
    open_board_id: Option<String>,
    is_grouped: bool,
    renaming_board_id: Option<String>,
    /// Gets the board's id.
    onselect: EventHandler<String>,
    /// Gets the board's id. Where to open the menu is where the event was.
    onmenu: EventHandler<(MouseEvent, String)>,
    /// Gets the board's id and its new name.
    onrename: EventHandler<(String, String)>,
    oncancelrename: EventHandler<()>,
    /// Gets all boards of the project in their new order.
    onreorder: EventHandler<Vec<String>>,
) -> Element {
    let ids: Vec<String> = boards.iter().map(|board| board.id.clone()).collect();
    let items: Vec<DragId> = ids.iter().map(|id| DragId::from(id.as_str())).collect();
    let drop_board = move |event: DragEvent| {
        if let Some(over) = &event.over
            && let Some(order) = order_after_drop(&ids, &event.active.id, &over.id)
        {
            onreorder.call(order);
        }
    };
    let held = {
        let (boards, project_id) = (boards.clone(), project_id.clone());
        let open_board_id = open_board_id.clone();
        use_callback(move |id: DragId| {
            let Some(board) = boards.iter().find(|board| *board.id == *id) else {
                return VNode::empty();
            };
            rsx! {
                BoardDragGhost {
                    project_id: project_id.clone(),
                    board_id: board.id.clone(),
                    name: board_name_of(board),
                    is_active: open_board_id.as_ref() == Some(&board.id),
                    is_grouped,
                }
            }
        })
    };
    rsx! {
        DragArea {
            collision: |input: CollisionInput| closest_center(&input),
            press_distance: DRAG_START_DISTANCE_PX,
            by_keyboard: false,
            on_end: drop_board,
            SortableList { items, direction: Direction::Vertical,
                div { "data-testid": "project-boards-{project_id}",
                    for board in boards {
                        BoardListItem {
                            key: "{board.id}",
                            project_id: project_id.clone(),
                            name: board_name_of(&board),
                            is_active: open_board_id.as_ref() == Some(&board.id),
                            is_renaming: renaming_board_id.as_ref() == Some(&board.id),
                            is_grouped,
                            board_id: board.id,
                            onselect,
                            onmenu,
                            onrename,
                            oncancelrename,
                        }
                    }
                }
            }
            DragOverlay { content: held }
        }
    }
}

/// All ids with the dropped one in the place of the one under it. `None` when nothing moves.
fn order_after_drop(ids: &[String], dropped: &str, over: &str) -> Option<Vec<String>> {
    let place = |wanted: &str| ids.iter().position(|id| id == wanted);
    let (from, to) = (place(dropped)?, place(over)?);
    (from != to).then(|| array_move(ids, from, to))
}

#[component]
fn BoardListItem(
    project_id: String,
    board_id: String,
    #[props(into)] name: String,
    is_active: bool,
    is_grouped: bool,
    is_renaming: bool,
    onselect: EventHandler<String>,
    onmenu: EventHandler<(MouseEvent, String)>,
    onrename: EventHandler<(String, String)>,
    oncancelrename: EventHandler<()>,
) -> Element {
    let item = use_drag_item(DragItemOptions::sortable(board_id.as_str()));
    // No key picks a board up, and the row has a use of its own for Enter and Space.
    let mut whole = item.whole();
    whole.retain(|attribute| attribute.name != "onkeydown");
    let indent = board_row_indent(is_grouped);
    let look = if is_active {
        "bg-surface-hover text-fg"
    } else {
        "text-fg-muted hover:bg-surface-hover/50 hover:text-fg-tertiary"
    };
    let (clicked, keyed, renamed) = (board_id.clone(), board_id.clone(), board_id.clone());
    let (pressed, opened) = (board_id.clone(), board_id.clone());
    rsx! {
        div {
            onclick: move |_| onselect.call(clicked.clone()),
            onkeydown: move |event| activate_row_on_key(&event, || onselect.call(keyed.clone())),
            oncontextmenu: move |event| onmenu.call((event, pressed.clone())),
            "data-testid": "board-row-{board_id}",
            "data-active": if is_active { "true" } else { "false" },
            class: "group {SIDEBAR_ROW_CLASS} transition-colors cursor-pointer outline-none {indent} {look}",
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            ..whole,
            div { class: "flex items-center gap-2 min-w-0",
                if is_renaming {
                    SidebarRenameInput {
                        name: name.clone(),
                        text_class: "text-sm",
                        onrename: move |name| onrename.call((renamed.clone(), name)),
                        oncancel: oncancelrename,
                    }
                } else {
                    span { class: "flex flex-1 min-w-0 items-center gap-1.5",
                        span {
                            class: "truncate min-w-0 select-none {board_name_class(is_active)}",
                            "data-testid": "board-name-{board_id}",
                            {name.clone()}
                        }
                    }
                }
                BoardCounts { project_id, board_id: board_id.clone() }
                SidebarRowMenuButton {
                    is_selected: is_active,
                    label: t!("Open menu for {boardName}", boardName = &name),
                    test_id: "board-menu-{board_id}",
                    onopen: move |event| onmenu.call((event, opened.clone())),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::order_after_drop;

    #[test]
    fn a_dropped_board_takes_the_place_of_the_one_under_it() {
        let ids = ["a", "b", "c"].map(str::to_owned);
        let order = |dropped, over| order_after_drop(&ids, dropped, over).map(|ids| ids.join(""));
        assert_eq!(order("a", "c").as_deref(), Some("bca"));
        assert_eq!(order("c", "a").as_deref(), Some("cab"));
        assert_eq!(order("b", "b"), None);
        // A board that went while it was held.
        assert_eq!(order("gone", "a"), None);
        assert_eq!(order("a", "gone"), None);
    }
}
