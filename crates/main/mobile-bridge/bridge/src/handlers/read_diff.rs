//! `read-diff`: the changes of a task, or of a project's own folder, and word when they change.

use std::rc::Rc;

use kangentic_automations::app::Failure;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::events::event::{BridgeEvent, DiffSubject};
use kangentic_protocol::events::payloads::DiffFileContent;
use kangentic_protocol::wire::payloads::{
    CapabilityRequestPayload, ReadDiffAction, ReadDiffScope, parse_capability_request_payload,
};
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_types::{GitDiffFilesInput, GitDiffScope, GitFileContentInput, OrUnknown};
use serde_json::Value;

use super::known_project::resolve_known_project;
use super::pull_request_checks::SharedChecks;
use super::send_event::send_event;
use crate::app::PhoneApp;
use crate::capability_router::Answer;
use crate::session::bridge_session::BridgeSession;
use crate::session::subscription_registry::SubscriptionRegistry;

/// How the key of a watched diff begins.
pub const DIFF_KEY_PREFIX: &str = "diff:";

const fn scope_of(scope: ReadDiffScope) -> OrUnknown<GitDiffScope> {
    OrUnknown::Known(match scope {
        ReadDiffScope::Working => GitDiffScope::Working,
        ReadDiffScope::Staged => GitDiffScope::Staged,
        ReadDiffScope::Branch => GitDiffScope::Branch,
    })
}

/// # Errors
/// When the payload is bad, a database cannot be read or git fails.
pub async fn read_diff(
    app: &PhoneApp,
    checks: &Rc<SharedChecks>,
    subscriptions: &SubscriptionRegistry,
    session: &Rc<BridgeSession>,
    payload: &Value,
) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::ReadDiff, payload)?;
    let CapabilityRequestPayload::ReadDiff(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let project_id = request.project_id;
    if let (Some(ReadDiffAction::PullRequestChecks), Some(task_id)) =
        (request.action, &request.task_id)
    {
        return checks.answer_read(app, &project_id, task_id).await;
    }
    let subscription = match &request.task_id {
        Some(task_id) => format!("{DIFF_KEY_PREFIX}{task_id}"),
        // No task is called so.
        None => format!("{DIFF_KEY_PREFIX}project:{project_id}"),
    };
    if request.action == Some(ReadDiffAction::Unsubscribe) {
        subscriptions.remove(&subscription);
        return Ok(Answer::Done(None));
    }
    let Some(project) = resolve_known_project(app.boards.projects(), &project_id)? else {
        return Ok(Answer::refused(format!("No such project: {project_id}")));
    };
    let (project_path, worktree_path, own_base) = if let Some(task_id) = &request.task_id {
        let Some(task) = app.boards.task(&project.project_id, task_id)? else {
            return Ok(Answer::refused(format!("No such task: {task_id}")));
        };
        (project.project_path, task.worktree_path, task.base_branch)
    } else {
        // As the Changes tab of a Command Terminal shows it.
        let root = resolve_project_root(&project.project_path).to_owned();
        (root, None, None)
    };
    let base_branch = own_base
        .filter(|branch| !branch.is_empty())
        .unwrap_or_else(|| app.boards.default_base_branch(&project_path));
    let git_directory = worktree_path.as_ref().unwrap_or(&project_path).clone();
    let scope = request.scope.map(scope_of);
    let list = GitDiffFilesInput {
        worktree_path: worktree_path.clone(),
        project_path: project_path.clone(),
        base_branch: base_branch.clone(),
        scope: scope.clone(),
        commit_oid: None,
        range: None,
    };
    let listed = app.diffs.files(&git_directory, list).await?;

    if let Some(file_path) = request.file_path.filter(|path| !path.is_empty()) {
        let Some(file) = listed.files.into_iter().find(|file| file.path == file_path) else {
            return Ok(Answer::refused(format!(
                "No such file in the diff: {file_path}"
            )));
        };
        // Its bytes read as text would only fill the line.
        if file.binary {
            return Answer::done(&DiffFileContent {
                original: String::new(),
                modified: String::new(),
                language: "plaintext".to_owned(),
            });
        }
        let content = GitFileContentInput {
            worktree_path,
            project_path,
            base_branch,
            file_path,
            status: file.status,
            old_path: file.old_path,
            scope,
            commit_oid: None,
            range: None,
        };
        return Answer::done(&app.diffs.file_content(&git_directory, content).await?);
    }

    let subject = match request.task_id {
        Some(task_id) => DiffSubject::Task { task_id },
        None => DiffSubject::Project {
            project_id: project.project_id,
        },
    };
    let (reports, phone) = (Rc::clone(&app.reports), Rc::clone(session));
    let on_change = Rc::new(move || {
        let subject = subject.clone();
        send_event(
            &phone,
            &*reports,
            BridgeEvent::Diff {
                subject,
                payload: (),
            },
        );
    });
    let stop = app.diffs.watch(&git_directory, on_change);
    subscriptions.set(&subscription, stop);
    Answer::done(&listed)
}
