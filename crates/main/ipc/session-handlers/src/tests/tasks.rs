//! `fixtures/record/tasks.ts`

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::OnboardingMilestone;
use kangentic_db_repositories::AttachmentFiles;
use kangentic_git_core::history::base_ref::BaseRef;
use kangentic_git_core::process::fetch_throttle::{
    FetchFailureReason, FetchIfStaleOutcome, FetchedBranch,
};
use kangentic_git_core::process::git_client::{GitFileStatus, GitStatusSummary};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::SpawnRequest;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::{LaunchReports, PreflightFailure};
use kangentic_ipc_task_lifecycle::cleanup::task_delete::{AskedTaskIds, WorkflowNews};
use kangentic_ipc_task_lifecycle::projects::pending_conversation_expired::PendingConversationExpired;
use kangentic_ipc_task_lifecycle::tasks::task_profile::BoardProfileList;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::BoardEvents;
use kangentic_ipc_task_lifecycle::worktrees::task_git::SharedTask;
use kangentic_ipc_task_lifecycle::worktrees::task_git::notices::SpawnNotices;
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::{Held, OnProgress};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    ActivityState, BoardProfile, ResolveIssueLinkResult, Task, TaskArtifact, TaskArtifactSource,
    TaskBulkDeleteProgress, TaskSwitchBranchInput, TaskUnarchiveInput, TaskUpdateFromBaseInput,
};
use kangentic_transition_engine::cleanup::cleanup_outside::TaskLock;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::{ReopenRecord, WorkflowMove};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::fake_disk::FakeDisk;
use super::world::{FakeApp, World};
use super::{now, typed};
use crate::app::{
    Failure, ProjectContext, ProjectRepos, SenderPage, TaskBoardChange, TaskLocks,
    TaskWriteAnnouncer,
};
use crate::task_archive::TaskArchiveMessages;
use crate::task_branch::{BranchGit, TaskBranchMessages};
use crate::task_crud::TaskCrudMessages;
use crate::task_parts::{
    AddedArtifacts, BranchRenames, BulkDeletePage, HeldForTasks, IssueLinks, LinkedPullRequests,
    TaskAgents, TaskCounts, TaskEnds, TaskStarts, TaskWorkflows, Work,
};

/// Lets other work go first, as each `await` of the original does.
async fn yield_now() {
    tokio::task::yield_now().await;
}

/// Writes an event down when it is let go of.
pub(super) struct AtEnd(Rc<Bench>, Value);

impl AtEnd {
    pub(super) fn new(bench: &Rc<Bench>, event: Value) -> Self {
        Self(bench.clone(), event)
    }
}

impl Drop for AtEnd {
    fn drop(&mut self) {
        self.0.log(self.1.take());
    }
}

impl TaskLocks for FakeApp {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, TaskLock> {
        // `withTaskLock` never fails to give the lock.
        let locking = self.later("lock-task", json!([task_id]));
        let end = json!(["unlock-task", task_id]);
        let bench = self.bench.clone();
        Box::pin(async move {
            locking.await.unwrap();
            // Twice: the port starts one deletion before it takes up the next.
            yield_now().await;
            yield_now().await;
            Box::new(AtEnd(bench, end)) as TaskLock
        })
    }
}

impl BoardEvents for FakeApp {
    fn board_changed(&self, project_id: &str, change: &TaskBoardChange) -> Result<(), Failure> {
        let event =
            json!([{ "projectId": project_id, "change": change.change, "ids": change.ids }]);
        self.ask("board-changed", event).map(drop)
    }
}

impl BoardProfileList for FakeApp {
    fn list(&self, project_path: Option<&str>) -> Result<Vec<BoardProfile>, Failure> {
        let profiles = self.ask("profiles", json!([project_path]))?;
        Ok(typed::<Option<_>>(profiles).unwrap_or_default())
    }
}

impl LaunchReports for FakeApp {
    fn preflight(&self, failure: PreflightFailure<'_>) {
        self.bench.log(json!([
            "preflight",
            failure.cause,
            failure.error.to_string(),
            failure.agent,
            failure.start_path,
            failure.already_counted
        ]));
    }
}

/// What a worktree's start learns about the task, and what it writes.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Learned {
    task: Map<String, Value>,
    sql: Option<String>,
    /// The start fails after all it learned.
    fails: Option<String>,
}

/// [`FakeApp`] for the work that needs it later on.
struct Starts(Rc<FakeApp>);

impl TaskStarts for Starts {
    fn ensure_worktree(
        &self,
        project: &ProjectContext,
        task: &SharedTask,
        on_progress: Option<OnProgress>,
    ) -> Work<'static, ()> {
        let (fake, task) = (self.0.clone(), task.clone());
        let making = {
            let task = task.borrow();
            let asked = json!([
                task.id,
                task.base_branch,
                task.worktree_skip_reason,
                project.project_path,
                project.project_id
            ]);
            fake.later("worktree", asked)
        };
        if let Some(on_progress) = on_progress {
            on_progress("creating-worktree");
        }
        Box::pin(async move {
            let learned: Learned = typed::<Option<_>>(making.await?).unwrap_or_default();
            let mut row = json!(*task.borrow());
            row.as_object_mut().unwrap().extend(learned.task);
            *task.borrow_mut() = typed(row);
            if let Some(sql) = learned.sql {
                fake.execute("p", &sql);
            }
            learned.fails.map_or(Ok(()), |error| Err(error.into()))
        })
    }

    fn ensure_branch(
        &self,
        project: &ProjectContext,
        task: &Task,
        on_progress: Option<OnProgress>,
    ) -> Work<'static, ()> {
        let asked = json!([
            task.id,
            task.worktree_path,
            project.project_path,
            project.project_id
        ]);
        let checking = self.0.later("checkout", asked);
        if let Some(on_progress) = on_progress {
            on_progress("checking-out");
        }
        Box::pin(async move { checking.await.map(drop) })
    }

    fn spawn(&self, request: SpawnRequest) -> Work<'static, ()> {
        if let Some(agent) = self.0.quiet::<String>("locks-agent", "") {
            let lock = format!(
                "UPDATE tasks SET agent_override = '{agent}' WHERE id = '{}'",
                request.task.id
            );
            self.0.execute("p", &lock);
        }
        let started = self.0.later(
            "start",
            json!([
                request.task.id,
                request.task.worktree_path,
                request.from_swimlane_id.as_deref().unwrap_or("*"),
                request.to_lane.id,
                request.to_lane.model_override,
                request.project_id,
                request.project_path,
                request.skip_prompt_template,
                request.suppress_auto_command
            ]),
        );
        Box::pin(async move { started.await.map(drop) })
    }

    fn effective_base_branch(&self, task: &Task, project_path: &str) -> String {
        let base: Option<String> = self
            .0
            .tell("effective-base", json!([task.id, project_path]));
        base.unwrap_or_else(|| "main".to_owned())
    }
}

impl TaskAgents for FakeApp {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        let known: Map<String, Value> = self.quiet("activity", "")?;
        known.get(session_id).cloned().map(typed)
    }

    fn drain_queue(&self) {
        self.tell("drain-queue", json!([]))
    }
}

impl WorkflowNews for FakeApp {
    fn wake(&self) {
        self.tell("wake-workflows", json!([]))
    }

    fn task_changed(&self, task: Option<&Task>, project_id: Option<&str>) {
        let task_id = task.map(|task| &task.id);
        self.tell("tell-workflow", json!([task_id, project_id]))
    }
}

fn record(answer: &Value) -> ReopenRecord {
    ReopenRecord {
        home_project_id: typed(answer["homeProjectId"].clone()),
        workflow_id: typed(answer["workflowId"].clone()),
        entries: typed(answer["entries"].clone()),
    }
}

impl TaskWorkflows for FakeApp {
    fn check_move(&self, asked: WorkflowMove<'_>) -> Result<Option<String>, Failure> {
        let refusal = self.ask(
            "check-move",
            json!([
                asked.task.id,
                asked.project_id,
                asked.to_swimlane_id,
                kangentic_shared_types::StringEnum::as_str(asked.origin),
                asked.mover_is_task_agent
            ]),
        );
        refusal.map(typed)
    }

    fn is_reopen_move(&self, project_id: &str, task: &Task, to_swimlane_id: &str) -> bool {
        let reopens: Option<bool> =
            self.tell("reopens", json!([task.id, project_id, to_swimlane_id]));
        reopens.unwrap_or_default()
    }

    fn pause_for_reopen<'a>(
        &'a self,
        project_id: &'a str,
        tasks: &'a [Task],
    ) -> Work<'a, Vec<ReopenRecord>> {
        let task_ids: Vec<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
        let paused = self.later("pause-for-reopen", json!([project_id, task_ids]));
        Box::pin(async move {
            let records: Option<Vec<Value>> = typed(paused.await?);
            Ok(records.unwrap_or_default().iter().map(record).collect())
        })
    }

    fn undo_reopen<'a>(
        &'a self,
        project_id: &'a str,
        records: &'a [ReopenRecord],
    ) -> LocalBoxFuture<'a, ()> {
        let workflow_ids: Vec<&str> = records
            .iter()
            .map(|record| record.workflow_id.as_str())
            .collect();
        let undone = self.later("undo-reopen", json!([project_id, workflow_ids]));
        Box::pin(async move { drop(undone.await.unwrap()) })
    }

    fn hold_refusal(&self, task: &Task, project_id: &str) -> Option<String> {
        self.tell("hold", json!([task.id, project_id]))
    }
}

impl FakeApp {
    /// Work on a task that answers nothing.
    fn on_task(&self, name: &str, project: &ProjectContext, task_id: &str) -> Work<'static, ()> {
        let asked = json!([task_id, project.project_id, project.project_path]);
        let done = self.later(name, asked);
        Box::pin(async move {
            let ended = done.await;
            yield_now().await;
            ended.map(drop)
        })
    }
}

impl TaskEnds for FakeApp {
    fn delete(&self, project: &ProjectContext, task_id: &str) -> Work<'static, ()> {
        self.on_task("delete", project, task_id)
    }

    fn clean_up(&self, project: &ProjectContext, task: &Task) -> Work<'static, ()> {
        self.on_task("clean-up", project, &task.id)
    }

    fn end_session(&self, project: &ProjectContext, task: &Task) -> Work<'static, ()> {
        self.on_task("end-session", project, &task.id)
    }

    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<(), Failure> {
        self.ask("delete-row", json!([task_id]))?;
        database.execute("DELETE FROM tasks WHERE id = ?", [task_id])?;
        Ok(())
    }

    fn remove_artifacts(
        &self,
        project_path: Option<&str>,
        task_id: &str,
    ) -> LocalBoxFuture<'static, ()> {
        let removed = self.later("remove-artifacts", json!([project_path, task_id]));
        Box::pin(async move { drop(removed.await.unwrap()) })
    }
}

impl HeldForTasks for FakeApp {
    fn clear(&self, project_id: &str, task_id: &str) {
        self.tell("clear-held", json!([project_id, task_id]))
    }
}

impl TaskCounts for FakeApp {
    fn event(&self, name: &str, props: UmamiProps) {
        self.tell("track", json!([name, props]))
    }

    fn milestone(&self, step: OnboardingMilestone) {
        self.tell("milestone", json!([step.as_str()]))
    }
}

impl IssueLinks for FakeApp {
    fn servers(&self) -> LocalBoxFuture<'_, IssueLinkServers> {
        let servers = self.later("issue-servers", json!([]));
        Box::pin(async move {
            let gitlab: Option<Vec<String>> = typed(servers.await.unwrap());
            IssueLinkServers {
                gitlab: gitlab.unwrap_or_default(),
            }
        })
    }

    fn resolve<'a>(
        &'a self,
        text: &'a str,
        project_path: Option<&'a str>,
        own_pull_request_url: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ResolveIssueLinkResult> {
        let resolved = self.later(
            "resolve-issue",
            json!([text, project_path, own_pull_request_url]),
        );
        Box::pin(async move { typed(resolved.await.unwrap()) })
    }
}

impl LinkedPullRequests for FakeApp {
    fn look_up(&self, project_id: Option<&str>, task_id: &str) -> Work<'static, ()> {
        let looked = self.later("link-pr", json!([task_id, project_id]));
        Box::pin(async move { looked.await.map(drop) })
    }
}

impl AddedArtifacts for FakeApp {
    fn report(&self, before: &[TaskArtifact], after: &[TaskArtifact], source: TaskArtifactSource) {
        let urls = |artifacts: &[TaskArtifact]| -> Vec<String> {
            artifacts
                .iter()
                .map(|artifact| artifact.url.clone())
                .collect()
        };
        self.bench.log(json!([
            "artifact-domains",
            urls(before),
            urls(after),
            source
        ]));
    }
}

/// The git queue's place, as `withGitLock` gives it.
fn lock_git(fake: &FakeApp, project_path: &str, label: &str) -> Work<'static, Held> {
    let locking = fake.later("lock-git", json!([project_path, label]));
    let bench = fake.bench.clone();
    Box::pin(async move {
        locking.await?;
        Ok(Box::new(AtEnd(bench, json!(["unlock-git"]))) as Held)
    })
}

struct Renames(Rc<FakeApp>);

impl BranchRenames for Renames {
    fn rename(
        &self,
        project_path: &str,
        task_id: &str,
        branch_name: &str,
        title: &str,
        label: String,
    ) -> Work<'static, Option<String>> {
        let fake = self.0.clone();
        let locking = lock_git(&fake, project_path, &label);
        let asked = json!([task_id, branch_name, title]);
        Box::pin(async move {
            let _held = locking.await?;
            Ok(typed(fake.later("rename", asked).await?))
        })
    }
}

impl BulkDeletePage for FakeApp {
    fn progress(&self, progress: &TaskBulkDeleteProgress) {
        self.tell("send", json!(["task:bulk-delete-progress", progress]))
    }
}

impl AskedTaskIds for FakeApp {
    fn read(&self) -> Vec<String> {
        self.quiet("asked-ids", "").unwrap_or_default()
    }

    fn save(&self, task_ids: Vec<String>) {
        self.tell("save-asked-ids", json!([task_ids]))
    }
}

#[derive(Deserialize, Default)]
struct StatusFile {
    path: String,
    index: char,
    working_dir: char,
}

#[derive(Deserialize, Default)]
struct Status {
    files: Vec<StatusFile>,
    not_added: Vec<String>,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Base {
    Branch {
        local_sha: Option<String>,
        remote_sha: Option<String>,
    },
    Tag {
        #[serde(rename = "ref")]
        reference: String,
        sha: String,
    },
    Commit {
        sha: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Outcome {
    Throttled,
    Failed {
        reason: FetchFailureReason,
        message: String,
    },
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Fetch {
    start: Option<String>,
    outcome: Option<Outcome>,
}

impl FakeApp {
    /// What git prints.
    fn printed(&self, name: &str, asked: Value) -> Work<'static, String> {
        let printed = self.later(name, asked);
        Box::pin(async move { Ok(typed::<Option<_>>(printed.await?).unwrap_or_default()) })
    }
}

impl BranchGit for FakeApp {
    fn check_folder<'a>(&'a self, directory: &'a str) -> Work<'a, ()> {
        let refusal: Option<String> = self.quiet("no-folder", directory);
        Box::pin(async move { refusal.map_or(Ok(()), |refusal| Err(refusal.into())) })
    }

    fn status<'a>(&'a self, directory: &'a str) -> Work<'a, GitStatusSummary> {
        let status = self.later("git-status", json!([directory]));
        Box::pin(async move {
            let status: Status = typed::<Option<_>>(status.await?).unwrap_or_default();
            let files = status.files.into_iter().map(|file| GitFileStatus {
                path: file.path,
                index: file.index,
                working_dir: file.working_dir,
                from: None,
            });
            Ok(GitStatusSummary {
                files: files.collect(),
                not_added: status.not_added,
            })
        })
    }

    fn diff<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String> {
        self.printed("git-diff", json!([directory, args.join(" ")]))
    }

    fn raw<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String> {
        self.printed("git", json!([args.join(" "), directory]))
    }

    fn revparse<'a>(&'a self, directory: &'a str, args: &'a [&'a str]) -> Work<'a, String> {
        self.printed("git-revparse", json!([args.join(" "), directory]))
    }

    fn write_base_branch<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> Work<'a, ()> {
        let written = self.later("write-base", json!([worktree_path, base_branch]));
        Box::pin(async move { written.await.map(drop) })
    }

    fn lock(&self, project_path: &str, label: String) -> Work<'static, Held> {
        lock_git(self, project_path, &label)
    }

    fn classify<'a>(&'a self, project_path: &'a str, base: &'a str) -> LocalBoxFuture<'a, BaseRef> {
        let classified = self.later("classify", json!([project_path, base]));
        Box::pin(async move {
            match typed::<Option<Base>>(classified.await.unwrap()) {
                Some(Base::Branch {
                    local_sha,
                    remote_sha,
                }) => BaseRef::Branch {
                    local_sha,
                    remote_sha,
                },
                Some(Base::Tag { reference, sha }) => BaseRef::Tag { reference, sha },
                Some(Base::Commit { sha }) => BaseRef::Commit { sha },
                None => BaseRef::Unresolved,
            }
        })
    }

    fn fetch<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, FetchedBranch> {
        let fetched = self.later("fetch", json!([project_path, branch]));
        Box::pin(async move {
            let fetched: Fetch = typed::<Option<_>>(fetched.await.unwrap()).unwrap_or_default();
            FetchedBranch {
                start_point: fetched.start.unwrap_or_else(|| format!("origin/{branch}")),
                outcome: match fetched.outcome {
                    None => FetchIfStaleOutcome::Fetched,
                    Some(Outcome::Throttled) => FetchIfStaleOutcome::Throttled,
                    Some(Outcome::Failed { reason, message }) => {
                        FetchIfStaleOutcome::Failed { reason, message }
                    }
                },
            }
        })
    }

    fn ref_resolves<'a>(
        &'a self,
        project_path: &'a str,
        reference: &'a str,
    ) -> LocalBoxFuture<'a, bool> {
        let resolves = self.later("resolves", json!([project_path, reference]));
        Box::pin(async move { resolves.await.unwrap() != json!(false) })
    }
}

/// The attachments among the files of a recording.
struct Attachments(Arc<FakeDisk>);

impl AttachmentFiles for Attachments {
    fn create_folder(&self, path: &str) -> io::Result<()> {
        if self.0.read(path).is_ok() {
            // Node's words. The system has its own, and the user sees those of the one that runs.
            let refusal = format!("EEXIST: file already exists, mkdir '{path}'");
            return Err(io::Error::other(refusal));
        }
        self.0.create_directories(path)
    }

    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.write(path, bytes)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.0.read(path)
    }

    fn size(&self, path: &str) -> io::Result<u64> {
        self.0.stat(path).map(|stat| stat.size)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        self.0.remove_directory(path)
    }

    fn windows_paths(&self) -> bool {
        false
    }
}

#[derive(Deserialize)]
struct TaskWorld {
    #[serde(flatten)]
    world: World,
    #[serde(default)]
    files: BTreeMap<String, String>,
    #[serde(default)]
    folders: Vec<String>,
    temp: Option<String>,
}

struct App {
    fake: Rc<FakeApp>,
    files: Arc<FakeDisk>,
    crud: TaskCrudMessages,
    archive: TaskArchiveMessages,
    branch: TaskBranchMessages,
}

fn app(platform: Platform) -> impl Fn(&Rc<Bench>, TaskWorld) -> App {
    move |bench, world| {
        let files = Arc::new(FakeDisk::default());
        for (path, text) in &world.files {
            files.put(path, text);
        }
        for folder in &world.folders {
            files.put_folder(folder);
        }
        let fake = FakeApp::new(bench, world.world);
        let repos = ProjectRepos {
            attachment_files: Rc::new(Attachments(files.clone())),
            ..fake.repos()
        };
        let announcer = TaskWriteAnnouncer {
            window: fake.clone(),
            board_events: fake.clone(),
            app: fake.clone(),
            reports: fake.clone(),
        };
        let notices = Rc::new(SpawnNotices {
            state: fake.clone(),
            window: fake.clone(),
            open: fake.clone(),
            launches: fake.clone(),
            timers: bench.timers.clone(),
            expired: Rc::new(PendingConversationExpired::default()),
            warned: RefCell::default(),
        });
        let page = fake.clone();
        let progress = SpawnProgress::new(
            bench.timers.clone(),
            Rc::new(move |task_id: &str, label: Option<&str>| {
                if !crate::app::MainWindow::is_destroyed(&*page) {
                    page.tell::<()>("send", json!(["task:spawnProgress", task_id, label]));
                }
            }),
        );
        let starts = Rc::new(Starts(fake.clone()));
        App {
            crud: TaskCrudMessages {
                repos: repos.clone(),
                files: files.clone(),
                timers: bench.timers.clone(),
                background: bench.clone(),
                reports: fake.clone(),
                announcer: announcer.clone(),
                locks: fake.clone(),
                window: fake.clone(),
                page: fake.clone(),
                profiles: fake.clone(),
                starts: starts.clone(),
                progress: progress.clone(),
                notices: notices.clone(),
                launches: fake.clone(),
                counts: fake.clone(),
                sessions: fake.clone(),
                agents: fake.clone(),
                workflows: fake.clone(),
                renames: Rc::new(Renames(fake.clone())),
                issue_links: fake.clone(),
                pull_requests: fake.clone(),
                artifacts: fake.clone(),
                ends: fake.clone(),
                asked: fake.clone(),
            },
            archive: TaskArchiveMessages {
                repos: repos.clone(),
                reports: fake.clone(),
                announcer: announcer.clone(),
                locks: fake.clone(),
                profiles: fake.clone(),
                starts: starts.clone(),
                progress,
                notices,
                agents: fake.clone(),
                workflows: fake.clone(),
                ends: fake.clone(),
                held: fake.clone(),
            },
            branch: TaskBranchMessages {
                repos,
                platform,
                files: files.clone(),
                temp_folder: world.temp.unwrap_or_else(|| "/tmp".to_owned()),
                git: fake.clone(),
                sessions: fake.clone(),
                starts,
                locks: fake.clone(),
                reports: fake.clone(),
                announcer,
            },
            fake,
            files,
        }
    }
}

#[derive(Deserialize)]
struct Page {
    id: u32,
    #[serde(default)]
    gone: bool,
}

fn crud(app: &App, sender: Option<SenderPage>, channel: &str, values: &Values<'_>) -> Answer {
    let messages = app.crud.clone();
    let project_id: Option<String> = match channel {
        // Its second argument is something else.
        "setDetailViewState" => None,
        _ => values.get(1),
    };
    match channel {
        "list" => {
            let lane: Option<String> = values.get(0);
            Answer::Now(messages.list(lane.as_deref()).map(|tasks| json!(tasks)))
        }
        "create" => {
            let input = values.get(0);
            Answer::later(async move {
                Ok(json!(
                    messages
                        .create(sender, input, project_id.as_deref())
                        .await?
                ))
            })
        }
        "update" => {
            let input = values.get(0);
            Answer::later(async move {
                Ok(json!(
                    messages
                        .update(sender, input, project_id.as_deref())
                        .await?
                ))
            })
        }
        "setDetailViewState" => {
            let (state, project_id): (Value, Option<String>) = (values.get(1), values.get(2));
            let set = messages.set_detail_view_state(
                &values.text(0),
                Some(&state),
                project_id.as_deref(),
            );
            match set {
                Ok(()) => Answer::Nothing,
                Err(error) => Answer::Now(Err(error)),
            }
        }
        "resolveIssueLink" => {
            let (text, task_id) = (values.text(0), values.get::<Option<String>>(2));
            Answer::later(async move {
                let resolving =
                    messages.resolve_issue_link(&text, project_id.as_deref(), task_id.as_deref());
                Ok(json!(resolving.await?))
            })
        }
        "delete" => {
            let task_id = values.text(0);
            Answer::later(async move {
                let deleted = messages.delete(sender, &task_id, project_id.as_deref());
                Ok(json!(deleted.await?))
            })
        }
        "bulk-delete" => {
            let ids = values.get(0);
            Answer::later(async move {
                let deleted = messages.bulk_delete(sender, ids, project_id.as_deref());
                Ok(json!(deleted.await?))
            })
        }
        other => archive(app, sender, other, values),
    }
}

fn archive(app: &App, sender: Option<SenderPage>, channel: &str, values: &Values<'_>) -> Answer {
    let messages = app.archive.clone();
    match channel {
        "list-archived" => Answer::Now(messages.list().map(|tasks| json!(tasks))),
        "list-archived-preview" => Answer::Now(
            messages
                .preview(values.get(0))
                .map(|preview| json!(preview)),
        ),
        "unarchive" => {
            let input: TaskUnarchiveInput = values.get(0);
            let project_id: Option<String> = values.get(1);
            Answer::later(async move {
                let restored = messages.restore(sender, &input, project_id.as_deref());
                Ok(json!(restored.await?))
            })
        }
        "bulk-unarchive" => {
            let (ids, lane, project_id) = (
                values.get(0),
                values.text(1),
                values.get::<Option<String>>(2),
            );
            Answer::later(async move {
                let restored = messages.restore_all(sender, ids, &lane, project_id.as_deref());
                Ok(json!(restored.await?))
            })
        }
        other => branch(app, sender, other, values),
    }
}

fn branch(app: &App, sender: Option<SenderPage>, channel: &str, values: &Values<'_>) -> Answer {
    let messages = app.branch.clone();
    let project_id: Option<String> = values.get(1);
    match channel {
        "switchBranch" => {
            let input: TaskSwitchBranchInput = values.get(0);
            Answer::later(async move {
                let switched = messages.switch_branch(sender, &input, project_id.as_deref());
                Ok(json!(switched.await?))
            })
        }
        "updateFromBase" => {
            let input: TaskUpdateFromBaseInput = values.get(0);
            Answer::later(async move {
                let updated = messages.update_from_base(sender, &input, project_id.as_deref());
                Ok(json!(updated.await?))
            })
        }
        other => panic!("nothing listens to {other}"),
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let list: Vec<Value> = (0..5).map(|index| values.get(index)).collect();
    let send = |page: Page, message: &[Value]| {
        let sender = SenderPage {
            id: page.id,
            is_destroyed: page.gone,
        };
        let channel = message[0].as_str().unwrap().strip_prefix("task:").unwrap();
        crud(app, Some(sender), channel, &Values::of(&message[1..]))
    };
    match method {
        "send" | "send-wrong" => send(Page { id: 1, gone: false }, &list),
        "from" => send(values.get(0), &list[1..]),
        "rows" => now(app.fake.rows("p", &values.text(0))),
        "close" => {
            app.fake.close(&values.text(0));
            Answer::Nothing
        }
        "files" => now(app.files.files()),
        "carry" => {
            let (messages, project) = (app.branch.clone(), values.text(0));
            let (worktree, slug) = (values.text(1), values.text(2));
            Answer::later(async move {
                let carried = messages.carry_uncommitted_changes(&project, &worktree, &slug);
                let carried = carried.await;
                Ok(json!({
                    "carriedTracked": carried.carried_tracked,
                    "carriedUntracked": carried.carried_untracked,
                    "failedUntracked": carried.failed_untracked,
                    "applyFailed": carried.apply_failed,
                }))
            })
        }
        other => panic!("no method {other}"),
    }
}

#[test]
fn makes_a_task_and_starts_its_agent() {
    replay("task-create", app(Platform::Linux), call);
}

#[test]
fn changes_a_task_and_names_its_branch_after_its_title() {
    replay("task-update", app(Platform::Linux), call);
}

#[test]
fn deletes_two_tasks_at_a_time_and_says_which_failed() {
    replay("task-delete", app(Platform::Linux), call);
}

#[test]
fn brings_finished_tasks_back() {
    replay("task-archive", app(Platform::Linux), call);
    replay("newer/task-archive-on-boards", app(Platform::Linux), call);
}

#[test]
fn gives_a_task_another_base_or_a_worktree() {
    replay("task-branch", app(Platform::Linux), call);
}

#[test]
fn moves_a_branch_to_the_end_of_its_base() {
    replay("task-from-base", app(Platform::Linux), call);
}

#[test]
fn carries_uncommitted_changes_into_a_worktree() {
    replay("task-carry-linux", app(Platform::Linux), call);
    replay("task-carry-windows", app(Platform::Windows), call);
}

/// Git names a file with `..` when the project is a folder inside its repository.
#[test]
fn carries_a_file_only_to_a_place_in_the_worktree() {
    for (platform, drive) in [(Platform::Linux, ""), (Platform::Windows, "C:")] {
        let inside = ["plain.txt", "deep/er/c.txt", "..name", "../w/back.txt"];
        let outside = ["../w-beside/d.txt", "../w2.txt", "../outside.txt"];
        // The branch has a link there, to a folder and to a file outside.
        let linked = ["linked/e.txt", "linked.txt"];
        let paths = [&inside[..], &outside, &linked].concat();
        let sources = ["p/plain.txt", "p/deep/er/c.txt", "p/..name", "w/back.txt"];
        let beside = ["w-beside/d.txt", "w2.txt", "outside.txt"];
        let sources = [&sources[..], &beside, &["p/linked/e.txt", "p/linked.txt"]].concat();
        let files: BTreeMap<_, _> = sources
            .iter()
            .map(|path| (format!("{drive}/{path}"), "text"))
            .collect();
        let bench = Bench::new();
        let world = json!({
            "answers": { "git-status": { "files": [], "not_added": paths } },
            "files": files,
            "folders": [format!("{drive}/w")],
        });
        let app = app(platform)(&bench, typed(world));
        let link = |from: &str, to: &str| {
            let (from, to) = (format!("{drive}/{from}"), format!("{drive}/{to}"));
            app.files.put_link(&from, &to);
        };
        link("w/linked", "elsewhere");
        link("w/linked.txt", "elsewhere/new.txt");
        // As the system writes them.
        let folder = |name: &str| platform.resolve(&[&format!("{drive}/{name}")]);
        let (messages, carried) = (app.branch.clone(), Rc::new(RefCell::new(None)));
        let (project, worktree, answer) = (folder("p"), folder("w"), carried.clone());
        kangentic_workflows::agent::agent_app::Background::spawn(
            &*bench,
            Box::pin(async move {
                let carrying = messages.carry_uncommitted_changes(&project, &worktree, "aaaaaaaa");
                *answer.borrow_mut() = Some(carrying.await);
            }),
        );
        bench.settle();
        let carried = carried.take().unwrap();
        assert_eq!(carried.carried_untracked, inside);
        assert_eq!(carried.failed_untracked, [&outside[..], &linked].concat());
        let mut expected: Vec<_> = files.into_keys().collect();
        let copies = ["w/plain.txt", "w/deep/er/c.txt", "w/..name"];
        expected.extend(copies.map(|path| format!("{drive}/{path}")));
        expected.sort();
        assert_eq!(app.files.files().into_keys().collect::<Vec<_>>(), expected);
    }
}

const REFUSE_UPDATES_OF: &str = "CREATE TRIGGER refuse BEFORE UPDATE OF";

/// The Done that a task leaves is found before anything is waited for, so a project that closes meanwhile does not keep the
/// start from being asked for. The clone opens the database again there, which its recorder refuses.
// runs-here: every agent and terminal is a stand-in that writes down what it was asked.
#[test]
fn a_restore_names_the_done_it_found_before_the_worktree_was_made() {
    const DONE: &str = "00000000-0000-4000-8000-000000000007";
    const EXECUTING: &str = "00000000-0000-4000-8000-000000000003";
    for (channel, asked) in [
        (
            "task:unarchive",
            vec![json!({ "id": "t", "targetSwimlaneId": EXECUTING })],
        ),
        ("task:bulk-unarchive", vec![json!(["t"]), json!(EXECUTING)]),
    ] {
        let bench = Bench::new();
        let world = typed(json!({
            "open": { "id": "p", "path": "/p" },
            "projects": [{ "id": "p", "path": "/p" }],
            "sql": { "p": [format!("INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id, archived_at)
                VALUES ('t', 'Fix it', '{DONE}', 0, 't', 't', 1, '1')")] },
            "answers": { "worktree": { "$after": 50, "$value": null } },
        }));
        let app = app(Platform::Linux)(&bench, world);
        let sent = [vec![json!(channel)], asked].concat();
        let Answer::Later(restored) = call(&app, "send", &Values::of(&sent)) else {
            panic!("{channel} ended at once");
        };
        crate::app::Background::spawn(&*bench, Box::pin(async move { drop(restored.await) }));
        bench.settle();
        app.fake.close("p");
        bench.tick(50.0);
        bench.settle();
        let events = bench.events();
        let start = events.iter().find(|event| event[0] == "start");
        let start = start.unwrap_or_else(|| panic!("no start of {channel}: {events:?}"));
        assert_eq!(start[3], DONE);
    }
}

/// The page would show the card on the board while it is still in Done.
#[test]
fn a_restore_that_cannot_be_written_fails_for_the_page() {
    let bench = Bench::new();
    let task = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id, archived_at)
        VALUES ('t', 'Fix it', '00000000-0000-4000-8000-000000000002', 0, 't', 't', 1, '1')";
    let refuse = format!(
        "{REFUSE_UPDATES_OF} archived_at ON tasks BEGIN SELECT RAISE(ABORT, 'refused'); END"
    );
    let world = typed(json!({
        "open": { "id": "p", "path": "/p" },
        "projects": [{ "id": "p", "path": "/p" }],
        "sql": { "p": [task, refuse] },
    }));
    let app = app(Platform::Linux)(&bench, world);
    let answer = Rc::new(RefCell::new(None));
    let (archive, told) = (app.archive, answer.clone());

    crate::app::Background::spawn(
        &*bench,
        Box::pin(async move {
            let input = TaskUnarchiveInput {
                id: "t".to_owned(),
                target_swimlane_id: "00000000-0000-4000-8000-000000000002".to_owned(),
                position: None,
            };
            let restored = archive.restore(None, &input, Some("p")).await;
            *told.borrow_mut() = Some(restored.map(drop).map_err(|error| error.to_string()));
        }),
    );
    bench.settle();

    let answer = answer.borrow_mut().take().expect("the restore ended");
    let error = answer.unwrap_err();
    assert!(error.contains("refused"), "{error}");
}

#[test]
fn a_view_of_a_task_that_cannot_be_written_fails_for_the_page() {
    let bench = Bench::new();
    let refuse = format!(
        "{REFUSE_UPDATES_OF} detail_view_state ON tasks BEGIN SELECT RAISE(ABORT, 'refused'); END"
    );
    let task =
        "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id)
        VALUES ('t', 'Fix it', '00000000-0000-4000-8000-000000000002', 0, 't', 't', 1)";
    let world = typed(json!({
        "projects": [{ "id": "p1", "path": "/p" }],
        "sql": { "p1": [task, refuse] },
    }));
    let app = app(Platform::Linux)(&bench, world);

    let written = app.crud.set_detail_view_state("t", None, Some("p1"));

    let error = written.unwrap_err().to_string();
    assert!(error.contains("refused"), "{error}");
}

/// The card says why the task has no worktree. The reason a failed start gave is the newer one.
#[test]
fn a_worktree_start_that_fails_with_a_reason_keeps_that_reason() {
    let bench = Bench::new();
    let task = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id, base_branch,
        use_worktree, worktree_skip_reason)
        VALUES ('t', 'Fix it', '00000000-0000-4000-8000-000000000001', 0, 't', 't', 1, 'old', 0, 'disabled')";
    let start = json!({
        "task": { "worktree_skip_reason": "not-a-repo" },
        "sql": "UPDATE tasks SET worktree_skip_reason = 'not-a-repo'",
        "fails": "git said no",
    });
    let world = typed(json!({
        "open": { "id": "p", "path": "/p" },
        "projects": [{ "id": "p", "path": "/p" }],
        "sql": { "p": [task] },
        "answers": { "worktree": start },
    }));
    let app = app(Platform::Linux)(&bench, world);
    let fake = app.fake.clone();
    let answer = Rc::new(RefCell::new(None));
    let (branch, told) = (app.branch, answer.clone());

    crate::app::Background::spawn(
        &*bench,
        Box::pin(async move {
            let input: TaskSwitchBranchInput =
                typed(json!({ "taskId": "t", "newBaseBranch": "next", "enableWorktree": true }));
            let switched = branch.switch_branch(None, &input, Some("p")).await;
            *told.borrow_mut() = Some(switched.map(drop).map_err(|error| error.to_string()));
        }),
    );
    bench.settle();

    let answer = answer.borrow_mut().take().expect("the switch ended");
    assert_eq!(answer.unwrap_err(), "git said no");
    let repos = fake.repos();
    let stored = repos.of(Some("p")).unwrap().tasks().get_by_id("t").unwrap();
    let reason = stored.unwrap().worktree_skip_reason;
    assert_eq!(json!(reason), json!("not-a-repo"));
}

/// Writing it would open a database for a project that the user has just removed.
#[test]
fn the_view_of_a_task_of_a_removed_project_is_not_written() {
    let bench = Bench::new();
    let world = typed(json!({ "projects": [{ "id": "p1", "path": "/p" }], "sql": { "p1": [] } }));
    let app = app(Platform::Linux)(&bench, world);
    app.fake.close("p1");

    app.crud
        .set_detail_view_state("t1", None, Some("p1"))
        .unwrap();
}
