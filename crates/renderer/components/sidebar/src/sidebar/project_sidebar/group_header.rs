use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::stop;
use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{DragItemOptions, use_drag_item};
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_RIGHT, ELLIPSIS};
use kangentic_ui_stores::Shared;

use super::sidebar_counts::{count_running_agents, roll_up_command_terminals};
use super::sidebar_drop::group_header_id;
use super::sidebar_rename_input::SidebarRenameInput;
use super::sidebar_row_counts::{RowTerminals, SidebarRowCounts};

pub const GROUP_NAME_CLASS: &str = "text-xs font-semibold uppercase tracking-wider";

/// The row over a group's projects. A click opens or closes the group, a project can be dropped on it, and dragging it moves
/// the group.
#[component]
pub fn GroupHeader(
    group: Shared<ProjectGroup>,
    /// The projects a folded group counts for.
    projects: Vec<Shared<Project>>,
    is_expanded: bool,
    /// First in the list, where the line under the search field stands in for this row's.
    is_first_row: bool,
    is_renaming: bool,
    /// Gets the group's id.
    ontogglecollapsed: EventHandler<String>,
    /// Gets the group's id and its new name.
    onrename: EventHandler<(String, String)>,
    /// Gets the group's id. Where to open the menu is where the event was.
    onmenu: EventHandler<(MouseEvent, String)>,
    oncancelrename: EventHandler<()>,
    onopencommandterminals: EventHandler<String>,
    /// What starts a drag of the whole group.
    handle: Vec<Attribute>,
) -> Element {
    let item = use_drag_item(DragItemOptions::target(group_header_id(&group.id)));
    let mut dragging = item.node();
    dragging.extend(handle);
    // Dioxus compares the attributes of two renders in the order of their names.
    dragging.sort_by_key(|attribute| attribute.name);
    let border = if is_first_row { "border-t-0" } else { "" };
    let look = if item.is_over() {
        "bg-accent/10 ring-1 ring-inset ring-accent/50"
    } else {
        ""
    };
    let chevron = if is_expanded {
        CHEVRON_DOWN
    } else {
        CHEVRON_RIGHT
    };
    let group_id = group.id.clone();
    let (clicked, pressed, renamed) = (group_id.clone(), group_id.clone(), group_id.clone());
    rsx! {
        div {
            // A click on the button or in the field stops there.
            onclick: move |_| {
                if !is_renaming {
                    ontogglecollapsed.call(clicked.clone());
                }
            },
            oncontextmenu: move |event| onmenu.call((event, pressed.clone())),
            "data-testid": "project-group-{group_id}",
            class: "sidebar-group-row group flex items-center gap-1.5 pl-[5px] pr-3 py-2 cursor-pointer transition-colors {border} {look}",
            ..dragging,
            span { class: "-mr-0.5 flex-shrink-0 p-0.5 text-fg-muted",
                Icon { icon: chevron, size: 14.0 }
            }
            div { class: "flex-1 min-w-0 flex items-center gap-1.5",
                if is_renaming {
                    SidebarRenameInput {
                        name: group.name.clone(),
                        text_class: GROUP_NAME_CLASS,
                        onrename: move |name| onrename.call((renamed.clone(), name)),
                        oncancel: oncancelrename,
                    }
                } else {
                    span { class: "min-w-0 text-fg truncate select-none {GROUP_NAME_CLASS}", {group.name.clone()} }
                }
            }
            if !is_expanded {
                GroupCounts { group_name: group.name.clone(), projects, onopencommandterminals }
            }
            Tooltip {
                label: t!("Group options (or right-click)"),
                draw: move |tip: Vec<Attribute>| {
                    let opened = group.id.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            "data-group-actions": "true",
                            onpointerdown: move |event| stop(&event),
                            onclick: move |event| {
                                stop(&event);
                                onmenu.call((event, opened.clone()));
                            },
                            class: "flex-shrink-0 p-1 rounded text-fg-disabled hover:text-fg-muted hover:bg-surface-hover/60 transition-[opacity,color,background-color] opacity-0 group-hover:opacity-100 focus-visible:opacity-100",
                            "data-testid": "group-menu-{group.id}",
                            "aria-label": t!("Open menu for group {groupName}", groupName = &group.name),
                            ..tip,
                            Icon { icon: ELLIPSIS, size: 14.0 }
                        }
                    }
                },
            }
        }
    }
}

/// What goes on in a folded group: the counts that the rows of its projects would show, added up.
#[component]
pub fn GroupCounts(
    group_name: String,
    projects: Vec<Shared<Project>>,
    onopencommandterminals: EventHandler<String>,
) -> Element {
    let app = use_sidebar_app();
    let ids: Vec<String> = projects.iter().map(|project| project.id.clone()).collect();
    let (agents, terminals) = use_store(&app.sessions, {
        let ids = ids.clone();
        move |sessions| {
            let agents =
                count_running_agents(sessions, |session| ids.contains(&session.project_id));
            (agents, roll_up_command_terminals(sessions, &ids))
        }
    });
    // The lists as the store has them. One list made of them would be a new one after each change of any project.
    let paused_lists = use_store(app.projects.store(), move |projects| {
        let paused = &projects.paused_tasks_by_project;
        ids.iter()
            .filter_map(|id| paused.get(id).cloned())
            .collect::<Vec<_>>()
    });
    let paused_tasks = paused_lists.iter().flat_map(|tasks| tasks.iter().cloned());
    let paused_tasks = Shared::new(paused_tasks.collect::<Vec<_>>());
    rsx! {
        span { class: "-mr-1.5 flex flex-shrink-0 items-center gap-2",
            SidebarRowCounts {
                agents,
                terminals: terminals.project_id.map(|project_id| RowTerminals {
                    project_id,
                    owner_name: group_name,
                    count: terminals.count,
                    tone: terminals.tone,
                    onopen: onopencommandterminals,
                }),
                paused_tasks,
            }
        }
    }
}
