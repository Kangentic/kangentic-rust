use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::{Project, SessionStatus};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::stop;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{DragItemOptions, MoveStyle, use_drag_item};
use kangentic_ui_kit::icon::ELLIPSIS;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_stores_board::sessions::{
    CommandTerminalSummary, select_command_terminal_summary, shown_activity_session_id,
};

use super::host_chip::HostChip;
use super::rename_field::RenameField;
use super::sidebar_activity_counts::SidebarActivityCounts;
use super::sidebar_command_terminal_indicator::SidebarCommandTerminalIndicator;
use super::sidebar_paused_count::SidebarPausedCount;
use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;

/// What the agents of one project do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectActivity {
    /// How many work.
    pub thinking: usize,
    /// How many wait for the person.
    pub idle: usize,
    pub terminals: CommandTerminalSummary,
}

impl ProjectActivity {
    #[must_use]
    pub fn of(state: &SessionState, project_id: &str) -> Self {
        let mut activity = Self {
            terminals: select_command_terminal_summary(
                &state.sessions,
                &state.session_activity,
                Some(project_id),
            ),
            ..Self::default()
        };
        for session in state.sessions.iter() {
            let is_transient = session.transient == Some(true);
            if session.status != SessionStatus::Running
                || is_transient
                || session.project_id != project_id
            {
                continue;
            }
            let shown = shown_activity_session_id(state, &session.task_id, Some(&session.id));
            let doing = shown.and_then(|id| state.session_activity.get(id)).copied();
            if requires_user_interaction(doing) {
                activity.idle += 1;
            } else {
                activity.thinking += 1;
            }
        }
        activity
    }
}

/// A project's row.
#[component]
pub fn ProjectListItem(
    project: Shared<Project>,
    is_active: bool,
    is_renaming: bool,
    is_grouped: bool,
    /// Gets the project's id, as the last of these does.
    onselect: EventHandler<String>,
    /// Where to open the menu is where the event was.
    onmenu: EventHandler<(MouseEvent, Shared<Project>)>,
    /// Gets the project's id and its new name.
    onrename: EventHandler<(String, String)>,
    oncancelrename: EventHandler<()>,
    onopencommandterminals: EventHandler<String>,
) -> Element {
    let app = use_sidebar_app();
    let activity = use_store(&app.sessions, {
        let id = project.id.clone();
        move |sessions| ProjectActivity::of(sessions, &id)
    });
    let paused_tasks = use_store(app.projects.store(), {
        let id = project.id.clone();
        move |projects| projects.paused_tasks_by_project.get(&id).cloned()
    });
    let mut options = DragItemOptions::sortable(project.id.as_str());
    options.move_style = MoveStyle::RestsStill;
    let item = use_drag_item(options);
    // No key picks a project up, and the row has a use of its own for Enter and Space.
    let mut handle = item.whole();
    handle.retain(|attribute| attribute.name != "onkeydown");
    let indent = if is_grouped { "pl-6" } else { "pl-2" };
    let look = if is_active {
        "bg-surface-hover text-fg"
    } else {
        "text-fg-muted hover:bg-surface-hover/50 hover:text-fg-tertiary"
    };
    let menu_look = if is_active {
        "opacity-100 text-fg-muted hover:text-fg hover:bg-surface-hover"
    } else {
        "opacity-0 group-hover:opacity-100 focus-visible:opacity-100 text-fg-disabled hover:text-fg-muted hover:bg-surface-hover/60"
    };
    let host = project.remote.clone().flatten();
    let (clicked, keyed, renamed) = (project.id.clone(), project.id.clone(), project.id.clone());
    let (project_id, pressed) = (project.id.clone(), project.clone());
    rsx! {
        div {
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            onclick: move |_| onselect.call(clicked.clone()),
            // The keys of the menu button bubble up to here, so they open the project too, as in the original.
            onkeydown: move |event| {
                if event.key() == Key::Enter || event.key() == Key::Character(" ".to_owned()) {
                    onselect.call(keyed.clone());
                }
            },
            oncontextmenu: move |event| onmenu.call((event, pressed.clone())),
            "data-testid": "project-row-{project_id}",
            "data-active": if is_active { "true" } else { "false" },
            class: "group mx-1.5 rounded-md text-left py-2.5 pr-1.5 text-sm transition-colors cursor-pointer outline-none {indent} {look}",
            ..handle,
            div { class: "flex items-center gap-2 min-w-0",
                if is_renaming {
                    RenameField {
                        name: project.name.clone(),
                        class: "flex-1 min-w-0 text-sm font-medium bg-transparent border-b border-accent text-fg outline-none px-0.5",
                        onrename: move |name| onrename.call((renamed.clone(), name)),
                        oncancel: oncancelrename,
                    }
                } else {
                    span { class: "flex flex-1 min-w-0 items-center gap-1.5",
                        span {
                            class: "truncate font-medium min-w-0 select-none",
                            "data-testid": "project-name-{project.id}",
                            {project.name.clone()}
                        }
                        if let Some(host) = host {
                            HostChip { host_id: host.host_id }
                        }
                    }
                }
                SidebarActivityCounts { thinking_count: activity.thinking, idle_count: activity.idle }
                SidebarCommandTerminalIndicator {
                    project_id: project.id.clone(),
                    project_name: project.name.clone(),
                    count: activity.terminals.count,
                    tone: activity.terminals.tone,
                    onopen: onopencommandterminals,
                }
                SidebarPausedCount { paused_tasks: paused_tasks.unwrap_or_default() }
                Tooltip {
                    label: t!("More options"),
                    draw: move |tip: Vec<Attribute>| {
                        let opened = project.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                onpointerdown: move |event| stop(&event),
                                onclick: move |event| {
                                    stop(&event);
                                    onmenu.call((event, opened.clone()));
                                },
                                class: "flex-shrink-0 p-1 rounded transition-[opacity,color,background-color] outline-none {menu_look}",
                                "data-testid": "project-menu-{project.id}",
                                "aria-label": t!("Open menu for {projectName}", projectName = &project.name),
                                ..tip,
                                Icon { icon: ELLIPSIS, size: 14.0 }
                            }
                        }
                    },
                }
            }
        }
    }
}
