//! `fixtures/record/task_git.ts`

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_git_core::error::{Cause, GitDirectoryMissingError, PlainError};
use kangentic_git_core::history::base_ref::BaseRef;
use kangentic_git_core::process::fetch_throttle::{
    FetchFailureReason, FetchIfStaleOutcome, FetchedBranch,
};
use kangentic_git_core::worktree::worktree_errors::{
    ProjectFolderMissingError, ScriptEnd, WorktreeSetupScriptError,
};
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::create::spare_worktree::{SpareInputs, SpareProjectHooks};
use kangentic_git_worktrees::git::git_queue::{GitQueuePriority, GitWaitProgress};
use kangentic_git_worktrees::worktree_manager::{
    EnsureWorktreeResult, WorktreeCreateResult, WorktreeGitConfig, WorktreeSetup, WorktreeSkip,
};
use kangentic_i18n::Locale;
use kangentic_shared_types::{
    AppConfig, LaunchStartPath, SpawnWarningKind, Task, WorktreeSkipReason,
};
use kangentic_transition_engine::spawn::early_agent::{EarlyAgent, EarlyAgentHandle};
use kangentic_transition_engine::spawn::spawn_progress::{SpawnPhase, SpawnProgress};
use kangentic_transition_engine_session_startup::StartupWorktrees;
use kangentic_workflows::agent::agent_app::{Background, Settings};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::bench::{Answer, Bench, Values, replay};
use super::cases;
use super::fake_disk::FakeDisk;
use super::world::{FakeApp, World};
use crate::agents::spawn_failure::{
    LaunchReports, PreflightFailure, SpawnFailureStep, report_move_spawn_failure, spawn_failure_of,
};
use crate::app::Failure;
use crate::projects::pending_conversation_expired::PendingConversationExpired;
use crate::worktrees::default_base_branch::first_named;
use crate::worktrees::directory_occupant::{
    Blocker, BranchCheckoutBlockedError, find_live_session_in_directory,
};
use crate::worktrees::task_git::notices::{SpawnNotices, SpawnWarning};
use crate::worktrees::task_git::outside::{
    Creation, EarlyStart, Held, LockRequest, OnFetchOutcome, OnProgress, OnWaitProgress,
    ProjectWorktrees, SpareClaims, SpareRequest, TakenSpare, TaskWorktrees, Told, Work,
};
use crate::worktrees::task_git::system::BRIEF;
use crate::worktrees::task_git::{
    CheckoutOptions, EnsureOptions, InitScriptMode, LaunchEarly, SharedTask, Spares, TaskGit,
};
use crate::worktrees::worktree_setup_error::WorktreeSetupError;
use kangentic_port_fixtures::Log;

const TASK: &str = "task-1234567890";

#[derive(Deserialize)]
pub(super) struct GitWorld {
    #[serde(flatten)]
    world: World,
    #[serde(default)]
    files: Map<String, Value>,
}

impl GitWorld {
    /// The app and the disk it runs on.
    pub(super) fn into_app(self, bench: &Rc<Bench>) -> (Rc<FakeApp>, Arc<FakeDisk>) {
        let disk = FakeDisk::default();
        for (path, text) in &self.files {
            disk.put(path, text.as_str().unwrap());
        }
        (FakeApp::new(bench, self.world), Arc::new(disk))
    }
}

/// The errors that have a kind of their own, by what an answer throws.
fn failed(error: Failure) -> WorktreeError {
    match error.to_string() {
        text if text == AbortError.to_string() => AbortError.into(),
        text if text == "no folder" => GitDirectoryMissingError::default().into(),
        text => PlainError::new(text).into(),
    }
}

/// Written down when it is let go of.
struct Noted(Rc<Bench>, &'static str);

impl Drop for Noted {
    fn drop(&mut self) {
        self.0.log(json!([self.1]));
    }
}

fn reason_of(name: &str) -> FetchFailureReason {
    use FetchFailureReason::{Abort, Auth, BranchMissing, Network, NoRemote, Other, Timeout};
    let reasons = [
        Timeout,
        Auth,
        Network,
        Other,
        Abort,
        NoRemote,
        BranchMissing,
    ];
    let mut reasons = reasons.into_iter();
    reasons.find(|reason| reason.as_str() == name).unwrap()
}

fn created_of(result: &Value) -> WorktreeCreateResult {
    let text = |name: &str| result[name].as_str().map(str::to_owned);
    WorktreeCreateResult {
        worktree_path: text("worktreePath").unwrap(),
        branch_name: text("branchName").unwrap(),
        worktree_folder: text("worktreeFolder").unwrap(),
        base_branch: text("baseBranch"),
        fork_point_sha: text("forkPointSha"),
    }
}

/// The worktrees and git, made of the recording's answers.
#[derive(Clone)]
pub(super) struct FakeWorktrees {
    fake: Rc<FakeApp>,
    /// Stops the script that runs in the background.
    script: Rc<RefCell<Option<CancellationToken>>>,
}

impl FakeWorktrees {
    pub(super) fn of(fake: &Rc<FakeApp>) -> Self {
        Self {
            fake: fake.clone(),
            script: Rc::default(),
        }
    }

    /// Whether a `WorktreeManager` can be made.
    pub(super) fn made(&self) -> Result<(), WorktreeError> {
        let failure: Value = self.fake.quiet("manager", "").unwrap_or_default();
        let message = failure["$throws"].as_str();
        message.map_or(Ok(()), |message| Err(failed(message.into())))
    }

    /// Asks for the project's git lock.
    pub(super) fn lock_as(
        &self,
        project_path: &str,
        label: String,
        priority: GitQueuePriority,
    ) -> Work<'static, Held> {
        let in_background = priority == GitQueuePriority::Background;
        let locked = self.work("lock", json!([project_path, label, in_background]));
        let worktrees = self.clone();
        Box::pin(async move { locked.await.map(|_| worktrees.held("unlock")) })
    }

    pub(super) fn work(&self, name: &str, values: Value) -> Work<'static, Value> {
        let answer = self.fake.later(name, values);
        Box::pin(async move { answer.await.map_err(failed) })
    }

    pub(super) fn done(&self, name: &str, values: Value) -> Work<'static, ()> {
        let answer = self.work(name, values);
        Box::pin(async move { answer.await.map(drop) })
    }

    pub(super) fn certain(&self, name: &str, values: Value) -> LocalBoxFuture<'static, Value> {
        let answer = self.work(name, values);
        Box::pin(async move { answer.await.unwrap() })
    }

    fn outcome(&self, name: &str, first: &str) -> FetchIfStaleOutcome {
        let answer: Value = self.fake.quiet(name, first).unwrap_or_default();
        answer["reason"]
            .as_str()
            .map_or(FetchIfStaleOutcome::Fetched, |reason| {
                FetchIfStaleOutcome::Failed {
                    reason: reason_of(reason),
                    message: "git said no".to_owned(),
                }
            })
    }

    fn tell_base_fetch(&self, on_outcome: Option<OnFetchOutcome>) {
        if let Some(on_outcome) = on_outcome {
            on_outcome(&self.outcome("base-fetch", ""));
        }
    }

    fn held(&self, end: &'static str) -> Held {
        Box::new(Noted(self.fake.bench.clone(), end))
    }
}

fn say(on_progress: Option<&OnProgress>, phase: &str) {
    if let Some(on_progress) = on_progress {
        on_progress(phase);
    }
}

impl StartupWorktrees for FakeWorktrees {
    fn is_taken<'a>(&'a self, _: &'a str, _: &'a Task) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        unreachable!()
    }

    fn may_have_worktree<'a>(
        &'a self,
        _: &'a Task,
        _: &'a str,
        _: bool,
    ) -> LocalBoxFuture<'a, bool> {
        let skip: Option<String> = self.fake.quiet("skip-before", "");
        Box::pin(std::future::ready(skip.is_none()))
    }

    fn local_branch_sha<'a>(
        &'a self,
        project_path: &'a str,
        branch_name: &'a str,
    ) -> LocalBoxFuture<'a, Option<String>> {
        let sha = self.certain("branch-sha", json!([project_path, branch_name]));
        Box::pin(async move { sha.await.as_str().map(str::to_owned) })
    }
}

impl TaskWorktrees for FakeWorktrees {
    fn is_on_host(&self, _: &str) -> bool {
        self.fake.quiet("on-host", "").unwrap_or_default()
    }

    fn is_creation_in_flight(&self, worktree_path: &str) -> bool {
        self.fake
            .quiet("in-flight", worktree_path)
            .unwrap_or_default()
    }

    fn run_creation(
        &self,
        worktree_path: &str,
        _: Option<CancellationToken>,
        creation: Creation,
    ) -> Work<'static, EarlyStart> {
        let waited: Value = self.fake.quiet("waited", worktree_path).unwrap_or_default();
        Box::pin(async move {
            if let Some(message) = waited["$throws"].as_str() {
                return Err(failed(message.into()));
            }
            creation(waited == json!(true)).await
        })
    }

    fn register_background_setup(
        &self,
        worktree_path: &str,
        controller: CancellationToken,
    ) -> Held {
        self.fake.bench.log(json!(["setup-begins", worktree_path]));
        *self.script.borrow_mut() = Some(controller);
        self.held("setup-ends")
    }

    fn avoid_folder_of_another_task<'a>(
        &'a self,
        task: &'a mut Task,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, ()> {
        let folder = self.certain("avoid-folder", json!([project_path, task.worktree_folder]));
        Box::pin(async move {
            if let Some(folder) = folder.await.as_str() {
                task.worktree_folder = Some(folder.to_owned());
            }
        })
    }

    fn prepare_stale_worktree<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
        worktrees_enabled: bool,
        on_progress: Option<OnProgress>,
    ) -> LocalBoxFuture<'a, ()> {
        let prepared = self.certain("stale", json!([task.id, project_path, worktrees_enabled]));
        if self.fake.quiet("stale-says", "").unwrap_or_default() {
            say(on_progress.as_ref(), "fetching");
        }
        Box::pin(async move { drop(prepared.await) })
    }

    fn manager<'a>(&'a self, project_path: &'a str) -> Work<'a, Rc<dyn ProjectWorktrees>> {
        let manager = self.made().map(|()| {
            Rc::new(FakeManager {
                worktrees: self.clone(),
                path: project_path.to_owned(),
            }) as Rc<dyn ProjectWorktrees>
        });
        Box::pin(std::future::ready(manager))
    }

    fn lock(&self, project_path: &str, request: LockRequest) -> Work<'static, Held> {
        let line: Value = self.fake.quiet("line", project_path).unwrap_or_default();
        if let (Some(jobs_ahead), Some(on_wait)) =
            (line["jobsAhead"].as_u64(), request.on_wait_progress)
        {
            on_wait(GitWaitProgress {
                jobs_ahead: usize::try_from(jobs_ahead).unwrap(),
                running_label: line["runningLabel"].as_str().map(str::to_owned),
                running_elapsed_ms: line["runningElapsedMs"].as_i64().unwrap(),
            });
        }
        self.lock_as(project_path, request.label, request.priority)
    }

    fn is_git_repo<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(std::future::ready(
            self.fake.quiet("is-repo", "").unwrap_or(true),
        ))
    }

    fn has_commits<'a>(&'a self, _: &'a str) -> Work<'a, bool> {
        let answer = self.fake.look("has-commits", "").map_err(failed);
        let has_commits = answer.map(|answer| answer.as_bool().unwrap_or(true));
        Box::pin(std::future::ready(has_commits))
    }

    fn classify_base_ref<'a>(
        &'a self,
        project_path: &'a str,
        base: &'a str,
    ) -> LocalBoxFuture<'a, BaseRef> {
        let classified = self.certain("classify", json!([project_path, base]));
        Box::pin(async move {
            let base_ref = classified.await;
            let text = |name: &str| base_ref[name].as_str().map(str::to_owned);
            match base_ref["kind"].as_str() {
                Some("branch") => BaseRef::Branch {
                    local_sha: text("localSha"),
                    remote_sha: text("remoteSha"),
                },
                Some("tag") => BaseRef::Tag {
                    reference: text("ref").unwrap(),
                    sha: text("sha").unwrap(),
                },
                Some("commit") => BaseRef::Commit {
                    sha: text("sha").unwrap(),
                },
                _ => BaseRef::Unresolved,
            }
        })
    }

    fn fetch<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
        signal: Option<CancellationToken>,
    ) -> LocalBoxFuture<'a, FetchedBranch> {
        let fetched = self.certain("fetch", json!([project_path, branch, signal.is_some()]));
        Box::pin(async move {
            let fetched = fetched.await;
            FetchedBranch {
                start_point: fetched["start"].as_str().unwrap_or(branch).to_owned(),
                outcome: self.outcome("fetch", branch),
            }
        })
    }

    fn ref_resolves_locally<'a>(
        &'a self,
        project_path: &'a str,
        reference: &'a str,
    ) -> LocalBoxFuture<'a, bool> {
        let resolves = self.certain("resolves", json!([project_path, reference]));
        Box::pin(async move { resolves.await == json!(true) })
    }

    fn preferred_start_point<'a>(
        &'a self,
        project_path: &'a str,
        name: &'a str,
        local_sha: Option<String>,
    ) -> LocalBoxFuture<'a, Option<String>> {
        let preferred = self.certain("preferred", json!([project_path, name, local_sha]));
        Box::pin(async move { preferred.await.as_str().map(str::to_owned) })
    }

    fn git<'a>(&'a self, project_path: &'a str, args: &'a [&'a str]) -> Work<'a, String> {
        let said = self.work("git", json!([args.join(" "), project_path]));
        Box::pin(async move { Ok(said.await?.as_str().unwrap_or_default().to_owned()) })
    }

    fn git_briefly<'a>(
        &'a self,
        worktree_path: &'a str,
        args: &'a [&'a str],
        signal: Option<CancellationToken>,
    ) -> Work<'a, String> {
        let asked = json!([
            args.join(" "),
            worktree_path,
            BRIEF.as_millis(),
            signal.is_some()
        ]);
        let said = self.work("git-briefly", asked);
        Box::pin(async move { Ok(said.await?.as_str().unwrap_or_default().to_owned()) })
    }
}

struct FakeManager {
    worktrees: FakeWorktrees,
    path: String,
}

fn asked_of(
    worktree_path: &str,
    setup: &WorktreeSetup,
    signal: Option<&CancellationToken>,
) -> Value {
    json!([worktree_path, setup_as_recorded(setup), signal.is_some()])
}

fn setup_as_recorded(setup: &WorktreeSetup) -> Value {
    json!([
        setup.copy_files,
        setup.link_node_modules,
        setup.link_folders,
        setup.init_script
    ])
}

impl ProjectWorktrees for FakeManager {
    /// The original takes its turn for every answer, so no recording has this.
    fn skip_out_of_turn<'a>(
        &'a self,
        _: &'a Task,
        _: bool,
    ) -> LocalBoxFuture<'a, Option<WorktreeSkip>> {
        let reason: Option<WorktreeSkipReason> = self.worktrees.fake.quiet("out-of-turn", "");
        Box::pin(std::future::ready(reason.map(WorktreeSkip::Because)))
    }

    fn ensure<'a>(
        &'a self,
        task: &'a Task,
        config: &'a WorktreeGitConfig,
        told: Told,
    ) -> Work<'a, EnsureWorktreeResult> {
        let asked = json!([
            self.path,
            task.id,
            task.worktree_folder,
            config.worktrees_enabled,
            config.default_base_branch
        ]);
        let made = self.worktrees.work("ensure", asked);
        say(told.on_progress.as_ref(), "creating-worktree");
        self.worktrees.tell_base_fetch(told.on_fetch_outcome);
        // The original keeps its turn to the end, so no recording has this.
        let leaves_early = self.worktrees.fake.quiet("own-folder", "").unwrap_or(false);
        Box::pin(async move {
            let made = made.await?;
            if let Some(on_own_folder) = told.on_own_folder.filter(|_| leaves_early) {
                on_own_folder();
                self.worktrees.fake.bench.log(json!(["own-folder-done"]));
            }
            Ok(match made["reason"].as_str() {
                Some("reused") => EnsureWorktreeResult::Skipped(WorktreeSkip::Reused),
                Some(_) => {
                    let reason = serde_json::from_value(made["reason"].clone()).unwrap();
                    EnsureWorktreeResult::Skipped(WorktreeSkip::Because(reason))
                }
                None => EnsureWorktreeResult::Created(created_of(&made)),
            })
        })
    }

    fn set_up<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        told: Told,
    ) -> Work<'a, ()> {
        let asked = asked_of(worktree_path, setup, told.signal.as_ref());
        let done = self.worktrees.done("set-up", asked);
        say(told.on_progress.as_ref(), "init-script");
        done
    }

    fn prepare_files<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        signal: Option<CancellationToken>,
    ) -> Work<'a, ()> {
        let asked = asked_of(worktree_path, setup, signal.as_ref());
        self.worktrees.done("prepare-files", asked)
    }

    fn copy_files<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        signal: Option<CancellationToken>,
    ) -> Work<'a, ()> {
        let asked = asked_of(worktree_path, setup, signal.as_ref());
        self.worktrees.done("copy-files", asked)
    }

    fn link_folders<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
    ) -> LocalBoxFuture<'a, ()> {
        let asked = json!([worktree_path, setup_as_recorded(setup)]);
        let linked = self.worktrees.certain("link-folders", asked);
        Box::pin(async move { drop(linked.await) })
    }

    fn run_init_script<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        told: Told,
    ) -> Work<'a, ()> {
        let asked = asked_of(worktree_path, setup, told.signal.as_ref());
        let done = self.worktrees.done("script", asked);
        say(told.on_progress.as_ref(), "init-script");
        Box::pin(async move {
            done.await?;
            match told.signal {
                Some(signal) if signal.is_cancelled() => Err(AbortError.into()),
                _ => Ok(()),
            }
        })
    }

    fn checkout_branch<'a>(&'a self, branch_name: &'a str) -> Work<'a, ()> {
        self.worktrees
            .done("switch", json!([self.path, branch_name]))
    }
}

struct FakePool(FakeWorktrees);

impl SpareClaims for FakePool {
    fn claim(&self, request: SpareRequest) -> Work<'static, Option<TakenSpare>> {
        let (inputs, told) = (request.inputs, request.told);
        let inputs = json!({
            "baseBranch": inputs.base_branch, "initScript": inputs.init_script,
            "linkNodeModules": inputs.link_node_modules, "copyFiles": inputs.copy_files,
            "linkFolders": inputs.link_folders,
        });
        let asked = json!([
            request.project_path,
            request.task_id,
            request.task_title,
            inputs,
            told.signal.is_some()
        ]);
        let own_path = self.0.fake.quiet::<String>("own-path", "");
        assert!(own_path.is_none_or(|own_path| own_path == request.worktree_path));
        let claimed = self.0.work("claim", asked);
        say(told.on_progress.as_ref(), "fetching");
        self.0.tell_base_fetch(told.on_fetch_outcome);
        let worktrees = self.0.clone();
        Box::pin(async move {
            let taken = claimed.await?;
            Ok((!taken.is_null()).then(|| TakenSpare {
                result: created_of(&taken["result"]),
                hold: worktrees.held("release"),
                build_install_ms: taken["buildInstallMs"].as_f64(),
            }))
        })
    }

    fn discard<'a>(&'a self, project_path: &'a str, worktree_path: &'a str) -> Work<'a, ()> {
        self.0.done("discard", json!([project_path, worktree_path]))
    }

    fn yield_builds(&self) {
        self.0.fake.bench.log(json!(["yield-builds"]));
    }

    fn note_catch_up<'a>(
        &'a self,
        project_path: &'a str,
        init_script: &'a str,
        catch_up_ms: f64,
        build_install_ms: Option<f64>,
    ) -> LocalBoxFuture<'a, ()> {
        let whole = |milliseconds: f64| -> Value {
            serde_json::from_str(&milliseconds.to_string()).unwrap()
        };
        let asked = json!([
            project_path,
            init_script,
            whole(catch_up_ms),
            build_install_ms.map(whole)
        ]);
        let noted = self.0.certain("catch-up", asked);
        Box::pin(async move { drop(noted.await) })
    }

    fn request(&self, project_path: &str, _: Arc<dyn SpareProjectHooks>) {
        self.0
            .fake
            .bench
            .log(json!(["request-spare", project_path]));
    }
}

/// `SpareHooks` has its own test.
struct NoHooks;

impl SpareProjectHooks for NoHooks {
    fn inputs(&self) -> Result<Option<SpareInputs>, Cause> {
        unreachable!()
    }

    fn referenced_folders(&self) -> Result<HashSet<String>, Cause> {
        unreachable!()
    }
}

/// The settings that a recording names, over the defaults.
struct GitSettings(Rc<FakeApp>);

impl Settings for GitSettings {
    fn effective(&self, project_path: &str) -> Rc<AppConfig> {
        let mut config = AppConfig::default();
        if let Some(changes) = self.0.quiet::<Map<String, Value>>("git", project_path) {
            config.git = with_changes(&config.git, changes);
        }
        if let Some(execution) = self.0.quiet("execution", "") {
            config.agent.execution = execution;
        }
        Rc::new(config)
    }

    fn global(&self) -> Rc<AppConfig> {
        unreachable!()
    }

    fn default_base_branch(&self, project_path: &str) -> String {
        let of_the_board: Option<String> = self.0.quiet("board-branch", "");
        let of_the_board = of_the_board.unwrap_or_else(|| "trunk".to_owned());
        let of_the_config = self.effective(project_path).git.default_base_branch.clone();
        first_named(Some(of_the_board), || of_the_config)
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

pub(super) fn with_changes<T: serde::Serialize + serde::de::DeserializeOwned>(
    before: &T,
    changes: Map<String, Value>,
) -> T {
    let mut value = json!(before);
    value.as_object_mut().unwrap().extend(changes);
    serde_json::from_value(value).unwrap()
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Options {
    project_id: Option<String>,
    mode: Option<String>,
    heard: bool,
    signal: bool,
}

#[derive(Deserialize)]
struct Fault {
    kind: String,
    #[serde(default)]
    message: String,
    title: Option<String>,
}

fn error_of(fault: Fault) -> Failure {
    let blocked_by = |blocker: Blocker| BranchCheckoutBlockedError {
        directory: "/app".to_owned(),
        blocking_task_id: "blocking-task-id".to_owned(),
        blocker,
    };
    match fault.kind.as_str() {
        "blocked" => blocked_by(Blocker::Task { title: fault.title }).into(),
        "terminal" => blocked_by(Blocker::CommandTerminal).into(),
        "cli" => AgentCliNotFoundError::new("codex", "Codex CLI").into(),
        "folder" => ProjectFolderMissingError::new(None).into(),
        "script" => WorktreeSetupScriptError::new(fault.message, ScriptEnd::default(), None).into(),
        "wrapped" => WorktreeSetupError::new(fault.message.into()).into(),
        "wrapped folder" => {
            WorktreeSetupError::new(ProjectFolderMissingError::new(None).into()).into()
        }
        _ => fault.message.into(),
    }
}

fn step_of(name: &str) -> SpawnFailureStep {
    let steps = [
        SpawnFailureStep::Worktree,
        SpawnFailureStep::Checkout,
        SpawnFailureStep::Agent,
    ];
    let mut steps = steps.into_iter();
    steps.find(|step| step.as_str() == name).unwrap()
}

struct App {
    fake: Rc<FakeApp>,
    git: TaskGit,
    expired: Rc<PendingConversationExpired>,
    worktrees: FakeWorktrees,
    caller: CancellationToken,
    /// Only where the world has a board.
    task: Option<SharedTask>,
}

/// Whether the original has a spare for this project. Here one without a script has one too, and
/// `a_project_without_a_script_takes_a_spare_too` plays that.
fn has_original_spare(fake: &Rc<FakeApp>) -> bool {
    let git = GitSettings(fake.clone()).effective("").git.clone();
    git.init_script
        .is_some_and(|script| !script.trim().is_empty())
        || fake.quiet::<bool>("ours", "").is_some()
}

fn app(bench: &Rc<Bench>, given: GitWorld, platform: Platform) -> App {
    let (fake, disk) = given.into_app(bench);
    let worktrees = FakeWorktrees::of(&fake);
    let expired = Rc::new(PendingConversationExpired::default());
    let log = bench.clone();
    let progress = SpawnProgress::new(
        bench.timers.clone(),
        Rc::new(move |task_id, label| {
            log.log(json!(["send", "task:spawnProgress", task_id, label]))
        }),
    );
    let git = TaskGit {
        repos: fake.repos(),
        settings: Rc::new(GitSettings(fake.clone())),
        profiles: fake.clone(),
        sessions: fake.clone(),
        worktrees: Rc::new(worktrees.clone()),
        spares: fake
            .quiet::<bool>("spares", "")
            .filter(|_| has_original_spare(&fake))
            .map(|_| Spares {
                pool: Rc::new(FakePool(worktrees.clone())),
                hooks: Rc::new(|_| Arc::new(NoHooks)),
            }),
        files: disk,
        platform,
        progress,
        notices: Rc::new(SpawnNotices {
            state: fake.clone(),
            window: fake.clone(),
            open: fake.clone(),
            launches: fake.clone(),
            timers: bench.timers.clone(),
            expired: expired.clone(),
            warned: RefCell::default(),
        }),
        messages: fake.clone(),
        timers: bench.timers.clone(),
        background: bench.clone(),
        reports: fake.clone(),
        locale: Rc::new(Locale::default),
    };
    let task = {
        let repos = fake.repos();
        let board = repos.of(Some("p")).ok();
        board.and_then(|board| board.tasks().get_by_id(TASK).unwrap())
    };
    App {
        fake,
        git,
        expired,
        worktrees,
        caller: CancellationToken::new(),
        task: task.map(|task| Rc::new(RefCell::new(task))),
    }
}

impl App {
    fn task(&self) -> &SharedTask {
        self.task.as_ref().unwrap()
    }

    fn task_with(&self, changes: Map<String, Value>) -> Task {
        with_changes(&*self.task().borrow(), changes)
    }

    fn signal(&self, options: &Options) -> Option<CancellationToken> {
        options.signal.then(|| self.caller.clone())
    }

    fn on_progress(&self, options: &Options) -> Option<OnProgress> {
        let bench = self.fake.bench.clone();
        options.heard.then(|| {
            Rc::new(move |phase: &str| bench.log(json!(["progress", phase]))) as OnProgress
        })
    }

    fn on_wait_progress(&self, options: &Options) -> Option<OnWaitProgress> {
        let bench = self.fake.bench.clone();
        let heard = move |wait: GitWaitProgress| {
            let wait = json!({
                "jobsAhead": wait.jobs_ahead, "runningLabel": wait.running_label,
                "runningElapsedMs": wait.running_elapsed_ms,
            });
            bench.log(json!(["waiting", wait]));
        };
        options.heard.then(|| Rc::new(heard) as OnWaitProgress)
    }

    /// Starts the agent that a recording names.
    fn launch(&self) -> LaunchEarly {
        let fake = self.fake.clone();
        Rc::new(move |path| {
            let (fake, cwd) = (fake.clone(), path.to_owned());
            Box::pin(async move {
                let launched = fake
                    .later("launch", json!([cwd]))
                    .await
                    .map_err(|error| Box::new(failed(error)) as Failure)?;
                let Some(session_id) = launched.as_str().map(str::to_owned) else {
                    return Ok(None);
                };
                let agent = EarlyAgent {
                    session_id: session_id.clone(),
                    task_id: TASK.to_owned(),
                    agent_name: "claude".to_owned(),
                    agent_session_id: None,
                    command: "claude".to_owned(),
                    cwd,
                    launch_key: "key".to_owned(),
                    launched_at: 0,
                };
                let teardown = move || -> LocalBoxFuture<'static, Result<(), Caught>> {
                    let ended = fake.later("teardown", json!([session_id]));
                    Box::pin(async move {
                        let ended = ended.await.map(drop);
                        ended.map_err(|error| Caught::named("Error", &error.to_string()))
                    })
                };
                Ok(Some(Rc::new(EarlyAgentHandle::new(
                    agent,
                    Box::new(teardown),
                ))))
            })
        })
    }

    fn ensure(&self, values: &Values<'_>) -> Answer {
        let (path, given): (Option<String>, Options) = (values.get(0), values.get(1));
        let options = EnsureOptions {
            signal: self.signal(&given),
            on_progress: self.on_progress(&given),
            on_wait_progress: self.on_wait_progress(&given),
            init_script: given.mode.as_deref().map(|mode| match mode {
                "background" => InitScriptMode::Background,
                _ => InitScriptMode::HoldPrompt(self.launch()),
            }),
            project_id: given.project_id,
        };
        let (git, task, rows) = (
            self.git.clone(),
            self.task().clone(),
            self.fake.repos().rows("p"),
        );
        Answer::later(async move {
            let agent = git
                .ensure_worktree(&task, &rows, path.as_deref(), options)
                .await?;
            Ok(json!(agent.map(|agent| agent.agent.session_id.clone())))
        })
    }

    fn checkout(&self, values: &Values<'_>) -> Answer {
        let (path, given): (Option<String>, Options) = (values.get(0), values.get(2));
        let options = CheckoutOptions {
            signal: self.signal(&given),
            on_progress: self.on_progress(&given),
            on_wait_progress: self.on_wait_progress(&given),
            project_id: given.project_id,
        };
        let (git, task) = (self.git.clone(), self.task_with(values.get(1)));
        Answer::later(async move {
            git.ensure_branch_checkout(&task, path.as_deref(), &options)
                .await?;
            Ok(Value::Null)
        })
    }

    /// The caller's task, and the row it came from.
    fn look(&self) -> Value {
        let task = json!(*self.task().borrow());
        let names = [
            "worktree_path",
            "worktree_folder",
            "branch_name",
            "resolved_base_branch",
            "worktree_skip_reason",
            "head_sha",
            "title",
        ];
        let placed = names.map(|name| (name.to_owned(), task[name].clone()));
        let query = "SELECT worktree_path, worktree_folder, branch_name, resolved_base_branch, fork_point_sha, \
                     worktree_skip_reason, head_sha FROM tasks";
        json!([Map::from_iter(placed), self.fake.rows("p", query)])
    }

    fn occupant(&self, values: &Values<'_>) -> Answer {
        let (directory, excluded): (String, Option<String>) = (values.get(0), values.get(1));
        let (sessions, platform) = (&*self.git.sessions, self.git.platform);
        find_live_session_in_directory(sessions, platform, &directory, excluded.as_deref())
            .map_or(Answer::Nothing, |occupant| {
                Answer::Now(Ok(json!([occupant.task_id, occupant.is_transient])))
            })
    }

    fn blocked(&self, values: &Values<'_>) {
        let (step, project_id): (String, Option<String>) = (values.get(0), values.get(2));
        let start_path: Option<LaunchStartPath> = values.get(4);
        self.git.notices.spawn_blocked(
            &self.task_with(values.get(3)),
            step_of(&step),
            &*error_of(values.get(1)),
            project_id.as_deref(),
            start_path.unwrap_or(LaunchStartPath::Board),
        );
    }

    fn warning(&self, values: &Values<'_>) {
        let (message, project_id): (String, Option<String>) = (values.get(0), values.get(1));
        let kind: Option<SpawnWarningKind> = values.get(3);
        let warning = SpawnWarning {
            message: &message,
            project_id: project_id.as_deref(),
            cooldown_key: &values.text(2),
            kind: kind.unwrap_or(SpawnWarningKind::BaseNotRefreshed),
        };
        self.git
            .notices
            .spawn_warning(&self.task().borrow(), warning);
    }

    fn move_failure(&self, values: &Values<'_>) -> Value {
        let error = error_of(values.get(0));
        let error: &(dyn Error + 'static) = &*error;
        let start_path: Option<LaunchStartPath> = values.get(2);
        let task = self.task_with(values.get(1));
        let start_path = start_path.unwrap_or(LaunchStartPath::Board);
        report_move_spawn_failure(&*self.fake, &task, error, start_path);
        let (step, cause) = spawn_failure_of(error);
        json!([step.as_str(), cause.to_string()])
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "sql" => app.fake.execute("p", &values.text(0)),
        "ensure" => return app.ensure(values),
        "look" => return Answer::Now(Ok(app.look())),
        "checkout" => return app.checkout(values),
        "abort" => app.caller.cancel(),
        "stop-script" => app.worktrees.script.borrow().as_ref().unwrap().cancel(),
        "label" => app.git.progress.emit(TASK, SpawnPhase::StartingAgent),
        "clear" => app.git.progress.clear(TASK),
        "occupant" => return app.occupant(values),
        "blocked" => app.blocked(values),
        "warning" => app.warning(values),
        "expired" => app.git.notices.conversation_expired(&values.get(0)),
        "take-expired" => return Answer::Now(Ok(json!(app.expired.take(&values.text(0))))),
        "move-failure" => return Answer::Now(Ok(app.move_failure(values))),
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

/// Better than the original, which makes a new worktree for every task of a project without a script.
#[test]
fn a_project_without_a_script_takes_a_spare_too() {
    let row = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id) VALUES \
               ('task-1234567890', 'Fix it', '00000000-0000-4000-8000-000000000003', 0, 't', 't', 12)";
    let folder = "/app/.kangentic/worktrees/12";
    let taken = json!({
        "worktreePath": folder, "branchName": "fix-it-task-123", "worktreeFolder": "12", "baseBranch": "trunk",
        "forkPointSha": null,
    });
    let play = |claim: Value| {
        let world = json!({
            "open": { "id": "p", "path": "/app" },
            "projects": [{ "id": "p", "path": "/app", "default_agent": "claude" }],
            "sql": { "p": [row] },
            "files": { "/app/.git/HEAD": "" },
            "answers": {
                "ensure": taken, "spares": true, "ours": true, "own-path": folder, "git": {}, "claim": claim,
            },
        });
        let bench = Bench::new();
        let app = app(
            &bench,
            serde_json::from_value(world).unwrap(),
            Platform::Linux,
        );
        let Answer::Later(work) = app.ensure(&Values::of(&[json!("/app"), json!({})])) else {
            unreachable!()
        };
        bench.spawn(Box::pin(async move { drop(work.await.unwrap()) }));
        bench.settle();
        let path = app.task().borrow().worktree_path.clone();
        assert_eq!(path.as_deref(), Some(folder));
        let names = bench.log.take().into_iter();
        names
            .filter_map(|event| event[0].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let count =
        |names: &[String], wanted: &str| names.iter().filter(|name| *name == wanted).count();

    let with_spare = play(json!({ "result": taken, "buildInstallMs": null }));
    // Either way the next one is made.
    let without = play(Value::Null);
    for (names, made) in [(&with_spare, 0), (&without, 1)] {
        assert_eq!(count(names, "claim"), 1, "{names:?}");
        assert_eq!(count(names, "ensure"), made, "{names:?}");
        assert_eq!(count(names, "request-spare"), 1, "{names:?}");
        // No script runs, so no build has to wait, and there is no time to compare.
        assert_eq!(count(names, "yield-builds"), 0, "{names:?}");
        assert_eq!(count(names, "catch-up"), 0, "{names:?}");
    }
}

/// A spare that cannot be brought up to date is thrown away, and that folder alone. A worktree is then made as
/// usual. When the project's folder is gone by then, the start fails and nothing else is made.
#[test]
fn a_spare_that_fails_half_way_is_discarded_and_a_fresh_worktree_is_made() {
    let row = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id) VALUES \
               ('task-1234567890', 'Fix it', '00000000-0000-4000-8000-000000000003', 0, 't', 't', 12)";
    let folder = "/app/.kangentic/worktrees/12";
    let made = json!({
        "worktreePath": folder, "branchName": "fix-it-task-123", "worktreeFolder": "12", "baseBranch": "trunk",
        "forkPointSha": null,
    });
    let play = |discard: Value| {
        let world = json!({
            "open": { "id": "p", "path": "/app" },
            "projects": [{ "id": "p", "path": "/app", "default_agent": "claude" }],
            "sql": { "p": [row] },
            "files": { "/app/.git/HEAD": "" },
            "answers": {
                "ensure": made, "spares": true, "ours": true, "own-path": folder, "git": {},
                "claim": { "result": made, "buildInstallMs": null },
                "copy-files": { "$throws": "the copy failed" },
                "discard": discard,
            },
        });
        let bench = Bench::new();
        let app = app(
            &bench,
            serde_json::from_value(world).unwrap(),
            Platform::Linux,
        );
        let Answer::Later(work) = app.ensure(&Values::of(&[json!("/app"), json!({})])) else {
            unreachable!()
        };
        let failed = Rc::new(Cell::new(None));
        let told = failed.clone();
        bench.spawn(Box::pin(async move { told.set(Some(work.await.is_err())) }));
        bench.settle();
        let path = app.task().borrow().worktree_path.clone();
        (bench.log.take(), failed.get(), path)
    };
    let named = |events: &[Value], name: &str| {
        let of_name = events.iter().filter(|event| event[0] == name);
        of_name.cloned().collect::<Vec<_>>()
    };

    let log = Log::listen();
    let (events, failed, path) = play(Value::Null);
    assert_eq!(failed, Some(false), "{events:?}");
    assert_eq!(path.as_deref(), Some(folder));
    assert_eq!(
        named(&events, "discard"),
        [json!(["discard", "/app", folder])]
    );
    assert_eq!(named(&events, "ensure").len(), 1, "{events:?}");
    log.assert_says(
        &[
            "WARN",
            "[SPARE] claim failed for task task-123, creating a fresh worktree:",
            "the copy failed",
        ],
        &[],
    );

    let (events, failed, path) = play(json!({ "$throws": "the project's folder is gone" }));
    assert_eq!(failed, Some(true), "{events:?}");
    assert_eq!(path, None);
    assert_eq!(named(&events, "ensure"), Vec::<Value>::new());
}

/// A task whose worktree folder is gone, and whose start makes no new one, runs in the project's folder. The log says
/// why.
#[test]
fn a_start_in_the_project_folder_for_a_lost_worktree_is_logged() {
    let row = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id, \
               worktree_path) VALUES ('task-1234567890', 'Fix it', '00000000-0000-4000-8000-000000000003', 0, 't', \
               't', 12, '/app/.kangentic/worktrees/12')";
    let world = json!({
        "open": { "id": "p", "path": "/app" },
        "projects": [{ "id": "p", "path": "/app", "default_agent": "claude" }],
        "sql": { "p": [row] },
        "files": { "/app/.git/HEAD": "" },
        "answers": { "execution": { "claude": { "mode": "remote", "workingDirectory": null } } },
    });
    let log = Log::listen();
    let bench = Bench::new();
    let app = app(
        &bench,
        serde_json::from_value(world).unwrap(),
        Platform::Linux,
    );
    let Answer::Later(work) = app.ensure(&Values::of(&[json!("/app"), json!({})])) else {
        unreachable!()
    };
    bench.spawn(Box::pin(async move { drop(work.await.unwrap()) }));
    bench.settle();
    let kept = app
        .fake
        .rows("p", "SELECT worktree_path, worktree_skip_reason FROM tasks");
    assert_eq!(
        kept,
        json!([{ "worktree_path": null, "worktree_skip_reason": "worktree-missing" }])
    );
    log.assert_says(
        &["[WORKTREE] Task task-123: its worktree folder is gone and this start makes none"],
        &[],
    );
}

/// Which agent will run is read from the board of the project. A board that cannot be read, or whose columns cannot,
/// ends the start before git is asked for anything.
#[test]
fn a_start_whose_board_cannot_be_read_makes_no_worktree() {
    let row = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id) VALUES \
               ('task-1234567890', 'Fix it', '00000000-0000-4000-8000-000000000003', 0, 't', 't', 12)";
    let no_columns = "ALTER TABLE swimlanes RENAME TO swimlanes_gone";
    for (path, sql) in [("/other", vec![row]), ("/app", vec![row, no_columns])] {
        let world = json!({
            "open": { "id": "p", "path": "/app" },
            "projects": [
                { "id": "p", "path": "/app", "default_agent": "claude" },
                { "id": "unreadable", "path": "/other", "default_agent": "claude" },
            ],
            "sql": { "p": sql },
            "files": { "/app/.git/HEAD": "", "/other/.git/HEAD": "" },
        });
        let bench = Bench::new();
        let app = app(
            &bench,
            serde_json::from_value(world).unwrap(),
            Platform::Linux,
        );
        let Answer::Later(work) = app.ensure(&Values::of(&[json!(path), json!({})])) else {
            unreachable!()
        };
        let failed = Rc::new(Cell::new(false));
        let kept = failed.clone();
        bench.spawn(Box::pin(async move { kept.set(work.await.is_err()) }));
        bench.settle();
        assert!(failed.get(), "{path}");
        let events = bench.log.take();
        assert!(
            !events.iter().any(|event| event[0] == "ensure"),
            "{events:?}"
        );
    }
}

/// A task of a project that is not the open one is set up with the files and folders of its own project.
#[test]
fn a_worktree_is_set_up_as_its_own_project_says() {
    let row = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id) VALUES \
               ('task-1234567890', 'Fix it', '00000000-0000-4000-8000-000000000003', 0, 't', 't', 12)";
    let set_up_in = |path: &str| {
        let world = json!({
            "open": { "id": "p", "path": "/app" },
            "projects": [
                { "id": "p", "path": "/app", "default_agent": "claude" },
                { "id": "q", "path": "/other", "default_agent": "claude" },
            ],
            "sql": { "p": [row], "q": [] },
            "files": { "/app/.git/HEAD": "", "/other/.git/HEAD": "" },
            "answers": {
                "ensure": {
                    "worktreePath": format!("{path}/.kangentic/worktrees/12"),
                    "branchName": "fix-it-task-123", "worktreeFolder": "12", "baseBranch": "trunk",
                    "forkPointSha": null,
                },
                "git": { "$by": {
                    "/app": { "copyFiles": ["app.env"], "linkFolders": ["app-cache"] },
                    "/other": { "copyFiles": ["other.env"], "linkFolders": ["other-cache"] },
                } },
                "spares": true, "ours": true, "claim": null,
            },
        });
        let bench = Bench::new();
        let app = app(
            &bench,
            serde_json::from_value(world).unwrap(),
            Platform::Linux,
        );
        let Answer::Later(work) = app.ensure(&Values::of(&[json!(path), json!({})])) else {
            unreachable!()
        };
        bench.spawn(Box::pin(async move { drop(work.await.unwrap()) }));
        bench.settle();
        let events = bench.log.take();
        let event = |name: &str| {
            let found = events.iter().find(|event| event[0] == name);
            found.unwrap_or_else(|| panic!("no {name} in {events:?}"))
        };
        let (claimed, set_up) = (&event("claim")[4], &event("set-up")[2]);
        json!([
            [claimed["copyFiles"], claimed["linkFolders"]],
            [set_up[0], set_up[2]]
        ])
    };
    let of_the_app = json!([["app.env"], ["app-cache"]]);
    let of_the_other = json!([["other.env"], ["other-cache"]]);
    assert_eq!(set_up_in("/app"), json!([of_the_app, of_the_app]));
    assert_eq!(set_up_in("/other"), json!([of_the_other, of_the_other]));
}

#[test]
fn replays_how_a_task_gets_its_worktree_and_branch() {
    let fixtures = [
        "task-worktrees",
        "worktree-scripts",
        "spares-adopted",
        "base-drifts",
        "task-branches",
        "newer/task-branches-refused",
        "directory-occupants",
        "spawn-notices",
    ];
    for fixture in fixtures {
        replay(
            fixture,
            |bench, world| app(bench, world, Platform::Linux),
            call,
        );
    }
    let on_windows = |bench: &Rc<Bench>, world| app(bench, world, Platform::Windows);
    replay("directory-occupants-windows", on_windows, call);
}

/// The project's next job of git begins before the rest of this worktree is done, and nothing else changes.
#[test]
fn a_start_leaves_its_turn_when_only_its_own_folder_is_left() {
    let case = cases("task-worktrees").into_iter().find(|case| {
        let world: Value = case.argument(0);
        world["answers"]["ensure"]["worktreePath"].is_string()
    });
    let world: Value = case.unwrap().argument(0);
    let start = |leaves_early: bool| {
        let mut world = world.clone();
        world["answers"]["own-folder"] = json!(leaves_early);
        let bench = Bench::new();
        let app = app(
            &bench,
            serde_json::from_value(world).unwrap(),
            Platform::Linux,
        );
        let Answer::Later(started) = app.ensure(&Values::of(&[json!("/app"), json!({})])) else {
            unreachable!()
        };
        bench.spawn(Box::pin(async move { drop(started.await.unwrap()) }));
        bench.settle();
        (bench.events(), app.look())
    };
    let ((in_turn, left), (mut early, left_early)) = (start(false), start(true));
    let place =
        |events: &[Value], name: &str| events.iter().position(|event| event[0] == name).unwrap();
    let done = place(&early, "own-folder-done");
    assert!(place(&early, "unlock") < done, "{early:?}");
    early.remove(done);
    assert_eq!(early, in_turn);
    assert_eq!(left_early, left);
}

/// The recorded starts that get no worktree, once with their turn in the queue and once without it.
#[test]
fn a_start_that_need_not_wait_does_the_same_without_its_turn() {
    let mut played = 0;
    for case in cases("task-worktrees") {
        let world: Value = case.argument(0);
        let reason = world["answers"]["ensure"]["reason"].as_str();
        let Some(reason @ ("disabled" | "not-a-repo" | "nested-worktree")) = reason else {
            continue;
        };
        let start = |waits: bool| {
            let mut world = world.clone();
            if !waits {
                world["answers"]["out-of-turn"] = json!(reason);
            }
            let bench = Bench::new();
            let app = app(
                &bench,
                serde_json::from_value(world).unwrap(),
                Platform::Linux,
            );
            let Answer::Later(started) = app.ensure(&Values::of(&[json!("/app"), json!({})]))
            else {
                unreachable!()
            };
            bench.spawn(Box::pin(async move { drop(started.await.unwrap()) }));
            bench.settle();
            (bench.events(), app.look())
        };
        let ((mut in_turn, left), (at_once, left_at_once)) = (start(true), start(false));
        in_turn.retain(|event| !["lock", "ensure", "unlock"].contains(&event[0].as_str().unwrap()));
        assert_eq!(at_once, in_turn, "{reason}");
        assert_eq!(left_at_once, left, "{reason}");
        played += 1;
    }
    assert!(played >= 3, "{played} recorded starts were played");
}
