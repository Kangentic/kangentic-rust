//! The bar at the bottom of the window: `StatusBar.tsx`.

use std::collections::HashSet;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::sessions::{is_design_agent_session, is_shell_pane_session};
use kangentic_shared_types::{DEFAULT_AGENT, SessionStatus, SwimlaneRole};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::pill::{Pill, PillSize, Trans};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CLIPBOARD_CHECK, SQUARE_TERMINAL};
use kangentic_ui_stores::BoardState;
use kangentic_ui_stores_board::SessionState;

use super::chrome_navigation::open_from_chrome;
use crate::app::use_layout_app;

/// How many agents of a project's tasks run, and how many wait for a place. Those of a workflow, a shell and a
/// Design agent are not counted.
fn agent_counts(state: &SessionState, project_id: &str) -> (usize, usize) {
    let of_tasks = |status: SessionStatus| {
        let sessions = state.sessions.iter().filter(|session| {
            session.project_id == project_id
                && session.status == status
                && !session
                    .workflow_id
                    .iter()
                    .flatten()
                    .any(|id| !id.is_empty())
                && !is_shell_pane_session(*session)
                && !is_design_agent_session(*session)
        });
        sessions.count()
    };
    (
        of_tasks(SessionStatus::Running),
        of_tasks(SessionStatus::Queued),
    )
}

/// How many tasks of the open board are not done.
fn active_task_count(board: &BoardState) -> usize {
    let (lanes, tasks) = (board.open_lanes(), board.open_tasks());
    let done = lanes
        .iter()
        .filter(|lane| lane.role == Some(SwimlaneRole::Done.into()));
    let done: HashSet<&str> = done.map(|lane| lane.id.as_str()).collect();
    tasks
        .iter()
        .filter(|task| !done.contains(task.swimlane_id.as_str()))
        .count()
}

#[component]
pub fn StatusBar() -> Element {
    let app = use_layout_app();
    let project = use_store(app.projects.store(), |projects| {
        let project = projects.current_project.as_ref();
        project.map(|project| (project.id.clone(), project.default_agent.clone()))
    });
    let project_id = project.as_ref().map(|(id, _)| id.clone());
    let (active_sessions, queued) = use_store(app.sessions.store(), move |state| {
        project_id
            .as_ref()
            .map_or((0, 0), |id| agent_counts(state, id))
    });
    let active_tasks = use_store(app.board.store(), active_task_count);
    let app_version = use_store(app.configs.store(), |config| config.app_version.clone());
    let default_agent = project
        .as_ref()
        .map_or(DEFAULT_AGENT, |(_, agent)| agent)
        .to_owned();
    let missing_agent = use_store(app.configs.store(), move |config| {
        let agent = config
            .agent_list
            .iter()
            .find(|agent| agent.name == default_agent);
        agent
            .filter(|agent| !agent.found)
            .map(|agent| agent.display_name.clone())
    });
    let updates_open = use_store(app.updater.store(), |updater| updater.page_open);
    let open_updates = use_callback(move |()| {
        open_from_chrome(&app.configs, updates_open, || {
            app.updater.set(|updater| updater.open_page());
        });
    });
    let runs = active_sessions > 0;
    rsx! {
        div {
            class: "h-9 bg-surface border-t border-edge flex items-center px-3 text-xs text-fg-faint select-none flex-shrink-0",
            "data-testid": "app-status-bar",
            "data-dismiss-layer": "board",
            if project.is_some() {
                div { class: "flex items-center gap-4",
                    span {
                        class: "flex items-center gap-1.5",
                        "data-testid": "session-count",
                        Icon {
                            icon: SQUARE_TERMINAL,
                            size: 14.0,
                            class: if runs { "text-active" } else { "text-fg-faint" },
                        }
                        span { class: if runs { "text-active" } else { "" },
                            {
                                t!(
                                    "{activeSessions, plural, one {# agent} other {# agents}}",
                                    activeSessions = active_sessions
                                )
                            }
                        }
                        if queued > 0 {
                            span { class: "text-fg-faint",
                                {t!("{queued, plural, one {# queued} other {# queued}}", queued = queued)}
                            }
                        }
                    }
                    span {
                        class: "flex items-center gap-1.5",
                        "data-testid": "task-count",
                        Icon { icon: CLIPBOARD_CHECK, size: 14.0 }
                        {
                            t!(
                                "{activeTasks, plural, one {{activeTasksText} task} other {{activeTasksText} tasks}}",
                                activeTasks = active_tasks, activeTasksText = active_tasks.to_string()
                            )
                        }
                    }
                }
            }
            div { class: "flex-1" }
            div { class: "flex items-center gap-4",
                if let Some(agent_name) = missing_agent {
                    span { class: "text-red-400", "data-testid": "agent-not-found",
                        {t!("{agentName} not found", agentName = agent_name)}
                    }
                }
                if let Some(app_version) = app_version.filter(|version| !version.is_empty()) {
                    Tooltip {
                        label: t!("Release notes for v{appVersion}", appVersion = app_version.as_str()),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            Pill {
                                size: PillSize::Sm,
                                onclick: move |_| open_updates(()),
                                "data-testid": "status-bar-version-pill",
                                class: "border border-edge text-fg-muted hover:text-fg-secondary hover:border-fg-faint transition-colors",
                                attributes: tip,
                                Trans { {t!("v{appVersion}", appVersion = app_version.as_str())} }
                            }
                        },
                    }
                }
            }
        }
    }
}
