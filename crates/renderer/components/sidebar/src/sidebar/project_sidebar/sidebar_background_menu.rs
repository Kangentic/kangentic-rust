use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::icon::{FOLDER_PLUS, FOLDER_TREE, SQUARE_KANBAN};

use super::add_board_label::AddBoardLabel;
use super::sidebar_menu::{MenuPoint, SidebarMenu, SidebarMenuItem};

/// The menu of the empty part of the list. It has the footer menu's items, in the same order.
#[component]
pub fn SidebarBackgroundMenu(
    position: MenuPoint,
    /// The open project, which a new board goes to.
    open_project_name: Option<String>,
    onaddgroup: EventHandler<()>,
    onaddproject: EventHandler<()>,
    onaddboard: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let close_then = move |action: EventHandler<()>| {
        move |()| {
            onclose.call(());
            action.call(());
        }
    };
    rsx! {
        SidebarMenu { position, onclose, test_id: "sidebar-background-menu",
            SidebarMenuItem {
                icon: FOLDER_TREE,
                label: t!("Add group"),
                onselect: close_then(onaddgroup),
                test_id: "sidebar-background-new-group",
            }
            SidebarMenuItem {
                icon: FOLDER_PLUS,
                label: t!("Add project"),
                onselect: close_then(onaddproject),
                test_id: "sidebar-background-add-project",
            }
            SidebarMenuItem {
                icon: SQUARE_KANBAN,
                disabled: open_project_name.is_none(),
                disabled_reason: t!("Open a project first"),
                onselect: close_then(onaddboard),
                test_id: "sidebar-background-add-board",
                AddBoardLabel { project_name: open_project_name }
            }
        }
    }
}
