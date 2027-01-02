//! What a form for a task needs to know of the board the task goes on, which may not be the open one.

use dioxus::core::use_hook;
use indexmap::IndexMap;
use kangentic_shared_types::{
    AgentProjectExecution, AppConfig, BoardProfile, OrUnknown, PermissionMode, Project, Swimlane,
    SwimlaneRole,
};
use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live, use_store};
use kangentic_ui_stores_board::Shared;
use kangentic_window_api::messages::{board_config, config, swimlanes};
use serde::Serialize;

use crate::frame::{Frame, until_dropped, use_frame};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskBoardFacts {
    pub project: Option<Shared<Project>>,
    pub todo_lane: Option<Shared<Swimlane>>,
    pub board_profiles: Shared<Vec<BoardProfile>>,
    pub default_base_branch: String,
    pub worktrees_enabled: bool,
    pub agent_execution: IndexMap<String, AgentProjectExecution>,
    pub permission_mode: OrUnknown<PermissionMode>,
    pub is_open_board: bool,
    /// The board was not read yet. Until then the settings are the person's own.
    pub loading: bool,
}

/// What was read of a board that is not the open one. A part that could not be read is empty.
#[derive(Clone, PartialEq)]
struct FetchedBoard {
    project_id: String,
    config: Option<Shared<AppConfig>>,
    lanes: Vec<Shared<Swimlane>>,
    board_profiles: Shared<Vec<BoardProfile>>,
}

async fn fetch_board(frame: Frame, project_id: String) -> FetchedBoard {
    let id = || Some(project_id.clone());
    let config = frame.ask(config::Get { project_id: id() });
    let lanes = frame.ask(swimlanes::List { project_id: id() });
    let board_profiles = frame.ask(board_config::GetBoardProfiles { project_id: id() });
    let (config, lanes, board_profiles) =
        futures_util::future::join3(config, lanes, board_profiles).await;
    FetchedBoard {
        project_id,
        config: config.ok().map(Shared::new),
        lanes: lanes
            .unwrap_or_default()
            .into_iter()
            .map(Shared::new)
            .collect(),
        board_profiles: Shared::new(board_profiles.unwrap_or_default()),
    }
}

/// The To Do of a board. `None` is the first one of `lanes`.
fn todo_lane(lanes: &[Shared<Swimlane>], board_id: Option<&str>) -> Option<Shared<Swimlane>> {
    let is_todo = |lane: &&Shared<Swimlane>| {
        lane.role == Some(OrUnknown::Known(SwimlaneRole::Todo))
            && board_id.is_none_or(|id| lane.board_id == id)
    };
    lanes.iter().find(is_todo).cloned()
}

/// The facts of a project's board. Without a project it is the open one, and without a board the project's one board, or
/// the open board of the open project.
#[must_use]
pub fn use_task_board_facts(project_id: Option<&str>, board_id: Option<&str>) -> TaskBoardFacts {
    let frame = use_frame();
    let (current_project, projects) = use_store(&frame.projects, |state| {
        (state.current_project.clone(), state.projects.clone())
    });
    let (swimlanes, open_board_profiles) = {
        let has_board = board_id.is_some();
        use_store(&frame.board, move |state| {
            let lanes = if has_board {
                state.swimlanes.clone()
            } else {
                state.open_lanes()
            };
            (lanes, state.board_profiles.clone())
        })
    };
    let (open_config, global_config) = use_store(&frame.configs, |state| {
        (state.config.clone(), state.global_config.clone())
    });
    let current_id = current_project.as_ref().map(|project| project.id.as_str());
    let other_id = project_id.filter(|id| Some(*id) != current_id);

    let fetched = use_hook(Live::<Option<FetchedBoard>>::default);
    let keeps = fetched.clone();
    use_effect_with(other_id.map(str::to_owned), move |other_id| {
        let board = fetch_board(frame.clone(), other_id.clone()?);
        let (is_over, ends) = until_dropped();
        drop(kangentic_ui_stores_board::start(
            |rest| frame.host.spawn(rest),
            async move {
                let board = board.await;
                if !is_over.get() {
                    keeps.set(|fetched| fetched.0 = Some(board));
                }
            },
        ));
        Some(ends)
    });
    let fetched = use_live(&fetched);

    let Some(other_id) = other_id else {
        return facts_of(&open_config, |facts| TaskBoardFacts {
            project: current_project.clone(),
            todo_lane: todo_lane(&swimlanes, board_id),
            board_profiles: open_board_profiles,
            is_open_board: true,
            ..facts
        });
    };
    let board = fetched.filter(|board| board.project_id == other_id);
    let config = board.as_ref().and_then(|board| board.config.clone());
    facts_of(&config.unwrap_or(global_config), |facts| TaskBoardFacts {
        project: projects
            .iter()
            .find(|project| project.id == other_id)
            .cloned(),
        todo_lane: board
            .as_ref()
            .and_then(|board| todo_lane(&board.lanes, board_id)),
        board_profiles: board
            .as_ref()
            .map(|board| board.board_profiles.clone())
            .unwrap_or_default(),
        loading: board.is_none(),
        ..facts
    })
}

/// The facts that come from the settings, and `rest` of them over it.
fn facts_of(
    config: &AppConfig,
    rest: impl FnOnce(TaskBoardFacts) -> TaskBoardFacts,
) -> TaskBoardFacts {
    rest(TaskBoardFacts {
        project: None,
        todo_lane: None,
        board_profiles: Shared::default(),
        default_base_branch: config.git.default_base_branch.clone(),
        worktrees_enabled: config.git.worktrees_enabled,
        agent_execution: config.agent.execution.clone(),
        permission_mode: config.agent.permission_mode.clone(),
        is_open_board: false,
        loading: false,
    })
}
