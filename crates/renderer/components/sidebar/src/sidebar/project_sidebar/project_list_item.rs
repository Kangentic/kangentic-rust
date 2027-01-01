use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Project;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::drag::{DragItemOptions, MoveStyle, use_drag_item};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::sessions::select_command_terminal_summary;

use super::host_chip::HostChip;
use super::sidebar_counts::count_running_agents;
use super::sidebar_rename_input::SidebarRenameInput;
use super::sidebar_row::{
    SIDEBAR_ROW_CLASS, activate_row_on_key, project_name_class, project_row_indent,
};
use super::sidebar_row_counts::{RowTerminals, SidebarRowCounts};
use super::sidebar_row_menu_button::SidebarRowMenuButton;
use super::use_sidebar_drag_drop::RowElements;

/// A project's row. The block around it is what a drag moves, and the row is what starts the drag.
#[component]
pub fn ProjectListItem(
    project: Shared<Project>,
    is_active: bool,
    is_renaming: bool,
    is_grouped: bool,
    /// Gets the project's id, as the last of these does.
    onselect: EventHandler<String>,
    /// Gets the project's id. Where to open the menu is where the event was.
    onmenu: EventHandler<(MouseEvent, String)>,
    /// Gets the project's id and its new name.
    onrename: EventHandler<(String, String)>,
    oncancelrename: EventHandler<()>,
    onopencommandterminals: EventHandler<String>,
) -> Element {
    let row = use_element_ref();
    let rows = use_hook(try_consume_context::<RowElements>);
    use_drop({
        let (id, row) = (project.id.clone(), row.clone());
        move || {
            if let Some(rows) = rows {
                rows.remove(&id, &row);
            }
        }
    });
    let mut options = DragItemOptions::sortable(project.id.as_str());
    options.move_style = MoveStyle::RestsStill;
    let item = use_drag_item(options);
    // No key picks a project up, and the row has a use of its own for Enter and Space.
    let mut handle = item.handle();
    handle.retain(|attribute| !matches!(attribute.name, "onkeydown" | "onmounted"));
    let indent = project_row_indent(is_grouped);
    let look = if is_active {
        "bg-surface-hover text-fg"
    } else {
        "text-fg-muted hover:bg-surface-hover/50 hover:text-fg-tertiary"
    };
    let host = project.remote.clone().flatten();
    let project_id = project.id.clone();
    let (clicked, keyed, renamed) = (project_id.clone(), project_id.clone(), project_id.clone());
    let (pressed, opened) = (project_id.clone(), project_id.clone());
    rsx! {
        div {
            "data-testid": "project-block-{project_id}",
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            ..item.node(),
            div {
                onmounted: {
                    let id = project_id.clone();
                    move |event| {
                        row.keep(&event);
                        if let Some(rows) = rows {
                            rows.add(&id, &row);
                        }
                    }
                },
                onclick: move |_| onselect.call(clicked.clone()),
                onkeydown: move |event| activate_row_on_key(&event, || onselect.call(keyed.clone())),
                oncontextmenu: move |event| onmenu.call((event, pressed.clone())),
                "data-testid": "project-row-{project_id}",
                "data-active": if is_active { "true" } else { "false" },
                class: "group {SIDEBAR_ROW_CLASS} transition-colors cursor-pointer outline-none {indent} {look}",
                ..handle,
                div { class: "flex items-center gap-2 min-w-0",
                    if is_renaming {
                        SidebarRenameInput {
                            name: project.name.clone(),
                            text_class: "text-sm font-medium",
                            onrename: move |name| onrename.call((renamed.clone(), name)),
                            oncancel: oncancelrename,
                        }
                    } else {
                        span { class: "flex flex-1 min-w-0 items-center gap-1.5",
                            span {
                                class: "truncate min-w-0 select-none {project_name_class(is_active)}",
                                "data-testid": "project-name-{project_id}",
                                {project.name.clone()}
                            }
                            if let Some(host) = host {
                                HostChip { host_id: host.host_id }
                            }
                        }
                    }
                    ProjectCounts { project: project.clone(), onopencommandterminals }
                    SidebarRowMenuButton {
                        is_selected: is_active,
                        label: t!("Open menu for {projectName}", projectName = &project.name),
                        test_id: "project-menu-{project_id}",
                        onopen: move |event| onmenu.call((event, opened.clone())),
                    }
                }
            }
        }
    }
}

/// What goes on in a project: its agents, its Command Terminals and its paused tasks.
#[component]
pub fn ProjectCounts(
    project: Shared<Project>,
    onopencommandterminals: EventHandler<String>,
) -> Element {
    let app = use_sidebar_app();
    let (agents, terminals) = use_store(&app.sessions, {
        let id = project.id.clone();
        move |sessions| {
            let terminals = select_command_terminal_summary(
                &sessions.sessions,
                &sessions.session_activity,
                Some(&id),
            );
            let agents = count_running_agents(sessions, |session| session.project_id == id);
            (agents, terminals)
        }
    });
    let paused_tasks = use_store(app.projects.store(), {
        let id = project.id.clone();
        move |projects| projects.paused_tasks_by_project.get(&id).cloned()
    });
    rsx! {
        SidebarRowCounts {
            agents,
            terminals: RowTerminals {
                project_id: project.id.clone(),
                owner_name: project.name.clone(),
                count: terminals.count,
                tone: terminals.tone,
                onopen: onopencommandterminals,
            },
            paused_tasks: paused_tasks.unwrap_or_default(),
        }
    }
}
