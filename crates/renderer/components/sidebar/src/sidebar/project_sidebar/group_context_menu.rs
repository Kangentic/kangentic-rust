use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::icon::{ARROW_DOWN, ARROW_UP, FOLDER_PLUS, PENCIL, TRASH_2};

use super::sidebar_menu::{MenuPoint, SidebarMenu, SidebarMenuDivider, SidebarMenuItem};
use super::sidebar_project_order::MoveStep;

/// What can be done with a group.
#[component]
pub fn GroupContextMenu(
    position: MenuPoint,
    is_first: bool,
    is_last: bool,
    onrename: EventHandler<()>,
    onaddproject: EventHandler<()>,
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
        SidebarMenu { position, onclose, test_id: "group-context-menu",
            SidebarMenuItem { icon: PENCIL, label: t!("Rename"), onselect: close_then(onrename) }
            SidebarMenuDivider {}
            SidebarMenuItem { icon: FOLDER_PLUS, label: t!("Add project"), onselect: close_then(onaddproject) }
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
