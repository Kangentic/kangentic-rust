use dioxus::prelude::*;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_kit::drag::{DragItemOptions, use_drag_item};
use kangentic_ui_stores::Shared;

use super::group_header::GroupHeader;
use super::sidebar_drop::group_block_id;

/// A group's header with its projects under it. A drag moves them together, and only the header starts it. The properties are
/// the header's, and `children` are the rows, or nothing while the group is folded or empty.
#[component]
pub fn SidebarGroupBlock(
    group: Shared<ProjectGroup>,
    projects: Vec<Shared<Project>>,
    is_expanded: bool,
    is_first_row: bool,
    is_renaming: bool,
    ontogglecollapsed: EventHandler<String>,
    onrename: EventHandler<(String, String)>,
    onmenu: EventHandler<(MouseEvent, String)>,
    oncancelrename: EventHandler<()>,
    onopencommandterminals: EventHandler<String>,
    children: Element,
) -> Element {
    let group_id = group.id.clone();
    let mut options = DragItemOptions::sortable(group_block_id(&group_id));
    // A press in the field of a new name selects its text.
    options.can_drag = !is_renaming;
    let item = use_drag_item(options);
    // No key picks a group up. Its menu moves it up and down.
    let mut handle = item.handle();
    handle.retain(|attribute| attribute.name == "onpointerdown");
    rsx! {
        div {
            "data-testid": "group-block-{group_id}",
            class: "sidebar-group-block",
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            ..item.node(),
            GroupHeader {
                group,
                projects,
                is_expanded,
                is_first_row,
                is_renaming,
                ontogglecollapsed,
                onrename,
                onmenu,
                oncancelrename,
                onopencommandterminals,
                handle,
            }
            {children}
        }
    }
}
