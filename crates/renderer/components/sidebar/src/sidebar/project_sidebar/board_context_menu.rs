use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::icon::{
    ARROW_DOWN, ARROW_UP, COPY_PLUS, FOLDER_OPEN, PENCIL, SETTINGS_2, TRASH_2,
};

use super::sidebar_menu::{MenuPoint, SidebarMenu, SidebarMenuDivider, SidebarMenuItem};
use super::sidebar_project_order::MoveStep;

/// What can be done with one board of a project that has several (`BoardContextMenu.tsx` of 0.77.0).
#[component]
pub fn BoardContextMenu(
    position: MenuPoint,
    is_first: bool,
    is_last: bool,
    onrename: EventHandler<()>,
    oneditcolumns: EventHandler<()>,
    onopeninexplorer: EventHandler<()>,
    onduplicate: EventHandler<()>,
    onmove: EventHandler<MoveStep>,
    ondelete: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let close_then = move |action: EventHandler<()>| {
        move |()| {
            onclose.call(());
            action.call(());
        }
    };
    let close_then_move = move |step: MoveStep| {
        move |()| {
            onclose.call(());
            onmove.call(step);
        }
    };
    rsx! {
        SidebarMenu { position, onclose, test_id: "board-context-menu",
            SidebarMenuItem { icon: PENCIL, label: t!("Rename"), onselect: close_then(onrename) }
            SidebarMenuItem { icon: SETTINGS_2, label: t!("Edit columns"), onselect: close_then(oneditcolumns) }
            SidebarMenuItem { icon: FOLDER_OPEN, label: t!("Open in Explorer"), onselect: close_then(onopeninexplorer) }
            SidebarMenuDivider {}
            SidebarMenuItem { icon: COPY_PLUS, label: t!("Duplicate board"), onselect: close_then(onduplicate) }
            SidebarMenuDivider {}
            SidebarMenuItem {
                icon: ARROW_UP,
                label: t!("Move up"),
                disabled: is_first,
                onselect: close_then_move(MoveStep::Up),
            }
            SidebarMenuItem {
                icon: ARROW_DOWN,
                label: t!("Move down"),
                disabled: is_last,
                onselect: close_then_move(MoveStep::Down),
            }
            SidebarMenuDivider {}
            SidebarMenuItem {
                icon: TRASH_2,
                label: t!("Delete"),
                danger: true,
                onselect: close_then(ondelete),
            }
        }
    }
}
