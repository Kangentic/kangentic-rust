//! `fixtures/record/projects.ts`

mod for_agents;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::error::Error;
use std::future::ready;
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::ToolBreakdownReplayResult;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::git_exclude::FileTracking;
use kangentic_analytics::analytics::usage::OnboardingMilestone;
use kangentic_automations::held_messages::HoldTaskMessage;
use kangentic_config::config::{Values as SettingValues, log_has_details_reason};
use kangentic_config::databases::SoftDatabase;
use kangentic_config::outside::{
    ErrorReports, HandledReport, ReportLevel, ReportTags, ShutdownState,
};
use kangentic_db_repositories::{AttachmentFiles, RepositoryError};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::process::git_checks::EnsureGitRepoResult;
use kangentic_git_worktrees::git::remote_git_probe::HostGitProbe;
use kangentic_git_worktrees::removal::removal_block::RemovalBlock;
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_i18n::Text;
use kangentic_ipc_task_lifecycle::app::{Agents, ServiceAgent};
use kangentic_ipc_task_lifecycle::projects::hide_project::{ProjectWork, PullRequestRefresh};
use kangentic_ipc_task_lifecycle::projects::pending_conversation_expired::PendingConversationExpired;
use kangentic_ipc_task_lifecycle::projects::project_create::{
    FirstDesignAgent, NewProjects, ProjectCreation, ProjectMcpConfig, ProjectOverrides, UsageCounts,
};
use kangentic_ipc_task_lifecycle::projects::project_entry_search::{
    EntrySearchParts, FolderEntries, GitAnswer, ProjectEntrySearch, WorkspaceFolders, WorkspaceGit,
};
use kangentic_ipc_task_lifecycle::projects::project_folder_removal::{
    ProjectDeletions, ProjectFolderRemover, ProjectFolders, SentReports,
};
use kangentic_ipc_task_lifecycle::tasks::task_windows::{PopOutWindows, TaskBrowsers, TaskWindows};
use kangentic_remote_link::protocol::messages::HelperSessionRecord;
use kangentic_shared_types::{
    BoardProfile, ConversationExpiredNotice, LaunchStartPath, Project, ProjectCreateInput,
    ProjectDeleteResult, ProjectFolderLeft, ProjectGroup, ProjectRelocateOptions, Task,
};
use kangentic_transition_engine_session_startup::{FirstAgent, MessagesOwed, OwedPromptReplay};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Projects;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::bench::{Answer, Bench, Values, replay};
use super::fake_disk::FakeDisk;
use super::relocations::relocation;
use super::resumes::held_messages;
use super::sessions::Signals;
use super::world::{FakeApp, World, project};
use crate::app::{
    AppState, Failure, FixedTags, MainWindow, McpConnection, OpenProject, ProjectRepos, Reports,
    TaskWriteAnnouncer, ToolServer,
};
use crate::projects::{
    BoardSnapshot, DeletedProjectParts, HostedTerminal, HostedTerminals, OpenedProjectParts,
    OpenedProjects, OwnedSweeps, ProjectAgents, ProjectAutoSpawn, ProjectBoard, ProjectGit,
    ProjectHosts, ProjectMessages, ProjectParts, ProjectResume, ProjectRows, ProjectSessions,
    ProjectWindow, ProjectWorktreeRemoval, RecoveryPasses, SessionsByProject, ShownProject,
    Standing, TerminalRestores,
};
use kangentic_port_fixtures::Log;

#[derive(Deserialize)]
struct ProjectWorld {
    #[serde(default)]
    files: Map<String, Value>,
    #[serde(flatten)]
    world: World,
}

type Done = LocalBoxFuture<'static, Result<(), Failure>>;

/// The fake app with a disk, and with a project shown that another one can take the place of.
struct Desk {
    fake: Rc<FakeApp>,
    disk: Arc<FakeDisk>,
    shown: RefCell<Option<(String, String)>>,
    opened: OpenedProjects,
    /// Counts the work of a start, in a play that opens each project as the app's start does.
    at_start: RefCell<Option<Rc<Cell<usize>>>>,
}

fn typed<T: DeserializeOwned>(answer: Value) -> T {
    serde_json::from_value(answer).unwrap()
}

fn sorted_ids(ids: &HashSet<String>) -> Vec<&String> {
    let mut ids: Vec<_> = ids.iter().collect();
    ids.sort();
    ids
}

fn rows_fail(message: &str) -> WorkflowError {
    WorkflowError::App(message.into())
}

impl Desk {
    fn done(&self, name: &str, values: Value) -> Done {
        Box::pin(self.fake.later(name, values).map(|answer| answer.map(drop)))
    }

    fn later<T: DeserializeOwned + 'static>(
        &self,
        name: &str,
        values: Value,
    ) -> LocalBoxFuture<'static, Result<Option<T>, Failure>> {
        Box::pin(
            self.fake
                .later(name, values)
                .map(|answer| answer.map(typed)),
        )
    }

    fn is(&self, name: &str) -> bool {
        self.fake.quiet(name, "").unwrap_or_default()
    }

    /// Answers without writing it down, and may fail.
    fn quiet<T: DeserializeOwned>(&self, name: &str, first: &str) -> Result<Option<T>, String> {
        let answer: Option<Value> = self.fake.quiet(name, first);
        match answer
            .as_ref()
            .and_then(|answer| answer["$throws"].as_str())
        {
            Some(message) => Err(message.to_owned()),
            None => Ok(answer.map(typed)),
        }
    }

    fn row(&self, name: &str, values: Value) -> Result<(), WorkflowError> {
        self.fake
            .ask(name, values)
            .map(drop)
            .map_err(|error| rows_fail(&error.to_string()))
    }

    fn changed(
        &self,
        name: &str,
        project_id: &str,
        value: impl Serialize,
    ) -> Result<Project, WorkflowError> {
        self.row(name, json!([project_id, value]))?;
        Ok(Projects::get(&*self.fake, project_id)?.unwrap())
    }
}

impl Projects for Desk {
    fn list(&self) -> Result<Vec<Project>, WorkflowError> {
        self.quiet::<Value>("list-fails", "")
            .map_err(|message| rows_fail(&message))?;
        Projects::list(&*self.fake)
    }

    fn list_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        Ok(Vec::new())
    }

    fn get(&self, project_id: &str) -> Result<Option<Project>, WorkflowError> {
        Projects::get(&*self.fake, project_id)
    }

    fn is_hidden(&self, _: &str) -> Result<bool, WorkflowError> {
        unreachable!()
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        unreachable!()
    }

    fn context_path(&self, _: &str) -> Result<Option<String>, WorkflowError> {
        unreachable!()
    }
}

fn group(id: &str) -> ProjectGroup {
    typed(json!({ "id": id, "name": "Group", "position": 0, "is_collapsed": false }))
}

impl ProjectRows for Desk {
    fn on_host(&self, host_id: &str) -> Result<Vec<Project>, WorkflowError> {
        self.quiet::<Value>("on-host-fails", "")
            .map_err(|message| rows_fail(&message))?;
        let mut projects = Projects::list(&*self.fake)?;
        projects.retain(|project| json!(project)["remote"]["hostId"] == host_id);
        Ok(projects)
    }

    fn last_opened(&self) -> Result<Option<Project>, WorkflowError> {
        Ok(Projects::list(&*self.fake)?.into_iter().next())
    }

    fn update_last_opened(&self, project_id: &str) -> Result<(), WorkflowError> {
        self.row("touch", json!([project_id]))
    }

    fn delete(&self, project_id: &str) -> Result<(), WorkflowError> {
        self.row("delete", json!([project_id]))
    }

    fn rename(&self, project_id: &str, name: &str) -> Result<Project, WorkflowError> {
        self.changed("rename", project_id, name)
    }

    fn set_default_agent(&self, project_id: &str, agent: &str) -> Result<Project, WorkflowError> {
        self.changed("set-agent", project_id, agent)
    }

    fn set_default_model(
        &self,
        project_id: &str,
        model: Option<&str>,
    ) -> Result<Project, WorkflowError> {
        self.changed("set-model", project_id, model)
    }

    fn set_default_effort(
        &self,
        project_id: &str,
        effort: Option<&str>,
    ) -> Result<Project, WorkflowError> {
        self.changed("set-effort", project_id, effort)
    }

    fn reorder(&self, project_ids: &[String]) -> Result<(), WorkflowError> {
        self.row("reorder", json!([project_ids]))
    }

    fn set_group(&self, project_id: &str, group_id: Option<&str>) -> Result<(), WorkflowError> {
        self.row("set-group", json!([project_id, group_id]))
    }

    fn groups(&self) -> Result<Vec<ProjectGroup>, WorkflowError> {
        self.quiet::<Value>("groups-fail", "")
            .map_err(|message| rows_fail(&message))?;
        Ok(vec![group("g")])
    }

    fn create_group(&self, name: &str) -> Result<ProjectGroup, WorkflowError> {
        self.row("create-group", json!([name]))?;
        Ok(group("new"))
    }

    fn update_group(&self, group_id: &str, name: &str) -> Result<ProjectGroup, WorkflowError> {
        self.row("update-group", json!([group_id, name]))?;
        Ok(group(group_id))
    }

    fn delete_group(&self, group_id: &str) -> Result<(), WorkflowError> {
        self.row("delete-group", json!([group_id]))
    }

    fn reorder_groups(&self, group_ids: &[String]) -> Result<(), WorkflowError> {
        self.row("reorder-groups", json!([group_ids]))
    }

    fn set_group_collapsed(&self, group_id: &str, is_collapsed: bool) -> Result<(), WorkflowError> {
        self.row("collapse-group", json!([group_id, is_collapsed]))
    }
}

impl OpenProject for Desk {
    fn id(&self) -> Option<String> {
        self.shown.borrow().as_ref().map(|(id, _)| id.clone())
    }

    fn path(&self) -> Option<String> {
        self.shown.borrow().as_ref().map(|(_, path)| path.clone())
    }

    fn close(&self) {
        self.shown.take();
    }
}

impl ShownProject for Desk {
    fn show(&self, project_id: &str, project_path: &str) {
        let shown = (project_id.to_owned(), project_path.to_owned());
        self.shown.replace(Some(shown));
    }
}

impl ProjectWindow for FakeApp {
    fn runs_interrupted(&self, project_id: &str, count: usize) {
        let interrupted = json!({ "projectId": project_id, "count": count });
        self.tell("send", json!(["automation:runsInterrupted", interrupted]))
    }

    fn links_changed(&self, project_id: &str) -> Result<(), Failure> {
        if self.is_destroyed() {
            return Ok(());
        }
        self.ask("send", json!(["task:prLinkChanged", project_id]))
            .map(drop)
    }
}

impl ProjectSessions for FakeApp {
    fn remove(&self, session_id: &str) -> Result<(), Failure> {
        self.ask("remove", json!([session_id])).map(drop)
    }

    fn remove_of_task(&self, task_id: &str) -> Done {
        let removed = self.later("remove-of-task", json!([task_id]));
        Box::pin(removed.map(|answer| answer.map(drop)))
    }

    fn close_in_host(&self, project_id: &str) -> Done {
        let closed = self.later("close-in-host", json!([project_id]));
        Box::pin(closed.map(|answer| answer.map(drop)))
    }

    fn has_live_or_starting_in_project(&self, project_id: &str) -> bool {
        self.quiet::<String>("busy-project", "").as_deref() == Some(project_id)
    }
}

impl Agents for Desk {
    /// No recording asks for an agent itself.
    fn get(&self, _: &str) -> Option<Rc<dyn ServiceAgent>> {
        None
    }

    fn names(&self) -> Vec<String> {
        self.fake.quiet("agent-names", "").unwrap_or_default()
    }
}

impl ProjectAgents for Desk {
    fn has(&self, agent: &str) -> bool {
        self.names().iter().any(|name| name == agent)
    }

    fn remove_hooks(&self, directory: &str) -> Result<(), Failure> {
        for name in self.names() {
            self.fake.ask("remove-hooks", json!([name, directory]))?;
        }
        Ok(())
    }
}

impl DeletedProjectParts for Desk {
    fn detach_from_workflows(&self, project_id: &str) -> Result<(), Failure> {
        self.fake
            .ask("detach-workflows", json!([project_id]))
            .map(drop)
    }

    fn end_leftovers(
        &self,
        project_path: &str,
        tasks: &[Task],
    ) -> LocalBoxFuture<'static, Result<HashSet<String>, Failure>> {
        let task_ids: Vec<_> = tasks.iter().map(|task| &task.id).collect();
        let asked = json!([project_path, task_ids, "project_delete"]);
        let ended = self.later::<HashSet<String>>("end-leftovers", asked);
        Box::pin(ended.map(|answer| answer.map(Option::unwrap_or_default)))
    }

    fn close_index(&self, project_id: &str) -> Done {
        self.done("close-index", json!([project_id]))
    }

    fn close_database(&self, project_id: &str) {
        self.fake.tell("close-database", json!([project_id]))
    }

    fn database_path(&self, project_id: &str) -> String {
        format!("/data/projects/{project_id}.db")
    }
}

impl ProjectGit for Desk {
    fn is_folder<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool> {
        let found = self.disk.stat(folder);
        Box::pin(async { found.is_ok_and(|found| found.kind == EntryKind::Directory) })
    }

    fn is_git_repo<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(async { self.is("is-git") })
    }

    fn is_inside_worktree<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(async { self.is("inside-worktree") })
    }

    fn has_commits<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(async { self.is("has-commits") })
    }

    fn branch<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, Option<String>> {
        Box::pin(async { self.fake.quiet("branch", "") })
    }

    fn ensure<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, EnsureGitRepoResult> {
        Box::pin(async move {
            let answer = self
                .fake
                .later("ensure-git", json!([folder]))
                .await
                .unwrap();
            EnsureGitRepoResult {
                ok: answer["ok"] == true,
                created: answer["created"] == true,
                error: answer["error"].as_str().map(str::to_owned),
            }
        })
    }

    fn probe_on_host<'a>(
        &'a self,
        folder: &str,
    ) -> Option<LocalBoxFuture<'a, Result<HostGitProbe, Failure>>> {
        if !self.is("is-on-host") {
            return None;
        }
        let probe = self.fake.later("probe-host", json!([folder]));
        Some(Box::pin(async {
            let probe = probe.await?;
            Ok(HostGitProbe {
                is_git_repo: probe["isGitRepo"] == true,
                is_inside_worktree: probe["isInsideWorktree"] == true,
                has_commits: probe["hasCommits"] == true,
                current_branch: probe["currentBranch"].as_str().map(str::to_owned),
            })
        }))
    }

    fn tracking<'a>(&'a self, folder: &'a str, file: &'a str) -> LocalBoxFuture<'a, FileTracking> {
        Box::pin(async move {
            let answer = self.later::<String>("tracking", json!([folder, file]));
            match answer.await.unwrap().as_deref() {
                None => FileTracking::Untracked,
                Some("tracked") => FileTracking::Tracked,
                Some("unknown") => FileTracking::Unknown,
                Some(other) => panic!("no tracking {other}"),
            }
        })
    }

    fn remove_worktree(&self, removal: ProjectWorktreeRemoval) -> Done {
        let options = removal.options;
        let owner = options.owner.unwrap();
        let owner = json!({ "id": owner.id, "branch": owner.branch });
        let caller = options.caller.unwrap().as_str();
        let asked = json!([
            removal.worktree_path,
            owner,
            caller,
            options.reap_left_running
        ]);
        self.done("remove-worktree", asked)
    }

    fn discard_spares<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        self.done("discard-spares", json!([project_path]))
    }

    fn remove_folder<'a>(
        &'a self,
        folder: &'a str,
        options: &'a RemoveWithRetryOptions,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let budget = options.budget.map(|budget| budget.as_millis());
        self.done("remove-claude-folder", json!([folder, budget]))
    }

    fn clear_queue(&self, project_path: &str) {
        self.fake.tell("clear-queue", json!([project_path]))
    }
}

impl Desk {
    fn apply_board(&self) -> Result<Vec<String>, RepositoryError> {
        let answer = self.fake.ask("apply-board", json!([]));
        let warnings = answer.map(typed::<Option<Vec<String>>>);
        let warnings = warnings.map_err(|error| {
            RepositoryError::Sqlite(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
                Some(error.to_string()),
            ))
        })?;
        Ok(warnings.unwrap_or_default())
    }
}

impl ProjectBoard for Desk {
    fn attach(&self, project_id: &str, project_path: &str) {
        self.fake
            .tell("attach-board", json!([project_id, project_path]))
    }

    fn ready_for_reconcile(&self) -> Option<LocalBoxFuture<'static, ()>> {
        self.fake.quiet::<Value>("host-config", "")?;
        Some(Box::pin(
            self.done("host-config", json!([])).map(Result::unwrap),
        ))
    }

    fn blocked_reason(&self) -> Option<Text> {
        self.is("board-blocked").then(log_has_details_reason)
    }

    fn exists(&self) -> bool {
        self.fake.quiet("has-board", "").unwrap_or(true)
    }

    fn reconcile(&self) -> LocalBoxFuture<'static, Result<Vec<String>, RepositoryError>> {
        let warnings = if ProjectBoard::exists(self) {
            self.apply_board()
        } else {
            Ok(Vec::new())
        };
        if warnings.is_ok() {
            self.fake.tell::<()>("export-board", json!([]));
        }
        Box::pin(ready(warnings))
    }

    fn read_files(&self, _project_path: &str) -> LocalBoxFuture<'static, ()> {
        Box::pin(ready(()))
    }

    fn apply_early(&self) -> Result<(), RepositoryError> {
        self.apply_board().map(drop)
    }

    fn send_open_warnings(&self, project_id: &str, warnings: Vec<String>) {
        self.fake
            .tell("open-warnings", json!([project_id, warnings]))
    }

    fn profiles(&self, project_path: &str) -> Result<Vec<BoardProfile>, Failure> {
        let profiles: Option<_> = typed(self.fake.ask("profiles", json!([project_path]))?);
        Ok(profiles.unwrap_or_default())
    }

    fn default_base_branch(&self, project_path: &str) -> Option<String> {
        self.fake.tell("base-branch", json!([project_path]))
    }
}

impl OpenedProjectParts for Desk {
    fn ensure_local_ignores(&self, project_path: &str) -> LocalBoxFuture<'static, ()> {
        let ignoring = self.done("local-ignores", json!([project_path]));
        Box::pin(ignoring.map(Result::unwrap))
    }

    fn apply_runtime_config(&self, project_path: &str) {
        self.fake.tell("runtime-config", json!([project_path]))
    }

    fn start_pull_request_refresh(&self, project: &Project) {
        self.fake.tell("start-pull-requests", json!([project.id]))
    }

    fn start_fetches(&self, project: &Project) {
        self.fake.tell("start-fetches", json!([project.id]))
    }

    fn start_index(&self, project: &Project) {
        self.fake.tell("start-retrieval", json!([project.id]))
    }

    fn run_boot_work(&self, work: LocalBoxFuture<'static, ()>) {
        use kangentic_workflows::agent::agent_app::Background as _;
        match &*self.at_start.borrow() {
            Some(count) => count.set(count.get() + 1),
            None => self.fake.bench.log(json!(["boot-work"])),
        }
        self.fake.bench.spawn(work);
    }

    fn uncaught(&self, error: &Failure) {
        assert!(self.at_start.borrow().is_none(), "the start reports it");
        self.fake.bench.log(json!(["uncaught", error.to_string()]));
    }

    fn count_board(&self, snapshot: &BoardSnapshot) {
        self.fake
            .tell("track-event", json!(["board_snapshot", snapshot]))
    }
}

/// The start of the app opens its project as `openProjectByPath` does, which reports a failed pass. The recording it is
/// compared with is that of `PROJECT_OPEN`, where nobody catches the same failure.
impl Reports for Desk {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) {
        let is_cold_open = tags.iter().any(|(_, value)| *value == "cold_open");
        if is_cold_open && self.at_start.borrow().is_some() {
            assert_eq!(source, "project_recovery");
            self.fake.bench.log(json!(["uncaught", error.to_string()]));
        } else {
            self.fake.report(source, error, tags, detail_tags);
        }
    }
}

/// The passes of a project whose folder is this database's.
struct Sweeps {
    fake: Rc<FakeApp>,
    project_path: String,
}

impl OwnedSweeps for Sweeps {
    fn clean_stale(
        &self,
        keep_session_ids: HashSet<String>,
    ) -> LocalBoxFuture<'static, Result<usize, Failure>> {
        let asked = json!([self.project_path, sorted_ids(&keep_session_ids)]);
        let cleaning = self.fake.later("clean-stale", asked);
        Box::pin(
            cleaning.map(|answer| {
                answer.map(|count| typed::<Option<usize>>(count).unwrap_or_default())
            }),
        )
    }

    fn sweep_spares(&self) {
        self.fake.tell("sweep-spares", json!([self.project_path]))
    }
}

fn names(profiles: &[BoardProfile]) -> Vec<&String> {
    profiles.iter().map(|profile| &profile.name).collect()
}

impl RecoveryPasses for Desk {
    fn verify_ownership(
        &self,
        project: &Project,
    ) -> LocalBoxFuture<'static, Result<Standing, Failure>> {
        let verifying = self.fake.later("verify", json!([project.path]));
        let sweeps = Sweeps {
            fake: self.fake.clone(),
            project_path: project.path.clone(),
        };
        Box::pin(async {
            let standing = verifying.await?;
            Ok(match standing["kind"].as_str() {
                None => Standing::Owned(Rc::new(sweeps)),
                Some("foreign") => Standing::Foreign {
                    owner_database: typed(standing["ownerDatabase"].clone()),
                },
                Some("unclaimed") => Standing::Unclaimed,
                Some(other) => panic!("no standing {other}"),
            })
        })
    }

    fn sweep_automation_runs(&self, _: &Project) -> usize {
        let count: Option<usize> = self.fake.tell("sweep-runs", json!([]));
        count.unwrap_or_default()
    }

    fn refresh_issue_titles(
        &self,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>> {
        let refresh = self.later::<Vec<String>>("issue-titles", json!([project_id]));
        Box::pin(refresh.map(|answer| answer.map(Option::unwrap_or_default)))
    }

    fn resume_suspended(&self, project: &Project, resume: ProjectResume) -> Done {
        let given = json!({
            "profiles": names(&resume.profiles),
            "only": resume.only_session_ids.as_ref().map(sorted_ids),
            "regardless": resume.resume_regardless,
            "branch": resume.board_default_base_branch,
            "rejoins": resume.snapshots.is_some(),
        });
        let resuming = self.fake.later("resume", json!([project.id, given]));
        let bench = self.fake.bench.clone();
        Box::pin(async move {
            let told = resuming.await?;
            let text = |member: &Value, name: &str| member[name].as_str().unwrap().to_owned();
            if let Some(notice) = told.get("expired") {
                resume.told.conversation_expired(typed(notice.clone()));
            }
            if let Some(replayed) = told.get("replayed") {
                resume.told.owed_prompt_replayed(&OwedPromptReplay {
                    project_id: text(replayed, "projectId"),
                    task_id: text(replayed, "taskId"),
                    session_id: text(replayed, "sessionId"),
                    prompt: text(replayed, "prompt"),
                });
            }
            if let Some(owed) = told.get("owed") {
                resume.told.messages_owed(MessagesOwed {
                    project_id: text(owed, "projectId"),
                    task_id: text(owed, "taskId"),
                    session_id: text(owed, "sessionId"),
                    messages: typed(owed["messages"].clone()),
                })?;
            }
            if let Some(host_id) = told["snapshot"].as_str() {
                let snapshots = resume.snapshots.unwrap();
                bench.log(match snapshots(host_id).await {
                    Ok(sessions) => json!(["snapshot-of", sessions.len()]),
                    Err(error) => json!(["no-snapshot", error.to_string()]),
                });
            }
            Ok(())
        })
    }

    fn auto_spawn(&self, project: &Project, spawn: ProjectAutoSpawn) -> Done {
        let lost = spawn.lost_scope.as_ref().map(|lost| {
            [
                sorted_ids(&lost.task_ids),
                sorted_ids(&lost.lost_session_ids),
            ]
        });
        let given = json!({
            "profiles": names(&spawn.profiles), "lost": lost, "starts": spawn.start_first_agent.is_some(),
        });
        let spawning = self.fake.later("auto-spawn", json!([project.id, given]));
        Box::pin(async move {
            let first = spawning.await?;
            let Some(task_id) = first["task"].as_str() else {
                return Ok(());
            };
            let agent = FirstAgent {
                task_id: task_id.to_owned(),
                title: "One".to_owned(),
                swimlane_id: typed(first["lane"].clone()),
            };
            spawn.start_first_agent.unwrap()(agent).await
        })
    }

    fn start_first_agent(
        &self,
        project_id: &str,
        agent: FirstAgent,
        start_path: LaunchStartPath,
    ) -> Done {
        let asked = json!([project_id, agent.task_id, agent.swimlane_id, start_path]);
        self.done("first-agent", asked)
    }

    fn conversation_expired(&self, notice: ConversationExpiredNotice) {
        self.fake.tell("expired", json!([notice]))
    }

    fn replay_tool_breakdowns(
        &self,
        sessions_folder: &str,
        session_ids: &[String],
    ) -> LocalBoxFuture<'static, Result<ToolBreakdownReplayResult, Failure>> {
        let replaying = self
            .fake
            .later("replay-tools", json!([sessions_folder, session_ids]));
        Box::pin(replaying.map(|answer| {
            let answer = answer?;
            Ok(match answer {
                Value::Null => ToolBreakdownReplayResult::default(),
                answer => ToolBreakdownReplayResult {
                    breakdowns: typed(answer["breakdowns"].clone()),
                    unreadable: typed(answer["unreadable"].clone()),
                },
            })
        }))
    }
}

impl TerminalRestores for Desk {
    fn claim(&self, project_id: &str) {
        self.fake.tell("claim-terminals", json!([project_id]))
    }

    fn start(&self, project_id: &str) {
        self.fake.tell("start-terminals", json!([project_id]))
    }

    fn skip(&self, project_id: &str) {
        self.fake.tell("skip-terminals", json!([project_id]))
    }
}

impl HostedTerminals for Desk {
    fn list(&self, project_id: &str) -> Result<Vec<HostedTerminal>, Failure> {
        let terminals: Option<Vec<Value>> = self.quiet("hosted", project_id)?;
        let terminals = terminals.unwrap_or_default().into_iter();
        let terminals = terminals.map(|terminal| HostedTerminal {
            session_id: typed(terminal["sessionId"].clone()),
            host_id: typed(terminal["hostId"].clone()),
        });
        Ok(terminals.collect())
    }

    fn recover(&self, project: &Project) -> Done {
        self.done("recover-hosted", json!([project.id]))
    }
}

impl ProjectHosts for Desk {
    fn is_connected(&self, host_id: &str) -> bool {
        self.fake.quiet("connected", host_id).unwrap_or_default()
    }

    fn snapshot(
        &self,
        host_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, Failure>> {
        let snapshot = self.later::<Vec<HelperSessionRecord>>("snapshot", json!([host_id]));
        Box::pin(snapshot.map(|answer| answer.map(Option::unwrap_or_default)))
    }

    fn consider_program_update(&self, host_id: &str) {
        self.fake.tell("consider-update", json!([host_id]))
    }

    fn expect_first_connect(&self, host_id: &str) {
        self.fake.tell("expect-connect", json!([host_id]))
    }

    fn is_reveal_pending(&self, host_id: &str) -> Result<bool, Failure> {
        Ok(self.quiet("reveal", host_id)?.unwrap_or_default())
    }

    fn clear_reveal_pending(&self, host_id: &str) -> Result<(), Failure> {
        self.fake.ask("clear-reveal", json!([host_id])).map(drop)
    }

    fn end_sessions_left_running(
        &self,
        host_id: &str,
        project_ids: HashSet<String>,
        keep_session_ids: HashSet<String>,
    ) -> LocalBoxFuture<'static, Result<usize, Failure>> {
        let asked = json!([
            host_id,
            sorted_ids(&project_ids),
            sorted_ids(&keep_session_ids)
        ]);
        let ended = self.later::<usize>("end-left-running", asked);
        Box::pin(ended.map(|answer| answer.map(Option::unwrap_or_default)))
    }

    fn remove_shell_folder(
        &self,
        folder: &str,
    ) -> Option<LocalBoxFuture<'static, Result<Option<ProjectFolderLeft>, Failure>>> {
        (!self.is("no-admin")).then(|| self.later("remove-shell-folder", json!([folder])))
    }
}

/// What a project that is deleted needs of the rest. `FakeApp` answers the same with its own open project.
impl PullRequestRefresh for Desk {
    fn stop(&self, project_id: &str) {
        self.fake.tell("stop-pull-requests", json!([project_id]))
    }
}

impl ProjectWork for Desk {
    fn pause_workflows<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, ()> {
        unreachable!()
    }

    fn end_workflow_agents<'a>(&'a self, project_id: &'a str) -> LocalBoxFuture<'a, ()> {
        let ended = self.done("end-workflow-agents", json!([project_id]));
        Box::pin(ended.map(Result::unwrap))
    }

    fn end_design_agents<'a>(
        &'a self,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        self.done("end-design-agents", json!([project_id]))
    }

    fn pause_task<'a>(&'a self, _: &'a str, _: &'a str) -> LocalBoxFuture<'a, Result<(), Failure>> {
        unreachable!()
    }

    fn stop_fetches(&self, project_id: &str) {
        self.fake.tell("stop-fetches", json!([project_id]))
    }

    fn stop_retrieval(&self, project_id: &str) {
        self.fake.tell("stop-retrieval", json!([project_id]))
    }

    fn reconcile_embed_worker(&self) {
        self.fake.tell("reconcile-embed-worker", json!([self.id()]))
    }

    fn detach_board_config(&self) {
        self.fake.tell("detach-board-config", json!([]))
    }

    fn forget_that_it_was_opened(&self, project_id: &str) {
        self.opened.forget(project_id);
        self.fake.tell("forget-opened", json!([project_id]))
    }

    fn forget_command_terminal_restore(&self, project_id: &str) {
        self.fake
            .tell("forget-terminal-restore", json!([project_id]))
    }
}

impl PopOutWindows for Desk {
    fn close_for_task(&self, project_id: &str, task_id: &str) -> Result<usize, Failure> {
        let closed = self
            .fake
            .ask("close-pop-outs", json!([project_id, task_id]))?;
        Ok(typed::<Option<usize>>(closed).unwrap_or_default())
    }

    fn open_keys(&self) -> Vec<String> {
        self.fake.quiet("pop-outs", "").unwrap_or_default()
    }

    fn has_browser(&self, _: &str, _: &str) -> bool {
        unreachable!()
    }

    fn close_browser(&self, _: &str, _: &str) -> Result<(), Failure> {
        unreachable!()
    }
}

impl TaskBrowsers for Desk {
    fn forget_agent_control(&self, project_id: Option<&str>, task_id: &str) {
        self.fake
            .tell("forget-agent-control", json!([project_id, task_id]))
    }

    fn destroy_lanes(&self, task_id: &str) -> usize {
        let closed: Option<usize> = self.fake.tell("destroy-lanes", json!([task_id]));
        closed.unwrap_or_default()
    }

    fn forget_design_browser(&self, task_id: &str) -> usize {
        let closed: Option<usize> = self.fake.tell("forget-design-browser", json!([task_id]));
        closed.unwrap_or_default()
    }
}

/// No recording has a project whose settings another one takes over.
impl ProjectOverrides for Desk {
    fn load(&self, _: &str) -> Option<SettingValues> {
        None
    }

    fn save(&self, _: &str, _: SettingValues) {}

    fn defaults(&self) -> SettingValues {
        SettingValues::default()
    }
}

impl NewProjects for Desk {
    fn create(&self, input: &ProjectCreateInput) -> Result<Project, Failure> {
        self.fake.ask("create", json!([input]))?;
        let mut row = json!(project("made", &input.path));
        let Value::Object(given) = json!(input) else {
            unreachable!()
        };
        row.as_object_mut().unwrap().extend(given);
        Ok(typed(row))
    }
}

impl FirstDesignAgent for Desk {
    fn choose<'a>(&'a self, _: Option<&'a str>) -> LocalBoxFuture<'a, Result<(), Failure>> {
        self.done("first-design-agent", json!([]))
    }
}

impl UsageCounts for Desk {
    fn event(&self, name: &str) {
        self.fake.tell("track-event", json!([name]))
    }

    fn milestone(&self, step: OnboardingMilestone) {
        self.fake.tell("track-milestone", json!([step.as_str()]))
    }
}

impl ToolServer for Desk {
    fn connection(&self, project_id: &str) -> Option<McpConnection> {
        Some(McpConnection {
            url: format!("http://127.0.0.1:4000/mcp/{project_id}"),
            token: "secret".to_owned().into(),
        })
    }
}

impl ProjectFolders for Desk {
    fn delete_removed_worktrees<'a>(&'a self, project_path: &'a str) -> LocalBoxFuture<'a, bool> {
        let deleted = self.later::<bool>("delete-removed", json!([project_path]));
        Box::pin(deleted.map(|answer| answer.unwrap().unwrap_or_default()))
    }

    fn clear_links<'a>(
        &'a self,
        worktree_path: &'a str,
        _: &'a RemoveWithRetryOptions,
    ) -> LocalBoxFuture<'a, bool> {
        let cleared = self.later::<bool>("clear-links", json!([worktree_path]));
        Box::pin(cleared.map(|answer| answer.unwrap().unwrap_or(true)))
    }

    fn exists(&self, path: &str) -> bool {
        self.disk.exists(path)
    }

    fn remove<'a>(
        &'a self,
        folder: &'a str,
        _: Option<&'a CancellationToken>,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        self.done("remove-folder", json!([folder]))
    }

    fn holder_tree<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, &'static str> {
        let holders = self.done("holders", json!([folder]));
        Box::pin(holders.map(|answer| {
            answer.unwrap();
            "own_tree"
        }))
    }

    fn blocked_by<'a>(&'a self, _: &'a Failure) -> LocalBoxFuture<'a, RemovalBlock> {
        Box::pin(std::future::ready(RemovalBlock::Other))
    }
}

impl SentReports for FakeApp {
    fn report_and_tell(
        &self,
        source: &'static str,
        error: &Failure,
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) -> bool {
        self.report(source, &**error, tags, detail_tags);
        self.quiet("was-sent", "").unwrap_or_default()
    }
}

/// A git that knows no repository, so the folders are read.
impl WorkspaceGit for Desk {
    fn run(
        &self,
        _: &str,
        _: &[&str],
        _: Option<String>,
    ) -> LocalBoxFuture<'static, Option<GitAnswer>> {
        let answer = GitAnswer {
            code: 128,
            stdout: String::new(),
        };
        Box::pin(std::future::ready(Some(answer)))
    }
}

impl WorkspaceFolders for Desk {
    fn entries_in(&self, folder: String) -> LocalBoxFuture<'static, io::Result<FolderEntries>> {
        Box::pin(std::future::ready(Disk::entries_in(&*self.disk, &folder)))
    }

    fn missing(&self, paths: Vec<String>) -> LocalBoxFuture<'static, HashSet<String>> {
        let missing = paths.into_iter().filter(|path| !self.disk.exists(path));
        Box::pin(std::future::ready(missing.collect()))
    }
}

/// The files of attachments, which are only looked at.
impl AttachmentFiles for Desk {
    fn create_folder(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }

    fn write(&self, _: &str, _: &[u8]) -> io::Result<()> {
        unreachable!()
    }

    fn read(&self, _: &str) -> io::Result<Vec<u8>> {
        unreachable!()
    }

    fn size(&self, path: &str) -> io::Result<u64> {
        Ok(self.disk.stat(path)?.size)
    }

    fn remove_file(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }

    fn remove_folder(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }

    fn windows_paths(&self) -> bool {
        false
    }
}

/// What the reads that may fail tell. Another thread may read too, so the list of events is not at hand here.
#[derive(Default)]
struct SoftNotes {
    is_shutting_down: AtomicBool,
    events: Mutex<Vec<Value>>,
}

impl SoftNotes {
    fn note(&self, event: Value) {
        self.events.lock().unwrap().push(event);
    }
}

impl ErrorReports for SoftNotes {
    fn report(&self, source: &'static str, error: &CaughtError, tags: ReportTags, _: ReportLevel) {
        self.note(json!(["report", source, error.message, tags, {}]));
    }

    fn send(&self, _: HandledReport) {
        unreachable!()
    }
}

impl ShutdownState for SoftNotes {
    fn is_shutting_down(&self) -> bool {
        self.is_shutting_down.load(Ordering::Relaxed)
    }
}

struct App {
    desk: Rc<Desk>,
    notes: Arc<SoftNotes>,
    held: Rc<kangentic_automations::held_messages::HeldMessages>,
    messages: ProjectMessages,
}

fn soft(notes: &Arc<SoftNotes>) -> Arc<SoftDatabase> {
    let soft = SoftDatabase::new(notes.clone(), notes.clone());
    let told = notes.clone();
    soft.set_failure_notifier(Arc::new(
        move |error: &(dyn Error + 'static), operation: &str| {
            told.note(json!(["database-notice", error.to_string(), operation]));
        },
    ));
    Arc::new(soft)
}

fn app(bench: &Rc<Bench>, given: ProjectWorld) -> App {
    let platform = Platform::Linux;
    let fake = FakeApp::new(bench, given.world);
    let disk = Arc::new(FakeDisk::default());
    for (path, text) in &given.files {
        disk.put(path, text.as_str().unwrap());
    }
    let desk = Rc::new(Desk {
        shown: RefCell::new(fake.id().zip(fake.path())),
        opened: OpenedProjects::default(),
        at_start: RefCell::default(),
        fake: fake.clone(),
        disk: disk.clone(),
    });
    let notes = Arc::<SoftNotes>::default();
    let deletions = ProjectDeletions::new(platform);
    let held = held_messages(&fake);
    let parts = ProjectParts {
        platform,
        files: disk.clone(),
        rows: desk.clone(),
        shown: desk.clone(),
        window: fake.clone(),
        sessions: fake.clone(),
        repos: ProjectRepos {
            open: desk.clone(),
            projects: desk.clone(),
            attachment_files: desk.clone(),
            ..fake.repos()
        },
        soft: soft(&notes),
        creation: ProjectCreation {
            projects: desk.clone(),
            new_projects: desk.clone(),
            databases: fake.clone(),
            settings: fake.clone(),
            overrides: desk.clone(),
            agents: desk.clone(),
            first_design_agent: desk.clone(),
            remote: None,
            deletions: deletions.clone(),
            counts: desk.clone(),
            files: disk.clone(),
            platform,
        },
        relocation: relocation(&fake, &Rc::new(Signals::default()), platform),
        deletions,
        remover: ProjectFolderRemover {
            folders: desk.clone(),
            reports: fake.clone(),
            app: fake.clone(),
            timers: bench.timers.clone(),
            platform,
        },
        search: ProjectEntrySearch::new(EntrySearchParts {
            git: desk.clone(),
            folders: desk.clone(),
            timers: bench.timers.clone(),
            platform,
        }),
        mcp: ProjectMcpConfig {
            settings: fake.clone(),
            tools: desk.clone(),
            files: disk,
            reports: fake.clone(),
            platform,
        },
        git: desk.clone(),
        board: desk.clone(),
        agents: desk.clone(),
        work: desk.clone(),
        pull_requests: desk.clone(),
        deleted: desk.clone(),
        started: desk.clone(),
        opened: desk.opened.clone(),
        passes: desk.clone(),
        terminals: desk.clone(),
        hosted_terminals: desk.clone(),
        hosts: desk
            .is("hosts")
            .then(|| desk.clone() as Rc<dyn ProjectHosts>),
        held: held.clone(),
        owed: fake.clone(),
        verifiers: fake.clone(),
        windows: TaskWindows {
            pop_outs: desk.clone(),
            browsers: desk.clone(),
            reports: fake.clone(),
        },
        expired: Rc::new(PendingConversationExpired::default()),
        announcer: Rc::new(TaskWriteAnnouncer {
            window: fake.clone(),
            board_events: fake.clone(),
            app: fake.clone(),
            reports: fake.clone(),
        }),
        app: fake.clone(),
        background: bench.clone(),
        reports: desk.clone(),
        sent_reports: fake,
        translate: Text::english,
    };
    App {
        messages: ProjectMessages::new(parts),
        desk,
        notes,
        held,
    }
}

fn answered(answer: Result<impl Serialize, Failure>) -> Answer {
    Answer::Now(answer.map(|answer| json!(answer)))
}

fn nothing(answer: Result<(), Failure>) -> Answer {
    match answer {
        Ok(()) => Answer::Nothing,
        Err(error) => Answer::Now(Err(error)),
    }
}

fn later<T: Serialize>(work: impl Future<Output = Result<T, Failure>> + 'static) -> Answer {
    Answer::later(async move { Ok(json!(work.await?)) })
}

impl App {
    /// A read that may fail, with what it told.
    fn softly<T: Serialize>(&self, read: impl FnOnce(&ProjectMessages) -> T) -> Answer {
        let is_shutting_down = self.desk.fake.is_shutting_down();
        self.notes
            .is_shutting_down
            .store(is_shutting_down, Ordering::Relaxed);
        let answer = json!(read(&self.messages));
        for event in self.notes.events.lock().unwrap().drain(..) {
            self.desk.fake.bench.log(event);
        }
        Answer::Now(Ok(answer))
    }

    fn send(&self, values: &Values<'_>) -> Answer {
        let messages = self.messages.clone();
        let (id, name) = (|| values.text(1), || values.text(2));
        let maybe = || values.get::<Option<String>>(2);
        match values.text(0).as_str() {
            "project:list" => self.softly(ProjectMessages::list),
            "project:getCurrent" => self.softly(ProjectMessages::current),
            "project:reorder" => nothing(messages.reorder(&values.get::<Vec<String>>(1))),
            "project:setGroup" => nothing(messages.set_group(&id(), maybe().as_deref())),
            "project:rename" => answered(messages.rename(&id(), &name())),
            "project:setDefaultAgent" => answered(messages.set_default_agent(&id(), &name())),
            "project:setDefaultModel" => {
                answered(messages.set_default_model(&id(), maybe().as_deref()))
            }
            "project:setDefaultEffort" => {
                answered(messages.set_default_effort(&id(), maybe().as_deref()))
            }
            "project:relocate" => {
                let (id, folder) = (id(), name());
                let options = ProjectRelocateOptions { mode: None };
                later(async move { messages.relocate(&id, &folder, options).await })
            }
            "project:probePath" => {
                let folder = id();
                later(async move { messages.probe_path(&folder).await })
            }
            "project:ensureGit" => {
                let folder = id();
                later(async move { Ok(messages.ensure_git(&folder).await) })
            }
            "project:searchEntries" => {
                let input = values.get(1);
                later(async move { messages.search_entries(&input).await })
            }
            "project:create" => {
                let input = values.get(1);
                later(async move { messages.create(&input).await })
            }
            "project:open" => {
                let is_at_start = self.desk.at_start.borrow().is_some();
                let opened = if is_at_start {
                    messages.open_at_start(&id())
                } else {
                    messages.open(&id())
                };
                later(async { opened })
            }
            "project:openByPath" => {
                let (folder, overrides) = (id(), values.get::<Option<_>>(2));
                later(async move { messages.open_by_path(&folder, overrides.as_ref()).await })
            }
            "project:delete" => {
                let id = id();
                later(async move { messages.delete(&id).await })
            }
            "projectGroup:list" => self.softly(ProjectMessages::groups),
            "projectGroup:create" => {
                let input: Value = values.get(1);
                answered(messages.create_group(input["name"].as_str().unwrap()))
            }
            "projectGroup:update" => answered(messages.update_group(&id(), &name())),
            "projectGroup:delete" => nothing(messages.delete_group(&id())),
            "projectGroup:reorder" => {
                nothing(messages.reorder_groups(&values.get::<Vec<String>>(1)))
            }
            "projectGroup:setCollapsed" => {
                nothing(messages.set_group_collapsed(&id(), values.get(2)))
            }
            other => panic!("no message {other}"),
        }
    }

    fn call(&self, method: &str, values: &Values<'_>) -> Answer {
        let (desk, messages) = (&self.desk, self.messages.clone());
        let ids = || -> Vec<String> {
            (0..)
                .map_while(|index| values.get::<Option<String>>(index))
                .collect()
        };
        match method {
            "now" => desk.fake.now_answers(&values.text(0), values.get(1)),
            "rows" => return answered(Ok(desk.fake.rows(&values.text(0), &values.text(1)))),
            "files" => return answered(Ok(desk.disk.files().keys().collect::<Vec<_>>())),
            "text" => return answered(Ok(&desk.disk.files()[&values.text(0)])),
            "send" => return self.send(values),
            "is-recovered" => return answered(Ok(desk.opened.is_recovered(&values.text(0)))),
            "recovered" => {
                for project_id in ids() {
                    desk.opened.add_recovered(&project_id);
                }
            }
            "hold" => {
                let message = HoldTaskMessage {
                    project_id: "p".to_owned(),
                    task_id: values.text(0),
                    message: values.text(1),
                    ..HoldTaskMessage::default()
                };
                self.held.hold(&message, None).unwrap();
            }
            "delete-from-index" => return nothing(messages.delete_from_index(&values.text(0))),
            "prune" => return later(async move { messages.prune_stale_worktrees().await }),
            "host-first" => {
                let host_id = values.text(0);
                return later(async move {
                    messages.recover_on_host(&host_id).await;
                    Ok(())
                });
            }
            "host-again" => {
                let host_id = values.text(0);
                return later(async move { messages.recover_terminals_on_host(&host_id).await });
            }
            "host-lost" => {
                let sessions: SessionsByProject = values.get(0);
                let terminals: Option<IndexMap<String, Vec<Value>>> = values.get(1);
                let desk = desk.clone();
                return later(async move {
                    let restore = async |project_id: &str, lost: Vec<Value>| {
                        desk.done("restore-terminals", json!([project_id, lost]))
                            .await
                    };
                    let terminals = terminals.unwrap_or_default();
                    messages
                        .recover_after_host_loss(&sessions, terminals, restore)
                        .await
                });
            }
            "program-updated" => {
                let sessions: SessionsByProject = values.get(0);
                return later(async move { messages.resume_after_program_update(&sessions).await });
            }
            "reveal" => {
                let host_id = values.text(0);
                return later(async move { messages.reveal_on_host(&host_id).await });
            }
            "activate" => {
                let projects = ids().into_iter();
                let projects = projects.map(|id| Projects::get(&*desk.fake, &id).unwrap().unwrap());
                let projects: Vec<Project> = projects.collect();
                return later(async move {
                    messages.activate_projects(&projects).await;
                    Ok(())
                });
            }
            "activate-all" => return later(async move { messages.activate_all().await }),
            "last-opened" => {
                return messages
                    .last_opened()
                    .unwrap()
                    .map_or(Answer::Nothing, |project| answered(Ok(project.id)));
            }
            other => panic!("no method {other}"),
        }
        Answer::Nothing
    }
}

#[test]
fn keeps_the_rows_of_the_sidebar() {
    replay("project-rows", app, App::call);
}

#[test]
fn says_what_a_folder_is() {
    replay("project-probes", app, App::call);
}

#[test]
fn opens_a_project() {
    replay("projects-opened", app, App::call);
}

#[test]
fn opens_the_first_project_the_same_way_and_the_launch_waits_for_it() {
    let count = Rc::<Cell<usize>>::default();
    let at_start = |bench: &Rc<Bench>, given: ProjectWorld| {
        let app = app(bench, given);
        app.desk.at_start.replace(Some(Rc::clone(&count)));
        app
    };
    replay("projects-opened", at_start, App::call);
    assert!(count.get() > 0);
}

#[test]
fn opens_the_project_of_a_folder() {
    replay("projects-opened-by-path", app, App::call);
}

#[test]
fn deletes_a_project() {
    replay("projects-deleted", app, App::call);
}

/// `PROJECT_DELETE` for an id with no project: only the row is asked to go, and nothing of a folder is touched.
#[test]
fn deleting_a_project_that_is_not_there_takes_only_its_row() {
    let bench = Bench::new();
    let given: ProjectWorld = serde_json::from_value(json!({})).unwrap();
    let app = app(&bench, given);
    bench.events();
    let messages = app.messages.clone();
    let deleted = messages.delete("gone").now_or_never().unwrap().unwrap();
    assert!(deleted.folder_left.is_none());
    assert_eq!(bench.events(), [json!(["delete", "gone"])]);
}

/// The open project `p` in `/p`, with one task that has a worktree, and the files of its database.
fn one_project(answers: Value) -> ProjectWorld {
    let task = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, \
                display_id, worktree_path, branch_name) VALUES ('0123abcdef', 'One', \
                '00000000-0000-4000-8000-000000000003', 0, 't', 't', 1, \
                '/p/.kangentic/worktrees/1', 'one')";
    serde_json::from_value(json!({
        "projects": [{ "id": "p", "name": "One", "path": "/p" }],
        "files": {
            "/p/README.md": "x",
            "/p/.kangentic/worktrees/1/a": "x",
            "/data/projects/p.db": "x",
            "/data/projects/p.db-wal": "x",
        },
        "sql": { "p": [task] },
        "open": { "id": "p", "path": "/p" },
        "answers": answers,
    }))
    .unwrap()
}

/// What a deletion answered, once it has.
type Deleted = Rc<RefCell<Option<Result<ProjectDeleteResult, Failure>>>>;

/// Begins to delete `p`, and lets it go on as far as it can.
fn begin_to_delete_p(bench: &Rc<Bench>, app: &App) -> Deleted {
    use kangentic_workflows::agent::agent_app::Background as _;

    let (messages, told) = (app.messages.clone(), Deleted::default());
    let keep = told.clone();
    bench.spawn(Box::pin(async move {
        keep.replace(Some(messages.delete("p").await));
    }));
    bench.settle();
    told
}

/// Deletes `p` to the end: what was left of its folder, and what was asked on the way.
fn delete_p(bench: &Rc<Bench>, app: &App) -> (Option<ProjectFolderLeft>, Vec<Value>) {
    bench.events();
    let told = begin_to_delete_p(bench, app);
    let answer = told.take().unwrap().unwrap();
    (answer.folder_left, bench.events())
}

fn asked(events: &[Value], name: &str) -> bool {
    events.iter().any(|event| event[0] == name)
}

fn count_asked(events: &[Value], name: &str) -> usize {
    events.iter().filter(|event| event[0] == name).count()
}

#[test]
fn two_deletions_that_overlap_are_one() {
    let bench = Bench::new();
    let slow = json!({ "remove-folder": { "$after": 500 } });
    let app = app(&bench, one_project(slow));
    bench.events();
    let both = [(); 2].map(|()| begin_to_delete_p(&bench, &app));
    assert!(both.iter().all(|told| told.borrow().is_none()));
    let before = bench.events();
    assert_eq!(count_asked(&before, "delete"), 1, "{before:?}");

    bench.tick(500.0);
    bench.settle();
    for told in both {
        assert!(told.take().unwrap().unwrap().folder_left.is_none());
    }
    let after = bench.events();
    assert_eq!(count_asked(&before, "remove-folder"), 1, "{before:?}");
    assert_eq!(count_asked(&after, "remove-folder"), 0, "{after:?}");
    assert_eq!(count_asked(&after, "delete"), 0, "{after:?}");
}

/// Its row is there until all that runs in it has ended, and to open it would make its database again. With its folder gone, the page
/// must not ask where the folder is now.
#[test]
fn a_project_that_is_being_deleted_is_not_opened_with_its_folder_or_without() {
    for has_folder in [true, false] {
        let bench = Bench::new();
        let slow = json!({ "close-index": { "$after": 500 } });
        let mut given = one_project(slow);
        if !has_folder {
            given.files.retain(|path, _| !path.starts_with("/p/"));
        }
        let app = app(&bench, given);
        let told = begin_to_delete_p(&bench, &app);
        assert!(told.borrow().is_none());
        assert_eq!(
            count_asked(&bench.events(), "delete"),
            0,
            "its row is there"
        );

        let why = app.messages.open("p").unwrap_err();
        assert!(why.is::<RefusalError>());
        assert_eq!(why.to_string(), "PROJECT_BEING_DELETED:p");
        assert_eq!(bench.events(), [Value::Null; 0]);

        bench.tick(500.0);
        bench.settle();
        assert!(told.take().unwrap().is_ok());
        assert_eq!(count_asked(&bench.events(), "delete"), 1);
    }
}

#[test]
fn a_deletion_that_failed_can_be_tried_again() {
    let bench = Bench::new();
    let locked = json!({ "delete": { "$throws": "the database is locked" } });
    let app = app(&bench, one_project(locked));
    for _ in 0..2 {
        bench.events();
        let why = begin_to_delete_p(&bench, &app).take().unwrap().unwrap_err();
        assert_eq!(why.to_string(), "the database is locked");
        assert_eq!(count_asked(&bench.events(), "delete"), 1);
    }
}

/// A link may hide in a folder that nobody could list. The removal of `.kangentic` enters no link, so the rest goes.
#[test]
fn a_worktree_folder_that_cannot_be_listed_is_told_and_the_projects_folder_goes() {
    for (failure, is_told) in [
        (io::ErrorKind::PermissionDenied, true),
        (io::ErrorKind::NotFound, false),
    ] {
        let bench = Bench::new();
        let app = app(&bench, one_project(json!({})));
        let listed = "/p/.kangentic/worktrees";
        app.desk.disk.fail("list", listed, failure);
        let (left, events) = delete_p(&bench, &app);
        assert!(left.is_none());
        assert!(asked(&events, "remove-folder"), "{events:?}");
        let told = events
            .iter()
            .any(|event| event.to_string().contains("delete_links_unreadable"));
        assert_eq!(told, is_told, "{events:?}");
    }
}

/// The report of a folder that stays says what the steps before it could not do.
#[test]
fn a_folder_that_stays_is_reported_with_what_went_wrong_before() {
    for (is_listed, left_running, links_cleared, reap_left_running) in [
        (true, json!([]), "yes", "no"),
        (false, json!(["0123abcdef"]), "no", "yes"),
    ] {
        let bench = Bench::new();
        let answers = json!({
            "remove-folder": { "$throws": "it is busy" },
            "end-leftovers": left_running,
        });
        let app = app(&bench, one_project(answers));
        if !is_listed {
            let denied = io::ErrorKind::PermissionDenied;
            app.desk
                .disk
                .fail("list", "/p/.kangentic/worktrees", denied);
        }
        let (left, events) = delete_p(&bench, &app);
        assert!(left.is_some());
        let report = events
            .iter()
            .find(|event| event.to_string().contains("delete_kangentic_folder"))
            .unwrap();
        assert_eq!(report[4]["links_cleared"], links_cleared);
        assert_eq!(report[4]["reap_left_running"], reap_left_running);
    }
}

#[test]
fn a_database_file_that_will_not_go_is_said_and_the_project_still_goes() {
    let bench = Bench::new();
    let app = app(&bench, one_project(json!({})));
    let denied = io::ErrorKind::PermissionDenied;
    app.desk
        .disk
        .fail("remove", "/data/projects/p.db-wal", denied);
    let log = Log::listen();
    let (left, events) = delete_p(&bench, &app);
    assert!(left.is_none());
    assert!(events.contains(&json!(["delete", "p"])), "{events:?}");
    assert!(!app.desk.disk.files().contains_key("/data/projects/p.db"));
    // The third file is not there, which is no failure.
    log.assert_says(
        &["WARN", "Could not remove /data/projects/p.db-wal"],
        &["p.db-shm"],
    );
}

#[test]
fn a_worktree_that_does_not_come_off_stops_no_deletion_and_is_said() {
    let bench = Bench::new();
    let busy = json!({ "is-git": true, "remove-worktree": { "$throws": "it is busy" } });
    let app = app(&bench, one_project(busy));
    let log = Log::listen();
    let (_, events) = delete_p(&bench, &app);
    assert!(asked(&events, "discard-spares"), "{events:?}");
    assert!(events.contains(&json!(["delete", "p"])), "{events:?}");
    let said = "Failed to detach worktree for task 0123abcd: it is busy";
    log.assert_says(&["ERROR", said], &[]);
}

/// A folder that is no repository has no worktrees to ask git about.
#[test]
fn a_deleted_project_without_a_repository_asks_git_to_remove_nothing() {
    let bench = Bench::new();
    let app = app(&bench, one_project(json!({})));
    let (_, events) = delete_p(&bench, &app);
    assert!(!asked(&events, "remove-worktree"), "{events:?}");
    assert!(!asked(&events, "discard-spares"), "{events:?}");
    assert!(events.contains(&json!(["delete", "p"])), "{events:?}");
}

#[test]
fn takes_out_the_projects_of_previews() {
    replay("projects-pruned", app, App::call);
}

#[test]
fn brings_back_the_projects_on_a_host() {
    replay("projects-on-hosts", app, App::call);
}

#[test]
fn brings_back_what_ended_with_the_terminals_host() {
    replay("projects-after-a-loss", app, App::call);
}

#[test]
fn brings_back_the_projects_that_are_not_shown() {
    replay("projects-activated", app, App::call);
}
