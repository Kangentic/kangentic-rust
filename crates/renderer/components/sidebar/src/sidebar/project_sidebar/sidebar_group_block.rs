use dioxus::prelude::*;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_stores::Shared;

use super::group_header::GroupHeader;

/// A group's header with its projects under it. The properties are the header's, and `children` are the rows, or
/// nothing while the group is folded or empty.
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
    rsx! {
        div { "data-testid": "group-block-{group_id}", class: "sidebar-group-block",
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
            }
            {children}
        }
    }
}
