//! `link_pr` and `link_issue`

use std::cell::Cell;

use kangentic_git_core::push_command::is_safe_branch_name;
use kangentic_pr::readiness_note::pr_readiness_note;
use kangentic_shared_content::artifacts::platforms::parse_artifact_url;
use kangentic_shared_domain::git::{pr_number_from_url, pull_request_url_without_suffix};
use kangentic_shared_domain::issue_links::{
    is_same_pull_request, issue_link_key, parse_issue_or_pull_request_link,
};
use kangentic_shared_domain::js::{first_units, trim};
use kangentic_shared_types::{
    OrUnknown, PRLinkStatus, ResolveIssueLinkResult, Task, TaskIssueLink, TaskIssueLinkChanges,
    TaskUpdateInput,
};
use serde_json::{Value, json};

use super::{forget_pull_request, task_named, unlink_issues};
use crate::app::PullRequestLookup;
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::{filled, rewritten};
use crate::params::Params;
use crate::response::CommandResponse;

/// `describeSearchedAnchors`: what a pull request was looked for by.
fn searched_anchors(task: &Task) -> String {
    let mut anchors = Vec::new();
    if let Some(number) = task.pr_number {
        anchors.push(format!("PR #{number}"));
    }
    if filled(task.worktree_path.as_ref()).is_some() {
        anchors.push("its worktree branch".to_owned());
    } else if let Some(branch) = filled(task.branch_name.as_ref()) {
        anchors.push(format!("branch \"{branch}\""));
    }
    if let Some(branch) = filled(task.pushed_branch.as_ref()) {
        anchors.push(format!("pushed branch \"{branch}\""));
    }
    if let Some(commit) = filled(task.head_sha.as_ref()) {
        anchors.push(format!("commit {}", first_units(commit, 7)));
    }
    anchors.join(", ")
}

/// The branch the work was pushed to. Empty when the call names none.
fn pushed_branch<'a>(params: Params<'a>, task: &Task, context: &CommandContext) -> Result<&'a str> {
    let branch = trim(params.text("branch").unwrap_or_default());
    if let Some(given) = params.value("branch").filter(|given| *given != "")
        && !is_safe_branch_name(branch)
    {
        return decline(format!(
            "branch {} is not a valid git branch name. Pass the remote branch the work was pushed to, for example \"feature/my-change\".",
            rewritten(given)
        ));
    }
    let own_base = filled(task.base_branch.as_ref()).or(filled(task.resolved_base_branch.as_ref()));
    let base = own_base
        .map(str::to_owned)
        .or_else(|| context.app.settings.default_base_branch());
    if !branch.is_empty() && base.as_deref() == Some(branch) {
        return decline(format!(
            "branch \"{branch}\" is this task's base branch, not a PR source branch. Pass the branch the work was pushed to, or omit branch to resolve from what is already recorded."
        ));
    }
    Ok(branch)
}

/// Writes the pull request to the task. `None` when it is the one the task has.
async fn write_link(
    pr_url: &str,
    given: &str,
    task: &Task,
    context: &CommandContext,
) -> Result<Option<Task>> {
    let number = pr_number_from_url(pr_url)
        .filter(|_| context.app.pull_requests.is_pull_request_url(pr_url));
    let Some(number) = number else {
        return decline(format!(
            "prUrl {} is not a pull request link Kangentic can read. Pass a GitHub, GitLab, Azure DevOps or Bitbucket pull request URL, such as https://github.com/owner/repo/pull/123.",
            json!(given)
        ));
    };
    if task.pr_url.as_deref() == Some(pr_url) && task.pr_number == Some(number) {
        return Ok(None);
    }
    let servers = context.app.issue_links.ready_servers().await;
    let same_links = task
        .issue_links
        .iter()
        .filter(|link| is_same_pull_request(&link.url, Some(pr_url), &servers, parse_artifact_url))
        .map(|link| link.url.clone());
    let same_links: Vec<String> = same_links.collect();
    let mut update = TaskUpdateInput::no_change(&task.id);
    update.pr_url = Some(Some(pr_url.to_owned()));
    update.pr_number = Some(Some(number));
    forget_pull_request(&mut update);
    update.issue_link_changes = (!same_links.is_empty()).then(|| unlink_issues(same_links));
    let database = context.database()?;
    Ok(Some(context.tasks(&database).update(update)?))
}

pub(crate) async fn link_pr(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(task_id) = params.filled("taskId") else {
        return decline("taskId is required");
    };
    let mut task = {
        let database = context.database()?;
        task_named(&context.tasks(&database), task_id)?
    };
    let branch = pushed_branch(params, &task, context)?;
    let is_known = [&task.branch_name, &task.pushed_branch]
        .into_iter()
        .any(|known| known.as_deref() == Some(branch));
    if !branch.is_empty() && !is_known {
        let mut update = TaskUpdateInput::no_change(&task.id);
        update.pushed_branch = Some(Some(branch.to_owned()));
        let database = context.database()?;
        task = context.tasks(&database).update(update)?;
    }
    let given_url = params.text("prUrl").unwrap_or_default();
    let pr_url = pull_request_url_without_suffix(trim(given_url));
    let mut wrote_link = false;
    if !pr_url.is_empty()
        && let Some(linked) = write_link(pr_url, given_url, &task, context).await?
    {
        task = linked;
        wrote_link = true;
    }

    let changes = &context.app.task_changes;
    let is_announced = Cell::new(false);
    let linked = |task: &Task| {
        is_announced.set(true);
        changes.updated(task);
    };
    let pull_requests = &context.app.pull_requests;
    let keep = !pr_url.is_empty();
    let result = pull_requests
        .link(&task.id, PullRequestLookup::Agent, keep, &linked)
        .await;
    if wrote_link && !is_announced.get() {
        let found = result.as_ref().ok().and_then(|result| result.task.as_ref());
        changes.updated(found.unwrap_or(&task));
    }
    let result = match result {
        Ok(result) => result,
        Err(error) => return decline(format!("PR resolution failed: {error}")),
    };
    let title = &task.title;
    match result.status {
        PRLinkStatus::Linked | PRLinkStatus::Unchanged => {
            Ok(linked_answer(title, result.task.as_ref()))
        }
        PRLinkStatus::ResolverUnavailable => decline(
            result
                .message
                .unwrap_or_else(|| "No PR resolver available for this repository".to_owned()),
        ),
        PRLinkStatus::TransientError => {
            decline(result.message.unwrap_or_else(|| {
                "Temporary error while resolving the PR - try again.".to_owned()
            }))
        }
        PRLinkStatus::NoAnchor => decline(format!(
            "\"{title}\" has nothing recorded to search by: no pull request number, worktree, branch, commit, or pushed branch. Pass branch (the remote branch the work was pushed to) to kangentic_link_pr, or set prUrl or prNumber with kangentic_update_task, then call kangentic_link_pr again."
        )),
        PRLinkStatus::NotFound if keep => decline(format!(
            "No pull request was found at {pr_url}. It is kept as \"{title}\"'s pull request; pass the right prUrl to replace it, or clear it with kangentic_update_task."
        )),
        PRLinkStatus::NotFound => {
            let mut searched = searched_anchors(result.task.as_ref().unwrap_or(&task));
            if !searched.is_empty() {
                searched = format!(" (searched by {searched})");
            }
            Ok(CommandResponse::told(
                format!("No PR found for \"{title}\"{searched}."),
                json!({ "id": task.id, "linked": false }),
            ))
        }
    }
}

fn linked_answer(title: &str, task: Option<&Task>) -> CommandResponse {
    let state = task.and_then(|task| task.pr_state.as_ref());
    let readiness = task.and_then(|task| task.pr_merge_readiness.as_ref());
    let readiness = pr_readiness_note(state, readiness);
    let number = match task {
        // The original writes its missing values out here.
        None => "undefined".to_owned(),
        Some(task) => task
            .pr_number
            .map_or_else(|| "null".to_owned(), |number| number.to_string()),
    };
    let data = task.map_or_else(
        || json!({}),
        |task| {
            json!({
                "id": task.id,
                "displayId": task.display_id,
                "prUrl": task.pr_url,
                "prNumber": task.pr_number,
                "prState": task.pr_state,
                "prMergeReadiness": task.pr_merge_readiness,
            })
        },
    );
    let state = state.map_or("open", OrUnknown::as_str);
    CommandResponse::told(
        format!("PR #{number} ({state}{readiness}) linked to \"{title}\"."),
        data,
    )
}

/// `describeIssueLinks`
fn issue_names(links: &[TaskIssueLink]) -> String {
    if links.is_empty() {
        return "none".to_owned();
    }
    let names: Vec<&str> = links.iter().map(|link| link.display_id.as_str()).collect();
    names.join(", ")
}

fn issues_of(task: &Task) -> Value {
    json!({ "id": task.id, "displayId": task.display_id, "issueLinks": task.issue_links })
}

pub(crate) async fn link_issue(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let issue = trim(params.text("issue").unwrap_or_default());
    let Some(task_id) = params.filled("taskId") else {
        return decline("taskId is required");
    };
    if issue.is_empty() {
        return decline("issue is required: an issue URL or #number.");
    }
    let task = {
        let database = context.database()?;
        task_named(&context.tasks(&database), task_id)?
    };
    if params.given("remove") == Some(&Value::Bool(true)) {
        return unlink_issue(issue, &task, context).await;
    }
    let own_pull_request = task.pr_url.as_deref();
    let resolving =
        context
            .app
            .issue_links
            .resolve(issue, context.project_path(), own_pull_request);
    let link = match resolving.await {
        ResolveIssueLinkResult::Ok { link, .. } => link,
        ResolveIssueLinkResult::Failed { message, .. } => return decline(message),
    };
    let key = issue_link_key(&link.url);
    let (current, updated) = {
        let database = context.database()?;
        let tasks = context.tasks(&database);
        let Some(current) = tasks.get_by_id(&task.id)? else {
            return decline(format!(
                "Task \"{task_id}\" was deleted while its issue was looked up."
            ));
        };
        if current
            .issue_links
            .iter()
            .any(|existing| issue_link_key(&existing.url) == key)
        {
            return Ok(CommandResponse::told(
                format!(
                    "{} is already linked to \"{}\".",
                    link.display_id, current.title
                ),
                issues_of(&current),
            ));
        }
        let mut update = TaskUpdateInput::no_change(&current.id);
        update.issue_link_changes = Some(TaskIssueLinkChanges {
            add: Some(vec![link.clone()]),
            remove: None,
        });
        let updated = tasks.update(update)?;
        (current, updated)
    };
    context.app.task_changes.updated(&updated);
    let title = match filled(link.title.as_ref()) {
        Some(title) => format!(" ({title})"),
        None => " (its title could not be read yet; it fills in later)".to_owned(),
    };
    Ok(CommandResponse::told(
        format!(
            "Linked {}{title} to \"{}\": {}",
            link.display_id, current.title, link.url
        ),
        issues_of(&updated),
    ))
}

/// The link that `issue` means: a link's URL, or its number when only one has it.
fn link_to_remove<'a>(
    issue: &str,
    canonical_url: Option<&str>,
    task: &'a Task,
) -> Result<&'a TaskIssueLink> {
    let links = &task.issue_links;
    let same_url =
        |link: &&TaskIssueLink| link.url == issue || Some(link.url.as_str()) == canonical_url;
    let key = canonical_url.map(issue_link_key);
    let same_key = |link: &&TaskIssueLink| Some(issue_link_key(&link.url)) == key;
    if let Some(link) = links
        .iter()
        .find(same_url)
        .or_else(|| links.iter().find(same_key))
    {
        return Ok(link);
    }
    let named: Vec<&TaskIssueLink> = links
        .iter()
        .filter(|link| link.display_id == issue)
        .collect();
    match named[..] {
        [link] => Ok(link),
        [] => decline(format!(
            "\"{}\" has no issue link matching {}. Its issues: {}. Pass one of those, or its URL.",
            task.title,
            json!(issue),
            issue_names(links)
        )),
        _ => {
            let choices = named.iter().map(|link| {
                let place = link
                    .repository
                    .as_deref()
                    .unwrap_or_else(|| link.tracker.as_str());
                format!("{} in {place}: {}", link.display_id, link.url)
            });
            let choices: Vec<String> = choices.collect();
            decline(format!(
                "\"{}\" has more than one issue {issue} ({}). Pass the URL of the one to remove.",
                task.title,
                choices.join("; ")
            ))
        }
    }
}

async fn unlink_issue(
    issue: &str,
    task: &Task,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let servers = context.app.issue_links.ready_servers().await;
    let parsed = parse_issue_or_pull_request_link(issue, &servers, parse_artifact_url);
    let canonical_url = parsed.map(|link| link.url);
    let target = link_to_remove(issue, canonical_url.as_deref(), task)?;
    let mut update = TaskUpdateInput::no_change(&task.id);
    update.issue_link_changes = Some(unlink_issues(vec![target.url.clone()]));
    let updated = {
        let database = context.database()?;
        context.tasks(&database).update(update)?
    };
    context.app.task_changes.updated(&updated);
    Ok(CommandResponse::told(
        format!(
            "Removed issue {} from \"{}\". Its issues: {}.",
            target.display_id,
            task.title,
            issue_names(&updated.issue_links)
        ),
        issues_of(&updated),
    ))
}
