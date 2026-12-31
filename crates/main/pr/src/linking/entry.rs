//! The ways into linking for the rest of the app, which know a project, a session or a branch.

use std::sync::Arc;

use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{RepositoryError, SwimlaneRepository, TaskRepository};
use kangentic_diagnostics::project_log::carry_project_log;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_types::{
    AppConfigGit, PRLinkStatus, Swimlane, SwimlaneRole, Task, TaskUpdateInput,
    ipc::TASK_PR_LINK_CHANGED,
};
use rusqlite::Connection;

use super::{PrLinkRequest, PrLinks, filled, result_of, short};
use crate::shared::connector::{PrLookupCaller, PrResolveOptions};
use kangentic_shared_types::PrLinkResult;

/// `LinkPROptions`: which task, and how to look. The task is the one with the id, or else of the session, or
/// else of the branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPrOptions {
    /// Without one it is the session's project, or else the open one.
    pub project_id: Option<String>,
    /// The task's id.
    pub task_id: Option<String>,
    /// The id of its session.
    pub session_id: Option<String>,
    /// Its branch.
    pub branch_name: Option<String>,
    /// What the terminal printed, to search when no platform can be asked.
    pub scrollback: Option<String>,
    /// See [`PrLinkRequest::force`].
    pub force: bool,
    /// See [`PrLinkRequest::bypass_throttle`].
    pub bypass_throttle: bool,
    /// See [`PrLinkRequest::preserve_link_on_not_found`].
    pub preserve_link_on_not_found: bool,
    /// Who asks.
    pub caller: PrLookupCaller,
}

impl LinkPrOptions {
    /// Options that name no task yet.
    #[must_use]
    pub const fn new(caller: PrLookupCaller) -> Self {
        Self {
            project_id: None,
            task_id: None,
            session_id: None,
            branch_name: None,
            scrollback: None,
            force: false,
            bypass_throttle: false,
            preserve_link_on_not_found: false,
            caller,
        }
    }

    /// Options for a task of a project.
    #[must_use]
    pub fn for_task(project_id: Option<&str>, task_id: &str, caller: PrLookupCaller) -> Self {
        Self {
            project_id: project_id.map(str::to_owned),
            task_id: Some(task_id.to_owned()),
            ..Self::new(caller)
        }
    }
}

/// `prResolveOptionsFromGitConfig(gitConfig)`
#[must_use]
pub fn pr_resolve_options_from_git_config(git: Option<&AppConfigGit>) -> PrResolveOptions {
    PrResolveOptions {
        lookup_caller: None,
        bypass_counts_as_ready: Some(git.is_some_and(|git| git.pr_bypass_counts_as_ready)),
    }
}

/// `prRepollInFlightFromGitConfig(gitConfig)`
#[must_use]
pub fn pr_repoll_in_flight_from_git_config(git: Option<&AppConfigGit>) -> bool {
    git.is_some_and(|git| git.pr_auto_refresh)
}

/// `ProjectLinkSettings`
#[derive(Default)]
struct LinkSettings {
    default_base_branch: Option<String>,
    resolve_options: PrResolveOptions,
    repoll_in_flight_verdict: bool,
}

impl PrLinks {
    /// `resolveProjectLinkSettings`
    fn settings_of(&self, project_path: Option<&str>) -> LinkSettings {
        let Some(path) = filled(project_path) else {
            return LinkSettings::default();
        };
        let git = self.parts().settings.effective(Some(path)).git;
        let of_board = (self.parts().board_default_base_branch)(path);
        LinkSettings {
            default_base_branch: of_board
                .filter(|branch| !branch.is_empty())
                .or_else(|| Some(git.default_base_branch.clone())),
            resolve_options: pr_resolve_options_from_git_config(Some(&git)),
            repoll_in_flight_verdict: pr_repoll_in_flight_from_git_config(Some(&git)),
        }
    }

    /// `getProjectRepos(context, projectId)`, and `read` on what it opens. The outer error says that the
    /// project has no database that opens.
    pub(crate) fn open_board<T>(
        &self,
        project_id: &str,
        read: impl Fn(&Connection) -> Result<T, RepositoryError>,
    ) -> Result<Result<T, ArtifactError>, ArtifactError> {
        let mut done = None;
        let mut work = |connection: &Connection| done = Some(read(connection));
        self.parts().databases.with_project(project_id, &mut work)?;
        Ok(done.map_or_else(
            || self.on_board(project_id, &read),
            |done| done.map_err(Into::into),
        ))
    }

    pub(super) fn project_path(&self, project_id: &str) -> Result<Option<String>, ArtifactError> {
        let project = self.parts().projects.get(project_id)?;
        Ok(project.map(|project| project.path))
    }

    /// `linkPR(context, options)`: finds the task, and links it with the settings of its project.
    ///
    /// # Errors
    /// When the task or its project cannot be read or written.
    pub async fn link_pr(&self, options: LinkPrOptions) -> Result<PrLinkResult, ArtifactError> {
        let no_task = result_of(PRLinkStatus::NoAnchor, None);
        let parts = self.parts();
        let session_id = filled(options.session_id.as_deref());
        let project_id = options
            .project_id
            .clone()
            .or_else(|| parts.sessions.project_id(session_id?))
            .or_else(|| parts.projects.current())
            .filter(|project_id| !project_id.is_empty());
        let Some(project_id) = project_id else {
            return Ok(no_task);
        };
        let task = self.open_board(&project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            if let Some(task_id) = filled(options.task_id.as_deref()) {
                tasks.get_by_id(task_id)
            } else if let Some(session_id) = session_id {
                tasks.get_by_session_id(session_id)
            } else if let Some(branch_name) = filled(options.branch_name.as_deref()) {
                tasks.get_by_branch_name(branch_name)
            } else {
                Ok(None)
            }
        });
        let Ok(task) = task else { return Ok(no_task) };
        let Some(task) = task? else {
            return Ok(no_task);
        };

        let project_path = self.project_path(&project_id)?;
        let settings = self.settings_of(project_path.as_deref());
        let announcements = Arc::clone(&parts.announcements);
        let project = project_id.clone();
        let on_linked = move |linked: &Task| {
            announcements.send_to_renderer(TASK_PR_LINK_CHANGED, &[project.clone().into()]);
            announcements.board_changed(BoardChanged {
                project_id: project.clone(),
                change: BoardChange::TaskUpdated,
                ids: vec![linked.id.clone()],
            });
        };
        let request = PrLinkRequest {
            default_base_branch: settings.default_base_branch,
            resolve_options: PrResolveOptions {
                lookup_caller: Some(options.caller),
                ..settings.resolve_options
            },
            repoll_in_flight_verdict: settings.repoll_in_flight_verdict,
            force: options.force,
            bypass_throttle: options.bypass_throttle,
            preserve_link_on_not_found: options.preserve_link_on_not_found,
            scrollback: options.scrollback,
            ..PrLinkRequest::new(&project_id, project_path.as_deref(), Arc::new(on_linked))
        };
        self.link_pr_for_task(&task.id, &request).await
    }

    /// `autoLinkPRForTask(context, taskId, projectId)`: looks in the background, when the task has anything
    /// to look by. Has to be called inside a tokio runtime.
    pub fn auto_link_pr_for_task(&self, task_id: &str, project_id: Option<&str>) {
        let open = || self.parts().projects.current();
        let Some(board) = project_id.map(str::to_owned).or_else(open) else {
            return;
        };
        let is_linkable = self.open_board(&board, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            let Some(task) = tasks.get_by_id(task_id)?.filter(has_anchor) else {
                return Ok(false);
            };
            let lanes = SwimlaneRepository::new(connection, &SystemStamps);
            let lane = lanes.get_by_id(&task.swimlane_id)?;
            Ok(lane.is_some_and(|lane| !is_todo(&lane)))
        });
        // The task moved all the same, so a board that cannot be read only costs this look.
        if !matches!(is_linkable, Ok(Ok(true))) {
            return;
        }
        let links = self.clone();
        let options = LinkPrOptions::for_task(Some(&board), task_id, PrLookupCaller::LinkPass);
        let task_id = task_id.to_owned();
        tokio::spawn(carry_project_log(async move {
            if let Err(error) = links.link_pr(options).await {
                let task_id = short(&task_id);
                tracing::error!(
                    "[pr-linking] post-move resolve failed for task {task_id}: {error}"
                );
            }
        }));
    }

    /// `recordPushedBranchForSession(context, sessionId, branch)`: remembers the branch an agent pushed, to
    /// find its pull request by later.
    ///
    /// # Errors
    /// When the task cannot be read or written.
    pub async fn record_pushed_branch_for_session(
        &self,
        session_id: &str,
        branch: &str,
    ) -> Result<(), ArtifactError> {
        let parts = self.parts();
        let project_id = parts.sessions.project_id(session_id);
        let project_id = project_id.or_else(|| parts.projects.current());
        let Some(project_id) = project_id.filter(|project_id| !project_id.is_empty()) else {
            return Ok(());
        };
        let task = self.open_board(&project_id, |connection| {
            TaskRepository::new(connection, &SystemStamps).get_by_session_id(session_id)
        });
        let Ok(task) = task else { return Ok(()) };
        let Some(task) = task? else { return Ok(()) };
        let project_path = self.project_path(&project_id)?;
        let default_base_branch = self
            .settings_of(project_path.as_deref())
            .default_base_branch;
        let _held = parts.locks.lock(&task.id).await;
        self.on_board(&project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            let Some(fresh) = tasks.get_by_id(&task.id)? else {
                return Ok(());
            };
            let lanes = SwimlaneRepository::new(connection, &SystemStamps);
            let lane = lanes.get_by_id(&fresh.swimlane_id)?;
            if lane.is_some_and(|lane| is_todo(&lane)) {
                return Ok(());
            }
            let base = filled(fresh.base_branch.as_deref())
                .or_else(|| filled(fresh.resolved_base_branch.as_deref()))
                .or(default_base_branch.as_deref());
            let known = [
                fresh.branch_name.as_deref(),
                fresh.pushed_branch.as_deref(),
                base,
            ];
            if known.contains(&Some(branch)) {
                return Ok(());
            }
            let patch = TaskUpdateInput {
                pushed_branch: Some(Some(branch.to_owned())),
                ..TaskUpdateInput::no_change(&fresh.id)
            };
            tasks.update(patch).map(drop)
        })
    }
}

fn is_todo(lane: &Swimlane) -> bool {
    lane.role
        .as_ref()
        .is_some_and(|role| *role == SwimlaneRole::Todo)
}

/// Whether anything of a task could lead to a pull request.
fn has_anchor(task: &Task) -> bool {
    let texts = [
        &task.branch_name,
        &task.worktree_path,
        &task.head_sha,
        &task.pushed_branch,
    ];
    task.pr_number.is_some()
        || texts
            .into_iter()
            .any(|text| filled(text.as_deref()).is_some())
}
