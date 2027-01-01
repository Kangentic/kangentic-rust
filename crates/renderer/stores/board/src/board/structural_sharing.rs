//! Keeps the rows a fresh list did not change, so only the cards that differ draw again.

use std::collections::HashMap;

use kangentic_shared_content::automations::filter::task_filter_to_json;
use kangentic_shared_types::{LocalArtifactSummary, Swimlane, Task, TaskArtifact, TaskIssueLink};
use serde::Serialize;

use crate::Shared;

fn share_by_contents<T>(
    previous: &[Shared<T>],
    next: Vec<Shared<T>>,
    id_of: impl Fn(&T) -> &str,
    contents_match: impl Fn(&T, &T) -> bool,
) -> Vec<Shared<T>> {
    if previous.is_empty() {
        return next;
    }
    let by_id: HashMap<&str, &Shared<T>> = previous.iter().map(|row| (id_of(row), row)).collect();
    next.into_iter()
        .map(|candidate| match by_id.get(id_of(&candidate)) {
            Some(prior) if **prior == candidate || contents_match(prior, &candidate) => {
                Shared::clone(prior)
            }
            _ => candidate,
        })
        .collect()
}

/// `next`, with the row from `previous` wherever the two hold the same.
#[must_use]
pub fn share_tasks(previous: &[Shared<Task>], next: Vec<Shared<Task>>) -> Vec<Shared<Task>> {
    share_by_contents(previous, next, |task| &task.id, task_contents_match)
}

/// The same for columns. It gives back `previous` itself when no row changed.
#[must_use]
pub fn share_swimlanes(
    previous: &Shared<Vec<Shared<Swimlane>>>,
    next: Vec<Shared<Swimlane>>,
) -> Shared<Vec<Shared<Swimlane>>> {
    let shared = share_by_contents(previous, next, |lane| &lane.id, swimlane_contents_match);
    keep_if_unchanged(previous, shared)
}

/// `previous` when `next` is the same rows in the same order.
#[must_use]
pub fn keep_if_unchanged<T>(
    previous: &Shared<Vec<Shared<T>>>,
    next: Vec<Shared<T>>,
) -> Shared<Vec<Shared<T>>> {
    if **previous == next {
        previous.clone()
    } else {
        Shared::new(next)
    }
}

/// `previous` when `next` writes the same JSON.
#[must_use]
pub fn keep_if_same_json<T: Serialize>(previous: &Shared<T>, next: T) -> Shared<T> {
    let same = match (
        serde_json::to_string(&**previous),
        serde_json::to_string(&next),
    ) {
        (Ok(previous), Ok(next)) => previous == next,
        _ => false,
    };
    if same {
        previous.clone()
    } else {
        Shared::new(next)
    }
}

macro_rules! same_fields {
    ($previous:ident, $next:ident: $($field:ident),+ $(,)?) => {
        $($previous.$field == $next.$field)&&+
    };
}

/// Whether two rows of one task look the same. The original lists the fields one by one, and leaves some
/// out: what is not here changes nothing on the board by itself.
fn task_contents_match(previous: &Task, next: &Task) -> bool {
    same_fields!(previous, next:
        id, display_id, title, description, swimlane_id, position, agent, session_id, worktree_path,
        worktree_folder, worktree_skip_reason, branch_name, base_branch, resolved_base_branch, use_worktree,
        pr_number, pr_url, pr_state, pr_merge_readiness, pr_head_sha, pr_head_branch, pr_head_repository,
        pr_maintainer_can_push, pr_head_local_sha, head_sha, pushed_branch, external_id, external_source,
        external_url, external_repository, priority, model_override, effort_override, agent_override,
        permission_mode, auto_command, profile_id, attachment_count, run_mode, automations_disabled,
        auto_command_state, auto_command_text, auto_command_error, auto_command_at, detail_view_state,
        archived_at, created_at, updated_at, workflow_id, workflow_project_id, route_start_swimlane_id,
        route_last_swimlane_id, canvas_x, canvas_y, plan_approval, labels, skipped_swimlane_ids,
        wait_swimlane_ids,
    ) && same_list(&previous.artifacts, &next.artifacts, same_artifact)
        && same_list(
            previous.local_artifacts.as_deref().unwrap_or_default(),
            next.local_artifacts.as_deref().unwrap_or_default(),
            same_local_artifact,
        )
        && same_list(&previous.issue_links, &next.issue_links, same_issue_link)
}

fn same_list<T>(previous: &[T], next: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
    previous.len() == next.len()
        && previous
            .iter()
            .zip(next)
            .all(|(before, after)| same(before, after))
}

fn same_issue_link(before: &TaskIssueLink, after: &TaskIssueLink) -> bool {
    same_fields!(before, after: url, title, display_id)
}

fn same_artifact(before: &TaskArtifact, after: &TaskArtifact) -> bool {
    same_fields!(before, after: url, name, source, added_at, account_id)
}

fn same_local_artifact(before: &LocalArtifactSummary, after: &LocalArtifactSummary) -> bool {
    let published = |artifact: &LocalArtifactSummary| {
        artifact.published.as_ref().map(|published| {
            (
                published.url.clone(),
                published.version,
                published.account_id.clone(),
            )
        })
    };
    same_fields!(before, after:
        id, name, kind, latest_version, original_kind, updated_at, original_url, created_at,
    ) && published(before) == published(after)
}

fn swimlane_contents_match(previous: &Swimlane, next: &Swimlane) -> bool {
    same_fields!(previous, next:
        id, board_id, name, description, role, position, color, icon, is_archived, is_ghost, permission_mode, auto_spawn,
        auto_command, auto_command_mode, first_message_enabled, first_message, first_message_condition,
        plan_exit_target_id, plan_approval, agent_override, model_override, effort_override, handoff_context,
        max_agents, session_target, session_spawn_strategy, created_at,
    ) && task_filter_to_json(previous.first_message_filter.as_ref())
        == task_filter_to_json(next.first_message_filter.as_ref())
}
