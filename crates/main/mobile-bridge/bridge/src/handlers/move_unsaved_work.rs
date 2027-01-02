//! Asks a phone before it moves a task to a column that deletes the task's work.

use std::time::Duration;

use futures_util::future::{Either, select};
use kangentic_automations::app::Failure;
use kangentic_git_worktrees::git::local_only_commits::LocalBranch;
use kangentic_git_worktrees::git::remote_worktree::worktree_owner_of;
use kangentic_protocol::wire::messages::CapabilityErrorCode;
use kangentic_protocol::wire::payloads::{MoveTaskRequest, UnsavedWorkRefusal};
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{
    GitPendingChangesResult, Number, OrUnknown, Swimlane, SwimlaneRole, Task,
};
use kangentic_workflows::list_of;
use tokio::sync::oneshot;

use super::known_project::KnownProject;
use crate::app::{Asked, PhoneApp};
use crate::capability_router::{Answer, Refusal};
use crate::phone_tasks::{LinkedPullRequest, UnsavedWorkProbe, Work};

/// Less than a phone waits for its answer.
pub const UNSAVED_WORK_CHECK_TIMEOUT: Duration = Duration::from_secs(6);

const COULD_NOT_CHECK: UnsavedWorkRefusal = UnsavedWorkRefusal {
    uncommitted_file_count: 0.0,
    unpushed_commit_count: 0.0,
};

/// What a column ends when a task comes into it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Teardown {
    /// The worktree and the branch.
    ToDo,
    /// The worktree.
    Done,
}

/// By role, so a renamed To Do counts. From one board's To Do to another's, a task loses nothing.
fn teardown_of(column: &Swimlane, from: Option<&Swimlane>) -> Option<Teardown> {
    let role = |column: &Swimlane| column.role.as_ref().and_then(OrUnknown::known);
    match role(column)? {
        SwimlaneRole::Todo => {
            (from.and_then(role) != Some(SwimlaneRole::Todo)).then_some(Teardown::ToDo)
        }
        SwimlaneRole::Done => Some(Teardown::Done),
    }
}

/// The refusal to send, or `None` when the move may go ahead.
///
/// # Errors
/// When a database cannot be read. Git that cannot be read is a refusal.
pub async fn refuse_move_over_unsaved_work(
    app: &PhoneApp,
    request: &MoveTaskRequest,
    project: &KnownProject,
) -> Result<Option<Answer>, Failure> {
    if request.confirm_unsaved_work == Some(true) {
        return Ok(None);
    }
    let project_id = &project.project_id;
    let target = &request.target_swimlane_id;
    let Some(task) = app.boards.task(project_id, &request.task_id)? else {
        return Ok(None);
    };
    if task.swimlane_id == *target {
        return Ok(None);
    }
    let columns = app.boards.columns(project_id)?;
    let column = |id: &str| columns.iter().find(|column| column.id == id);
    let from = column(&task.swimlane_id);
    let Some(teardown) = column(target).and_then(|column| teardown_of(column, from)) else {
        return Ok(None);
    };
    // The move says itself why the task's workflow does not allow it.
    if app.workflows.refuses_move(project_id, &task, target)? {
        return Ok(None);
    }
    let Some(unsaved) = unsaved_work_of(app, &task, teardown, &project.project_path).await else {
        return Ok(None);
    };
    Ok(Some(Answer::Refused(Refusal {
        error: refusal_text(&unsaved),
        code: Some(CapabilityErrorCode::UnsavedWork),
        payload: Some(serde_json::to_value(unsaved)?),
    })))
}

async fn unsaved_work_of(
    app: &PhoneApp,
    task: &Task,
    teardown: Teardown,
    project_path: &str,
) -> Option<UnsavedWorkRefusal> {
    let probe = start_probe(app, task, teardown, project_path)?;
    let pending = match within_check_timeout(app, probe).await {
        Some(Ok(pending)) => pending,
        Some(Err(error)) => {
            app.reports
                .failed(&*error, &[("stage", "move_unsaved_work")]);
            return Some(COULD_NOT_CHECK);
        }
        None => {
            tracing::warn!(
                "[mobile-bridge] move-task {}: the unsaved-work check took over {}ms, so the move is refused",
                first_units(&task.id, 8),
                UNSAVED_WORK_CHECK_TIMEOUT.as_millis()
            );
            return Some(COULD_NOT_CHECK);
        }
    };
    pending.has_pending_changes.then(|| UnsavedWorkRefusal {
        uncommitted_file_count: pending.uncommitted_file_count.get(),
        unpushed_commit_count: pending.unpushed_commit_count.get(),
    })
}

fn filled(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.is_empty())
}

/// `None` when the column takes nothing from the task.
fn start_probe(
    app: &PhoneApp,
    task: &Task,
    teardown: Teardown,
    project_path: &str,
) -> Option<Work<GitPendingChangesResult>> {
    let tasks = &app.actions.tasks;
    if let Some(worktree) = filled(task.worktree_path.as_ref()) {
        let mut probe = UnsavedWorkProbe {
            owner: Some(worktree_owner_of(task)),
            ..UnsavedWorkProbe::default()
        };
        if teardown == Teardown::Done {
            probe.auto_cleanup = Some(app.boards.settings(project_path).git.auto_cleanup);
            probe.pull_request = Some(linked_pull_request(task));
        }
        return Some(tasks.unsaved_in_worktree(worktree, probe));
    }
    if teardown == Teardown::Done {
        return None;
    }
    let name = filled(task.branch_name.as_ref())?.clone();
    let base_branch =
        filled(task.resolved_base_branch.as_ref()).or(filled(task.base_branch.as_ref()));
    let branch = LocalBranch {
        name,
        base_branch: base_branch
            .cloned()
            .unwrap_or_else(|| app.boards.default_base_branch(project_path)),
    };
    let probe = UnsavedWorkProbe {
        pull_request: Some(linked_pull_request(task)),
        ..UnsavedWorkProbe::default()
    };
    Some(tasks.unsaved_on_branch(project_path, branch, probe))
}

fn linked_pull_request(task: &Task) -> LinkedPullRequest {
    let head_shas = [&task.pr_head_sha, &task.pr_head_local_sha];
    LinkedPullRequest {
        number: task.pr_number,
        state: task.pr_state.clone(),
        url: task.pr_url.clone(),
        head_shas: head_shas
            .into_iter()
            .filter_map(|sha| filled(sha.as_ref()).cloned())
            .collect(),
    }
}

/// `None` when git took too long.
async fn within_check_timeout<T>(app: &PhoneApp, probe: Work<T>) -> Option<Asked<T>> {
    let (expire, expired) = oneshot::channel::<()>();
    let timer = app.timers.after(UNSAVED_WORK_CHECK_TIMEOUT, move || {
        // The probe was faster when nobody listens.
        expire.send(()).ok();
    });
    match select(probe, expired).await {
        Either::Left((answer, _)) => {
            app.timers.clear(timer);
            Some(answer)
        }
        Either::Right(_) => None,
    }
}

fn counted(count: f64, noun: &str) -> Option<String> {
    let ending = if count == 1.0 { "" } else { "s" };
    (count > 0.0).then(|| format!("{} {noun}{ending}", Number::from(count)))
}

fn refusal_text(unsaved: &UnsavedWorkRefusal) -> String {
    let items: Vec<String> = [
        counted(unsaved.uncommitted_file_count, "uncommitted file"),
        counted(unsaved.unpushed_commit_count, "unpushed commit"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if items.is_empty() {
        return "Could not check this task for unsaved work. Finish the move on the desktop."
            .to_owned();
    }
    format!(
        "This task has {}. Finish the move on the desktop.",
        list_of(&items)
    )
}
