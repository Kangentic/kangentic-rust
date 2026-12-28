//! `task-crud.ts`: makes, changes and deletes tasks.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{Either, LocalBoxFuture, select};
use futures_util::{StreamExt, stream};
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::issue_links::canonical_issue_links;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::OnboardingMilestone;
use kangentic_db_repositories::{NewAttachment, TaskRepository};
use kangentic_diagnostics::event_loop_lag::time_sync_work;
use kangentic_git_core::git_checks::is_auto_generated_branch;
use kangentic_ipc_helpers::agent_spawn::SpawnRequest;
use kangentic_ipc_helpers::spawn_failure::{LaunchReports, PreflightFailure, SpawnFailureStep};
use kangentic_ipc_helpers::task_delete::{AskedTaskIds, drain_auto_name_asked_ids};
use kangentic_ipc_helpers::task_git::SharedTask;
use kangentic_ipc_helpers::task_git::notices::SpawnNotices;
use kangentic_ipc_helpers::task_profile::{BoardProfileList, load_task_profile};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_content::board::task_description_limit::task_description_refusal;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    LaunchStartPath, OrUnknown, ResolveIssueLinkResult, SessionStatus, Swimlane, Task,
    TaskArtifactChanges, TaskArtifactInput, TaskArtifactSource, TaskBulkDeleteFailure,
    TaskBulkDeleteProgress, TaskBulkDeleteResult, TaskCreateInput,
    TaskCreateInputPendingAttachment, TaskIssueLinkChanges, TaskUpdateInput,
};
use kangentic_transition_engine::column_strategy::apply_profile_to_lane;
use kangentic_transition_engine::spawn_progress::SpawnProgress;
use serde_json::Value;

use crate::app::{
    Background, Failure, HANDLER_STEP, KeptRepos, MainWindow, ProjectContext, ProjectRepos,
    Reports, SenderPage, Sessions, TaskBoardChange, TaskLocks, TaskWriteAnnouncer,
};
use crate::task_parts::{
    AddedArtifacts, BranchRenames, BulkDeletePage, IssueLinks, LinkedPullRequests, TaskAgents,
    TaskCounts, TaskEnds, TaskStarts, TaskWorkflows, detach, filled,
};

/// How many tasks are deleted at once.
const BULK_DELETE_CONCURRENCY: usize = 2;

/// How long the window hears nothing new of tasks that are deleted.
const PROGRESS_THROTTLE_MS: f64 = 100.0;

/// How long the row of a deleted task waits for what is cleaned up with it.
const TASK_CLEANUP_TIMEOUT: Duration = Duration::from_secs(60);

/// The cleanup of a task took too long. It goes on, and the task's row goes without it.
#[derive(Debug, thiserror::Error)]
#[error("Timed out after {}ms: cleanupTaskResources for task {task}", TASK_CLEANUP_TIMEOUT.as_millis())]
struct CleanupTimeoutError {
    task: String,
}

/// `registerTaskCrudHandlers`
#[derive(Clone)]
pub struct TaskCrudMessages {
    pub repos: ProjectRepos,
    pub files: Arc<dyn Files>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
    pub announcer: TaskWriteAnnouncer,
    pub locks: Rc<dyn TaskLocks>,
    pub window: Rc<dyn MainWindow>,
    pub page: Rc<dyn BulkDeletePage>,

    pub profiles: Rc<dyn BoardProfileList>,
    pub starts: Rc<dyn TaskStarts>,
    pub progress: Rc<SpawnProgress>,
    pub notices: Rc<SpawnNotices>,
    pub launches: Rc<dyn LaunchReports>,
    pub counts: Rc<dyn TaskCounts>,

    pub sessions: Rc<dyn Sessions>,
    pub agents: Rc<dyn TaskAgents>,
    pub workflows: Rc<dyn TaskWorkflows>,
    pub renames: Rc<dyn BranchRenames>,
    pub issue_links: Rc<dyn IssueLinks>,
    pub pull_requests: Rc<dyn LinkedPullRequests>,
    pub artifacts: Rc<dyn AddedArtifacts>,

    pub ends: Rc<dyn TaskEnds>,
    pub asked: Rc<dyn AskedTaskIds>,
}

/// `chosenArtifactInputs`: only the main process says who named an artifact, and whose it is.
fn chosen_artifact_inputs(inputs: Vec<TaskArtifactInput>) -> Vec<TaskArtifactInput> {
    let chosen = |input: TaskArtifactInput| TaskArtifactInput {
        name_from: None,
        account_id: None,
        ..input
    };
    inputs.into_iter().map(chosen).collect()
}

/// `assertDescriptionFits`
fn check_description(
    description: Option<&str>,
    previous: Option<&str>,
) -> Result<(), RefusalError> {
    let refusal =
        description.and_then(|description| task_description_refusal(description, previous));
    refusal.map_or(Ok(()), |refusal| Err(RefusalError::new(refusal)))
}

/// Whether the change puts a pull request on the task.
fn links_pull_request(input: &TaskUpdateInput) -> bool {
    let url = input.pr_url.as_ref().and_then(Option::as_deref);
    let number = input.pr_number.flatten();
    url.is_some_and(|url| !js::trim(url).is_empty())
        || number.is_some_and(|number| number.get().is_finite())
}

/// Whether JavaScript takes a value for true.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// The tasks of one call that are deleted, as far as they are.
struct Deleting {
    total: usize,
    completed: Cell<usize>,
    last_sent_at: Cell<f64>,
    failures: RefCell<Vec<TaskBulkDeleteFailure>>,
}

impl Deleting {
    fn fail(&self, id: &str, error: String) {
        let id = id.to_owned();
        self.failures
            .borrow_mut()
            .push(TaskBulkDeleteFailure { id, error });
    }
}

/// What is left of a task whose row is deleted.
struct Deleted {
    task: Option<Task>,
    cleanup_error: Option<Failure>,
}

impl TaskCrudMessages {
    /// `resolveProjectContext`, and a refusal when no project is meant.
    fn project(&self, project_id: Option<&str>) -> Result<(ProjectContext, String), Failure> {
        let project = self.repos.context(project_id)?;
        // Refuses too when the project's database does not open.
        drop(self.repos.of(project.project_id.as_deref())?);
        // An empty id names no project, and the rows are then those of the open one.
        let id = project.project_id.clone().or_else(|| self.repos.open.id());
        Ok((project, id.unwrap_or_default()))
    }

    fn announce(
        &self,
        sender: Option<SenderPage>,
        project: &ProjectContext,
        change: BoardChange,
        ids: Vec<String>,
    ) {
        let change = TaskBoardChange { change, ids };
        self.announcer
            .task_write(sender, project.project_id.as_deref(), Some(&change));
    }

    /// `IPC.TASK_LIST`, of the project that is open.
    ///
    /// # Errors
    /// When no project is open, or its tasks cannot be read.
    pub fn list(&self, swimlane_id: Option<&str>) -> Result<Vec<Task>, Failure> {
        let repos = self.repos.of(None)?;
        Ok(time_sync_work("ipc:task:list", || {
            repos.tasks().list(swimlane_id)
        })?)
    }

    /// `IPC.TASK_CREATE`
    ///
    /// # Errors
    /// A refusal, or that the task or an attachment could not be stored. An agent that does not start is told
    /// another way.
    pub async fn create(
        &self,
        sender: Option<SenderPage>,
        mut input: TaskCreateInput,
        project_id: Option<&str>,
    ) -> Result<Task, Failure> {
        let (project, id) = self.project(project_id)?;
        let attachments = input.pending_attachments.take().unwrap_or_default();
        input.artifact_source = None;
        input.artifacts = input.artifacts.map(chosen_artifact_inputs);
        check_description(Some(&input.description), None)?;
        let task = self.repos.of(Some(&id))?.tasks().create(input)?;
        self.counts.milestone(OnboardingMilestone::FirstTask);
        let created = self.finish_create(&project, &id, &task, &attachments).await;
        self.announce(sender, &project, BoardChange::TaskCreated, vec![task.id]);
        created
    }

    /// Stores what came with the new task, and starts its agent when its column does that.
    async fn finish_create(
        &self,
        project: &ProjectContext,
        project_id: &str,
        task: &Task,
        attachments: &[TaskCreateInputPendingAttachment],
    ) -> Result<Task, Failure> {
        let path = filled(project.project_path.as_deref());
        let lane = {
            let repos = self.repos.of(Some(project_id))?;
            for attachment in path.map_or(&[][..], |_| attachments) {
                let file = NewAttachment {
                    filename: &attachment.filename,
                    base64_data: &attachment.data,
                    media_type: &attachment.media_type,
                };
                repos
                    .attachments()
                    .add(path.unwrap_or_default(), &task.id, file)?;
            }
            let lane = repos.swimlanes().get_by_id(&task.swimlane_id)?;
            let profile = load_task_profile(
                &*self.profiles,
                &task.id,
                task.profile_id.as_deref(),
                project.project_path.as_deref(),
            );
            apply_profile_to_lane(lane.as_ref(), profile.as_ref(), None)
                .map(std::borrow::Cow::into_owned)
        };
        let shared: SharedTask = Rc::new(RefCell::new(task.clone()));
        let starts =
            |lane: &Swimlane| lane.auto_spawn && path.is_some() && project.project_id.is_some();
        if let Some(lane) = lane.filter(starts) {
            let _lock = self.locks.lock(&task.id).await;
            self.start(project, project_id, &shared, lane).await;
            self.progress.clear(&task.id);
        }
        let stored = self.repos.kept(project_id)?.tasks().get_by_id(&task.id)?;
        Ok(stored.unwrap_or_else(|| shared.borrow().clone()))
    }

    /// The worktree, the branch and the agent of a new task. What fails is told on the task's card.
    async fn start(
        &self,
        project: &ProjectContext,
        project_id: &str,
        shared: &SharedTask,
        lane: Swimlane,
    ) {
        let blocked = |step, error: &Failure| {
            let (task, start) = (shared.borrow().clone(), LaunchStartPath::Board);
            self.notices
                .spawn_blocked(&task, step, &**error, Some(project_id), start);
        };
        let on_progress = self.progress.callback(&shared.borrow().id);
        let made = self
            .starts
            .ensure_worktree(project, shared, Some(on_progress.clone()));
        if let Err(error) = made.await {
            tracing::error!("[TASK_CREATE] Worktree creation failed: {error}");
            return blocked(SpawnFailureStep::Worktree, &error);
        }
        let task = shared.borrow().clone();
        let checked_out = self.starts.ensure_branch(project, &task, Some(on_progress));
        if let Err(error) = checked_out.await {
            tracing::error!("[TASK_CREATE] Branch checkout failed: {error}");
            return blocked(SpawnFailureStep::Checkout, &error);
        }
        let (chosen, of_lane) = (task.agent_override.clone(), lane.agent_override.clone());
        let request = SpawnRequest::new(project_id, project.project_path.as_deref(), task, lane);
        if let Err(error) = self.starts.spawn(request).await {
            tracing::error!("[TASK_CREATE] Failed to start session: {error}");
            let agent = self
                .agent_now(project_id, &shared.borrow().id)
                .or(chosen)
                .or(of_lane);
            let agent = agent.unwrap_or_else(|| "default".to_owned());
            let props = [("agent", agent.as_str()), ("reason", "create_spawn")];
            let props = props.map(|(name, value)| (name.to_owned(), value.into()));
            self.counts.event("spawn_failed", UmamiProps::from(props));
            self.launches.preflight(PreflightFailure {
                cause: "create_spawn",
                error: &*error,
                agent: Some(&agent),
                start_path: LaunchStartPath::Board,
                already_counted: true,
            });
        }
    }

    /// The agent of a task as it is stored now. Its first start writes down the one it took.
    fn agent_now(&self, project_id: &str, task_id: &str) -> Option<String> {
        let repos = self.repos.kept(project_id).ok()?;
        repos.tasks().get_by_id(task_id).ok()??.agent_override
    }

    /// `IPC.TASK_UPDATE`
    ///
    /// # Errors
    /// A refusal, or that the task cannot be read or written.
    pub async fn update(
        &self,
        sender: Option<SenderPage>,
        mut input: TaskUpdateInput,
        project_id: Option<&str>,
    ) -> Result<Task, Failure> {
        let (project, id) = self.project(project_id)?;
        let existing = self.repos.of(Some(&id))?.tasks().get_by_id(&input.id)?;
        let previous = existing.as_ref().map(|task| task.description.as_str());
        check_description(input.description.as_deref(), previous)?;
        if let (Some(true), Some(existing)) = (input.automations_disabled, &existing)
            && project.project_id.is_some()
            && let Some(refusal) = self.workflows.hold_refusal(existing, &id)
        {
            return Err(RefusalError::new(refusal).into());
        }
        if let (Some(title), Some(existing), Some(path)) = (
            &input.title,
            &existing,
            filled(project.project_path.as_deref()),
        ) && let Some(branch_name) = self.rename_branch(path, existing, title).await?
        {
            input.branch_name = Some(Some(branch_name));
        }
        if let Some(changes) = input.artifact_changes.take() {
            input.artifact_changes = Some(TaskArtifactChanges {
                add: changes.add.map(chosen_artifact_inputs),
                source: Some(OrUnknown::Known(TaskArtifactSource::User)),
                ..changes
            });
        }
        if let Some(changes) = &mut input.issue_link_changes {
            self.read_again(changes).await?;
        }
        let (task_id, links) = (input.id.clone(), links_pull_request(&input));
        let changes_artifacts = input.artifact_changes.is_some();
        let updated = {
            let repos = self.repos.kept(&id)?;
            time_sync_work("ipc:task:update", || repos.tasks().update(input))?
        };
        if changes_artifacts {
            let before = existing.as_ref().map_or(&[][..], |task| &task.artifacts);
            self.artifacts
                .report(before, &updated.artifacts, TaskArtifactSource::User);
        }
        if links {
            self.look_up_pull_request(&project, &task_id);
        }
        self.workflows
            .task_changed(Some(&updated), project.project_id.as_deref());
        self.announce(sender, &project, BoardChange::TaskUpdated, vec![task_id]);
        Ok(updated)
    }

    /// Names the branch after the task's new title, when the app named it after the old one. An agent that works
    /// keeps its branch, and so does a pull request.
    async fn rename_branch(
        &self,
        project_path: &str,
        task: &Task,
        title: &str,
    ) -> Result<Option<String>, Failure> {
        let (Some(branch_name), Some(worktree_path)) = (
            filled(task.branch_name.as_deref()),
            filled(task.worktree_path.as_deref()),
        ) else {
            return Ok(None);
        };
        let follows_title = is_auto_generated_branch(branch_name, &task.id, &task.title)
            && title != task.title
            && !title.is_empty()
            && filled(task.pr_url.as_deref()).is_none();
        if !follows_title {
            return Ok(None);
        }
        let short_id = js::first_units(&task.id, 8);
        let runs = |status| matches!(status, SessionStatus::Running | SessionStatus::Queued);
        let sessions = self.sessions.list();
        let session = sessions
            .iter()
            .find(|session| session.task_id == task.id && runs(session.status));
        if session.is_some_and(|session| is_active(self.agents.activity(&session.id))) {
            tracing::info!(
                "[TASK_UPDATE] Skipping branch rename - task {short_id} agent is thinking"
            );
            return Ok(None);
        }
        if !self.files.exists(worktree_path) {
            tracing::info!(
                "[TASK_UPDATE] Skipping branch rename - worktree path missing: {worktree_path}"
            );
            return Ok(None);
        }
        let label = format!("rename-branch:{short_id}");
        let renaming = self
            .renames
            .rename(project_path, &task.id, branch_name, title, label);
        let renamed = renaming.await?.filter(|name| !name.is_empty());
        match &renamed {
            Some(new_name) => {
                tracing::info!("[TASK_UPDATE] Branch renamed: {branch_name} -> {new_name}");
            }
            None => {
                tracing::info!(
                    "[TASK_UPDATE] Branch rename skipped (same slug or failed) for {branch_name}"
                )
            }
        }
        Ok(renamed)
    }

    /// The links that a page sent, each read again from its own address.
    async fn read_again(&self, changes: &mut TaskIssueLinkChanges) -> Result<(), Failure> {
        if let Some(add) = &changes.add {
            let servers = self.issue_links.servers().await;
            let links = add.iter().map(serde_json::to_value);
            let links = links.collect::<Result<Vec<Value>, _>>()?;
            changes.add = Some(canonical_issue_links(&links, &servers));
        }
        Ok(())
    }

    /// It goes on by itself.
    fn look_up_pull_request(&self, project: &ProjectContext, task_id: &str) {
        let looking = self
            .pull_requests
            .look_up(project.project_id.as_deref(), task_id);
        let short_id = js::first_units(task_id, 8).to_owned();
        self.background.spawn(Box::pin(async move {
            if let Err(error) = looking.await {
                tracing::error!(
                    "[pr-linking] link-time resolve failed for task {short_id}: {error}"
                );
            }
        }));
    }

    /// `IPC.TASK_SET_DETAIL_VIEW_STATE`. The state is kept as the page sent it. A project with no database keeps
    /// nothing.
    ///
    /// # Errors
    /// When the task cannot be written.
    pub fn set_detail_view_state(
        &self,
        task_id: &str,
        state: Option<&Value>,
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let Some(project_id) = self.repos.context(project_id)?.project_id else {
            return Ok(());
        };
        let Some(database) = self.repos.databases.existing(&project_id)? else {
            return Ok(());
        };
        let state = state.filter(|state| is_truthy(state)).map(js::stringify);
        TaskRepository::new(&database, &*self.repos.stamps)
            .set_detail_view_state(task_id, state.as_deref())?;
        Ok(())
    }

    /// `IPC.TASK_RESOLVE_ISSUE_LINK`
    ///
    /// # Errors
    /// When the project or the task cannot be read. An issue that is not found is an answer.
    pub async fn resolve_issue_link(
        &self,
        text: &str,
        project_id: Option<&str>,
        task_id: Option<&str>,
    ) -> Result<ResolveIssueLinkResult, Failure> {
        let project = self.repos.context(project_id)?;
        let own = match (task_id, &project.project_id) {
            (Some(task_id), Some(id)) => self.repos.of(Some(id))?.tasks().get_by_id(task_id)?,
            _ => None,
        };
        let own = own.and_then(|task| task.pr_url);
        let resolving =
            self.issue_links
                .resolve(text, project.project_path.as_deref(), own.as_deref());
        Ok(resolving.await)
    }

    /// `IPC.TASK_DELETE`
    ///
    /// # Errors
    /// When the task or what belongs to it cannot be deleted.
    pub async fn delete(
        &self,
        sender: Option<SenderPage>,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let project = self.repos.context(project_id)?;
        let deleted = self.ends.delete(&project, task_id).await;
        self.announce(
            sender,
            &project,
            BoardChange::TaskDeleted,
            vec![task_id.to_owned()],
        );
        deleted
    }

    /// `IPC.TASK_BULK_DELETE`. The window hears how far it is.
    ///
    /// # Errors
    /// When the project cannot be read. A task that could not be deleted is in the answer.
    pub async fn bulk_delete(
        &self,
        sender: Option<SenderPage>,
        ids: Vec<String>,
        project_id: Option<&str>,
    ) -> Result<TaskBulkDeleteResult, Failure> {
        let (project, id) = self.project(project_id)?;
        if ids.is_empty() {
            return Ok(TaskBulkDeleteResult {
                deleted: 0.into(),
                failures: Vec::new(),
            });
        }
        let deleting = Deleting {
            total: ids.len(),
            completed: Cell::new(0),
            last_sent_at: Cell::new(0.0),
            failures: RefCell::default(),
        };
        self.send_progress(&deleting);
        stream::iter(&ids)
            .for_each_concurrent(BULK_DELETE_CONCURRENCY, |task_id| {
                self.delete_one(&deleting, &project, &id, task_id)
            })
            .await;
        self.send_progress(&deleting);
        let failures = deleting.failures.take();
        let failed: HashSet<&str> = failures.iter().map(|failure| failure.id.as_str()).collect();
        let deleted = ids.iter().map(String::as_str);
        let deleted: Vec<&str> = deleted.filter(|id| !failed.contains(id)).collect();
        drain_auto_name_asked_ids(&*self.asked, &deleted);
        self.announce(sender, &project, BoardChange::TaskDeleted, ids.clone());
        Ok(TaskBulkDeleteResult {
            deleted: (ids.len() - failures.len()).into(),
            failures,
        })
    }

    fn send_progress(&self, deleting: &Deleting) {
        if self.window.is_destroyed() {
            return;
        }
        self.page.progress(&TaskBulkDeleteProgress {
            completed: deleting.completed.get().into(),
            total: deleting.total.into(),
            failures: deleting.failures.borrow().clone(),
        });
        deleting.last_sent_at.set(self.timers.now_ms());
    }

    async fn delete_one(
        &self,
        deleting: &Deleting,
        project: &ProjectContext,
        project_id: &str,
        task_id: &str,
    ) {
        let short_id = js::first_units(task_id, 8);
        let started_at = self.timers.now_ms();
        tracing::info!("[TASK_BULK_DELETE] start {short_id}");
        let mut has_cleanup_failure = false;
        match self.delete_locked(project, project_id, task_id).await {
            Ok(Deleted {
                task,
                cleanup_error,
            }) => {
                if task.is_some() {
                    let path = project.project_path.as_deref();
                    self.background
                        .spawn(self.ends.remove_artifacts(path, task_id));
                }
                self.workflows.wake();
                self.workflows
                    .task_changed(task.as_ref(), project.project_id.as_deref());
                has_cleanup_failure = cleanup_error.is_some();
                let worktree = task
                    .as_ref()
                    .and_then(|task| filled(task.worktree_path.as_deref()));
                if let Some(error) = cleanup_error {
                    deleting.fail(task_id, error.to_string());
                } else if let Some(worktree) =
                    worktree.filter(|worktree| self.files.exists(worktree))
                {
                    let error = format!("Worktree directory could not be removed: {worktree}");
                    deleting.fail(task_id, error);
                }
            }
            Err(error) => {
                let tags = [("area", "task_crud"), ("step", "bulk_delete_item")];
                self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                tracing::error!("[TASK_BULK_DELETE] lock failure {short_id}: {error}");
                deleting.fail(task_id, error.to_string());
            }
        }
        let (completed, total) = (deleting.completed.get() + 1, deleting.total);
        deleting.completed.set(completed);
        let now = self.timers.now_ms();
        let status = if has_cleanup_failure {
            "done-with-cleanup-failure"
        } else {
            "done"
        };
        let elapsed = now - started_at;
        tracing::info!(
            "[TASK_BULK_DELETE] {status} {short_id} in {elapsed}ms ({completed}/{total})"
        );
        if now - deleting.last_sent_at.get() >= PROGRESS_THROTTLE_MS {
            self.send_progress(deleting);
        }
    }

    /// Deletes a task while nothing else works on it. Its row goes even when its cleanup fails.
    async fn delete_locked(
        &self,
        project: &ProjectContext,
        project_id: &str,
        task_id: &str,
    ) -> Result<Deleted, Failure> {
        let _lock = self.locks.lock(task_id).await;
        let task = self.repos.kept(project_id)?.tasks().get_by_id(task_id)?;
        let mut cleanup_error = None;
        if let Some(task) = &task {
            let short_id = js::first_units(task_id, 8);
            let cleaning = self.ends.clean_up(project, task);
            if let Err(error) = self.before_deadline(cleaning, short_id).await {
                tracing::warn!(
                    "[TASK_BULK_DELETE] cleanup failed {short_id}: {error}. Proceeding with DB delete; orphaned \
                     fs state will be reported."
                );
                cleanup_error = Some(error);
            }
        }
        let repos = self.repos.kept(project_id)?;
        repos.attachments().delete_by_task_id(task_id)?;
        drop(repos);
        let database = self.repos.databases.get(project_id)?;
        self.ends.delete_row(&database, task_id)?;
        Ok(Deleted {
            task,
            cleanup_error,
        })
    }

    /// `withDeadline`. The cleanup goes on after it.
    async fn before_deadline(
        &self,
        cleaning: LocalBoxFuture<'static, Result<(), Failure>>,
        short_id: &str,
    ) -> Result<(), Failure> {
        let (ring, rung) = tokio::sync::oneshot::channel::<()>();
        let timer = self.timers.after(TASK_CLEANUP_TIMEOUT, move || {
            // The cleanup may have ended.
            let _ = ring.send(());
        });
        match select(detach(&self.background, cleaning), rung).await {
            Either::Left((ended, _)) => {
                self.timers.clear(timer);
                ended
            }
            Either::Right(_) => {
                let error: Box<dyn Error> = Box::new(CleanupTimeoutError {
                    task: short_id.to_owned(),
                });
                Err(error)
            }
        }
    }
}

impl fmt::Debug for TaskCrudMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskCrudMessages")
            .finish_non_exhaustive()
    }
}
