//! The commands that change tasks: `task-commands.ts`.

mod create;
mod delete;
mod description;
mod links;
mod moves;
mod other_project;
mod update;

use kangentic_db_repositories::TaskRepository;
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{Task, TaskCreateInput, TaskIssueLinkChanges, TaskUpdateInput};
use serde_json::Value;

use crate::app::PullRequestLookup;
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::task_resolver::resolve_task;

pub(crate) use create::create_task;
pub(crate) use delete::{delete_task, remove_attachment};
pub(crate) use links::{link_issue, link_pr};
pub(crate) use moves::{move_task, reorder_tasks};
pub use other_project::move_task_to_project;
pub(crate) use update::update_task;

/// A task with a title, a description and a column, and nothing else chosen.
pub(crate) fn new_task(title: String, description: String, swimlane_id: String) -> TaskCreateInput {
    TaskCreateInput {
        title,
        description,
        swimlane_id,
        labels: None,
        priority: None,
        external_id: None,
        external_source: None,
        external_repository: None,
        external_url: None,
        issue_links: None,
        base_branch: None,
        use_worktree: None,
        custom_branch_name: None,
        model_override: None,
        effort_override: None,
        agent_override: None,
        permission_mode: None,
        auto_command: None,
        profile_id: None,
        run_mode: None,
        automations_disabled: None,
        pending_attachments: None,
        artifacts: None,
        artifact_source: None,
        dismissed_artifacts: None,
        created_at: None,
        workflow: None,
    }
}

/// An update of the task that changes nothing yet.
fn no_change(id: &str) -> TaskUpdateInput {
    TaskUpdateInput {
        id: id.to_owned(),
        agent_override: None,
        model_override: None,
        effort_override: None,
        permission_mode: None,
        title: None,
        description: None,
        swimlane_id: None,
        position: None,
        agent: None,
        session_id: None,
        worktree_path: None,
        branch_name: None,
        pr_number: None,
        pr_url: None,
        pr_state: None,
        pr_merge_readiness: None,
        pr_head_sha: None,
        pr_head_branch: None,
        pr_head_repository: None,
        pr_maintainer_can_push: None,
        pr_head_local_sha: None,
        head_sha: None,
        pushed_branch: None,
        base_branch: None,
        resolved_base_branch: None,
        use_worktree: None,
        labels: None,
        priority: None,
        profile_id: None,
        run_mode: None,
        automations_disabled: None,
        artifact_changes: None,
        issue_link_changes: None,
    }
}

/// Forgets what was read of the pull request that was linked before.
fn forget_pull_request(update: &mut TaskUpdateInput) {
    update.pr_state = Some(None);
    update.pr_merge_readiness = Some(None);
    // `NO_PR_HEAD`
    update.pr_head_sha = Some(None);
    update.pr_head_branch = Some(None);
    update.pr_head_repository = Some(None);
    update.pr_maintainer_can_push = Some(None);
    update.pr_head_local_sha = Some(None);
}

fn unlink_issues(urls: Vec<String>) -> TaskIssueLinkChanges {
    TaskIssueLinkChanges {
        add: None,
        remove: Some(urls),
    }
}

fn not_found<T>(id: &str) -> Result<T> {
    decline(format!("Task \"{id}\" not found"))
}

/// The task an agent names by its id or its number.
fn task_named(tasks: &TaskRepository<'_>, id: &str) -> Result<Task> {
    match resolve_task(tasks, id)? {
        Some(task) => Ok(task),
        None => not_found(id),
    }
}

/// `readAutomationsDisabledParam`
fn automations_disabled(value: Option<&Value>) -> Result<Option<bool>> {
    match value {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => decline("automationsDisabled must be true or false."),
    }
}

/// `scheduleLinkTimeResolve`: reads the state of a pull request that was just linked.
pub(crate) async fn resolve_link_state(context: CommandContext, task_id: String) {
    let changes = &context.app.task_changes;
    let linked = |task: &Task| changes.pull_request_changed(task);
    let pull_requests = &context.app.pull_requests;
    let resolving = pull_requests.link(&task_id, PullRequestLookup::LinkPass, true, &linked);
    if let Err(error) = resolving.await {
        let id = first_units(&task_id, 8);
        tracing::error!("[pr-linking] link-time resolve failed for task {id}: {error}");
    }
}
