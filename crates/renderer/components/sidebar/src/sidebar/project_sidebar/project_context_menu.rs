use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FOLDER, FOLDER_OPEN, FOLDER_TREE, PENCIL, SETTINGS, TRASH_2};
use kangentic_ui_stores::Shared;

use super::menu::{DELETE_CLASS, ITEM_CLASS, MENU_CLASS, MenuPosition, use_menu_that_closes};
use super::sidebar_project_order::group_of;

/// What can be done with a project.
#[component]
pub fn ProjectContextMenu(
    position: MenuPosition,
    project: Shared<Project>,
    groups: Vec<Shared<ProjectGroup>>,
    onrename: EventHandler<Shared<Project>>,
    onopeninexplorer: EventHandler<Shared<Project>>,
    onopensettings: EventHandler<Shared<Project>>,
    ondelete: EventHandler<Shared<Project>>,
    /// Gets the project's id and the group's.
    onmovetogroup: EventHandler<(String, String)>,
    /// Gets the project's id.
    onremovefromgroup: EventHandler<String>,
    onclose: EventHandler<()>,
) -> Element {
    let menu = use_menu_that_closes(onclose);
    let place = position.in_window(300.0);
    let is_grouped = group_of(&project).is_some();
    let available_groups: Vec<Shared<ProjectGroup>> = groups
        .into_iter()
        .filter(|group| project.group_id.as_ref() != Some(&group.id))
        .collect();
    let project_id = project.id.clone();
    let choose = move |chosen: EventHandler<Shared<Project>>| {
        let project = project.clone();
        move |_: MouseEvent| {
            chosen.call(project.clone());
            onclose.call(());
        }
    };
    rsx! {
        div {
            onmounted: move |event| menu.keep(&event),
            "data-dismissable-layer": "true",
            class: MENU_CLASS,
            left: "{place.x}px",
            top: "{place.y}px",
            transform_origin: "top left",
            button { onclick: choose(onrename), class: ITEM_CLASS,
                Icon { icon: PENCIL, size: 14.0, class: "text-fg-faint" }
                {t!("Rename")}
            }
            button { onclick: choose(onopeninexplorer), class: ITEM_CLASS,
                Icon { icon: FOLDER_OPEN, size: 14.0, class: "text-fg-faint" }
                {t!("Open in Explorer")}
            }
            button { onclick: choose(onopensettings), class: ITEM_CLASS,
                Icon { icon: SETTINGS, size: 14.0, class: "text-fg-faint" }
                {t!("Project Settings")}
            }
            div { class: "border-t border-edge my-1" }
            button { onclick: choose(ondelete), class: DELETE_CLASS,
                Icon { icon: TRASH_2, size: 14.0 }
                {t!("Delete")}
            }
            if !available_groups.is_empty() || is_grouped {
                div { class: "border-t border-edge my-1" }
                if !available_groups.is_empty() {
                    div { class: "px-3 py-1 text-xs text-fg-disabled", {t!("Move to")} }
                    for group in available_groups.clone() {
                        button {
                            key: "{group.id}",
                            onclick: {
                                let ids = (project_id.clone(), group.id.clone());
                                move |_| {
                                    onmovetogroup.call(ids.clone());
                                    onclose.call(());
                                }
                            },
                            class: ITEM_CLASS,
                            Icon { icon: FOLDER_TREE, size: 14.0, class: "text-fg-faint" }
                            {group.name.clone()}
                        }
                    }
                }
                if is_grouped {
                    if !available_groups.is_empty() {
                        div { class: "border-t border-edge my-1" }
                    }
                    button {
                        onclick: move |_| {
                            onremovefromgroup.call(project_id.clone());
                            onclose.call(());
                        },
                        class: ITEM_CLASS,
                        Icon { icon: FOLDER, size: 14.0, class: "text-fg-faint" }
                        {t!("Remove from group")}
                    }
                }
            }
        }
    }
}
