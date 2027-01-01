use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_kit::icon::{
    ARROW_DOWN, ARROW_UP, FOLDER, FOLDER_OPEN, FOLDER_TREE, PENCIL, SETTINGS, SETTINGS_2, TRASH_2,
};
use kangentic_ui_stores::Shared;

use super::sidebar_menu::{
    MenuPoint, SidebarMenu, SidebarMenuDivider, SidebarMenuFlyout, SidebarMenuItem,
};
use super::sidebar_project_order::{MoveStep, group_of};

/// What can be done with a project.
#[component]
pub fn ProjectContextMenu(
    position: MenuPoint,
    project: Shared<Project>,
    groups: Vec<Shared<ProjectGroup>>,
    is_first: bool,
    is_last: bool,
    onrename: EventHandler<()>,
    oneditcolumns: EventHandler<()>,
    onopensettings: EventHandler<()>,
    onopeninexplorer: EventHandler<()>,
    onmove: EventHandler<MoveStep>,
    /// Gets the group's id. `None` takes the project out of its group.
    onmovetogroup: EventHandler<Option<String>>,
    ondelete: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let other_groups: Vec<Shared<ProjectGroup>> = groups
        .into_iter()
        .filter(|group| project.group_id.as_ref() != Some(&group.id))
        .collect();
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
    let close_then_group = move |group_id: Option<String>| {
        move |()| {
            onclose.call(());
            onmovetogroup.call(group_id.clone());
        }
    };
    rsx! {
        SidebarMenu { position, onclose, test_id: "project-context-menu",
            SidebarMenuItem { icon: PENCIL, label: t!("Rename"), onselect: close_then(onrename) }
            SidebarMenuItem { icon: SETTINGS_2, label: t!("Edit columns"), onselect: close_then(oneditcolumns) }
            SidebarMenuItem { icon: SETTINGS, label: t!("Project settings"), onselect: close_then(onopensettings) }
            SidebarMenuItem { icon: FOLDER_OPEN, label: t!("Open in Explorer"), onselect: close_then(onopeninexplorer) }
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
            if !other_groups.is_empty() {
                SidebarMenuFlyout { icon: FOLDER_TREE, label: t!("Move to group"), test_id: "project-move-to-group",
                    for group in other_groups {
                        SidebarMenuItem {
                            key: "{group.id}",
                            icon: FOLDER_TREE,
                            label: group.name.clone(),
                            onselect: close_then_group(Some(group.id.clone())),
                        }
                    }
                }
            }
            if group_of(&project).is_some() {
                SidebarMenuItem {
                    icon: FOLDER,
                    label: t!("Remove from group"),
                    onselect: close_then_group(None),
                }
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
