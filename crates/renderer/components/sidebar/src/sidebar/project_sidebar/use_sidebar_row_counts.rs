//! What a project's row and a board's row count, for the row and for the picture a drag of it shows
//! (`useSidebarRowCounts.ts` of 0.77.0).
//!
//! The stores change with each word of an agent. So each row asks for its own numbers alone, and only a row whose
//! numbers are others is drawn again.

use dioxus::prelude::*;
use kangentic_shared_types::{Project, ProjectBoardSummary, ProjectPausedTask};
use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;
use kangentic_ui_hooks::reactive::{use_followed, use_store};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_stores_board::sessions::select_command_terminal_summary;

use super::sidebar_counts::{AgentCounts, count_running_agents};
use super::sidebar_row_counts::{RowTerminals, SidebarRowCounts};

/// The boards of a project, as its row shows them.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectBoardsShown {
    pub boards: Vec<ProjectBoardSummary>,
    pub has_several_boards: bool,
    pub is_folded: bool,
    /// Its boards have rows of their own under it.
    pub shows_boards: bool,
}

#[must_use]
pub fn use_project_boards_shown(project_id: &str) -> ProjectBoardsShown {
    let app = use_sidebar_app();
    let boards = use_store(app.projects.store(), {
        let id = project_id.to_owned();
        move |state| state.boards_of(&id).unwrap_or_default().to_vec()
    });
    let is_folded = use_store(app.configs.store(), {
        let id = project_id.to_owned();
        move |state| {
            let folded = state.global_config.folded_projects.as_ref();
            folded.is_some_and(|folded| folded.contains(&id))
        }
    });
    let has_several_boards = boards.len() > 1;
    ProjectBoardsShown {
        boards,
        has_several_boards,
        is_folded,
        shows_boards: has_several_boards && !is_folded,
    }
}

/// What goes on in a project: its agents, its Command Terminals and its paused tasks. While the rows of its boards show,
/// they have the agents and the paused tasks, and the project keeps the Command Terminals, which belong to no board.
#[component]
pub fn ProjectCounts(
    project: Shared<Project>,
    shows_boards: bool,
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
            let agents = if shows_boards {
                AgentCounts::default()
            } else {
                count_running_agents(sessions, |session| session.project_id == id)
            };
            (agents, terminals)
        }
    });
    let paused_tasks = use_store(app.projects.store(), {
        let id = project.id.clone();
        move |projects| {
            let paused = projects.paused_tasks_by_project.get(&id);
            paused.filter(|_| !shows_boards).cloned()
        }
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

/// The running agents of the tasks on one board.
#[must_use]
pub fn board_agents(
    sessions: &SessionState,
    projects: &ProjectsState,
    project_id: &str,
    board_id: &str,
) -> AgentCounts {
    let Some(boards) = projects.boards_by_project.get(project_id) else {
        return AgentCounts::default();
    };
    count_running_agents(sessions, |session| {
        let board = boards.board_id_by_task_id.get(&session.task_id);
        session.project_id == project_id && board.is_some_and(|board| board == board_id)
    })
}

/// The paused tasks of one board.
#[must_use]
pub fn board_paused_tasks(
    projects: &ProjectsState,
    project_id: &str,
    board_id: &str,
) -> Vec<ProjectPausedTask> {
    let paused = projects.paused_tasks_by_project.get(project_id);
    let paused = paused.into_iter().flat_map(|tasks| tasks.iter());
    paused
        .filter(|task| task.board_id.as_deref() == Some(board_id))
        .cloned()
        .collect()
}

/// What goes on in one board: its agents and its paused tasks.
#[component]
pub fn BoardCounts(project_id: String, board_id: String) -> Element {
    let app = use_sidebar_app();
    let agents = {
        let (read, project_id, board_id) = (app.clone(), project_id.clone(), board_id.clone());
        use_followed(
            |changed| {
                let sessions_changed = changed.clone();
                vec![
                    app.sessions.subscribe(move |_, _| sessions_changed()),
                    app.projects.store().subscribe(move |_, _| changed()),
                ]
            },
            move || {
                let (sessions, projects) = (read.sessions.get(), read.projects.get());
                board_agents(&sessions, &projects, &project_id, &board_id)
            },
        )
    };
    let paused_tasks = use_store(app.projects.store(), move |projects| {
        board_paused_tasks(projects, &project_id, &board_id)
    });
    rsx! {
        SidebarRowCounts { agents, paused_tasks: Shared::new(paused_tasks) }
    }
}
