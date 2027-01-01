//! What goes with the pointer during a drag: the row as it was, with its name and its counts in their places and without the
//! controls. It takes no click.

use dioxus::prelude::*;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_stores::Shared;

use super::group_header::{GROUP_NAME_CLASS, GroupCounts};
use super::project_list_item::ProjectCounts;
use super::sidebar_row::{project_name_class, project_row_indent};

#[component]
pub fn ProjectDragGhost(project: Shared<Project>, is_active: bool, is_grouped: bool) -> Element {
    let look = if is_active {
        "bg-surface-hover text-fg"
    } else {
        "bg-surface-raised text-fg-muted"
    };
    let indent = project_row_indent(is_grouped);
    rsx! {
        div {
            "aria-hidden": "true",
            "data-testid": "sidebar-drag-ghost",
            class: "pointer-events-none rounded-md py-2 pr-1 text-left text-sm shadow-lg ring-1 ring-edge mx-1 {indent} {look}",
            div { class: "flex min-w-0 items-center gap-2",
                span { class: "min-w-0 flex-1 truncate {project_name_class(is_active)}", {project.name.clone()} }
                ProjectCounts { project, onopencommandterminals: |_| {} }
                // The room of the menu's button, so that the counts stay where the row has them.
                span { class: "-ml-1 h-[22px] w-[22px] flex-shrink-0" }
            }
        }
    }
}

/// The header of a dragged group, with its counts while it is folded.
#[component]
pub fn GroupDragGhost(
    group: Shared<ProjectGroup>,
    projects: Vec<Shared<Project>>,
    is_expanded: bool,
) -> Element {
    rsx! {
        div {
            "aria-hidden": "true",
            "data-testid": "sidebar-drag-ghost",
            class: "sidebar-group-row pointer-events-none flex items-center gap-1.5 py-2 pl-[5px] pr-3 shadow-lg ring-1 ring-edge",
            // The room of the chevron, and below that of the menu's button, so that nothing moves.
            span { class: "-mr-0.5 h-[18px] w-[18px] flex-shrink-0" }
            span { class: "min-w-0 flex-1 truncate text-fg {GROUP_NAME_CLASS}", {group.name.clone()} }
            if !is_expanded {
                GroupCounts { group_name: group.name.clone(), projects, onopencommandterminals: |_| {} }
            }
            span { class: "h-[22px] w-[22px] flex-shrink-0" }
        }
    }
}
