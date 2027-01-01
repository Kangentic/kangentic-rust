//! `fixtures/record/task_cleanup.ts`

use std::future::poll_fn;
use std::rc::Rc;
use std::sync::{Arc, mpsc};

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::wsl_distro::{NetworkingMode, WslDistroFacts};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_automations::{AbortController, AbortSignal};
use kangentic_database::global_in_memory;
use kangentic_git_core::worktree::worktree_head::WorktreeHead;
use kangentic_git_worktrees::git::git_queue::GitQueuePriority;
use kangentic_git_worktrees::git::remote_worktree::{RemoteWorktreeOwnership, WorktreeOwner};
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeRemovalCaller, WorktreeRemovalOptions, WorktreeRemovalProfile,
};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::{AppConfig, Task};
use kangentic_transition_engine::cleanup::cleanup_outside::{LeftoverSweep, SessionEnds};
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::{Background, Settings};
use kangentic_workflows::service::service_app::TaskRemovals;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::runtime::Runtime;

use super::bench::{Answer, Bench, Values, replay};
use super::fake_disk::FakeDisk;
use super::task_git::{FakeWorktrees, GitWorld, with_changes};
use super::terminals::{FakeAgents, FakeHold};
use super::world::FakeApp;
use crate::app::{Agents as _, Failure, TaskLock, TaskLocks};
use crate::cleanup::leftover_process_reports::{
    LeftoverProcessReports, REPORT_MAX_WAIT, REPORT_QUIET,
};
use crate::cleanup::reap_verdict::ReapVerdict;
use crate::cleanup::session_folders::FolderRemoval;
use crate::cleanup::task_cleanup::outside::{
    ChurnReads, DesignAgentEnds, Distros, DraftRemoval, ReapCaller, ReapRequest,
    RemovableWorktrees, TaskSessions, TerminalStops, WorktreePreviews, WorktreeRemover,
};
use crate::cleanup::task_cleanup::removed_worktrees::RemovedWorktrees;
use crate::cleanup::task_cleanup::{
    AccountStops, CleanupOptions, DONE_REMOVAL_RETRY_SCHEDULE, DoneRemovalRetries, DoneRetry,
    ProjectOfTask, ReapOptions, TaskCleanup, WorktreeDeletion,
};
use crate::cleanup::task_delete::{
    AskedTaskIds, TaskArtifacts, TaskDeletion, WorkflowNews, drain_auto_name_asked_ids,
};
use crate::command_terminals::command_terminal_background_session::BackgroundStops as _;
use crate::tasks::task_windows::TaskWindows;
use crate::worktrees::task_git::outside::{Held, Work};
use kangentic_port_fixtures::Log;

const TASK: &str = "task-1234567890";

/// The app's answers, for what other tests fake in another way.
#[derive(Clone)]
struct Ending {
    fake: Rc<FakeApp>,
    worktrees: FakeWorktrees,
}

impl Ending {
    fn done(&self, name: &str, values: Value) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(self.fake.later(name, values).map(|answer| answer.map(drop)))
    }

    fn certain(&self, name: &str, values: Value) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.done(name, values).map(Result::unwrap))
    }

    fn after_quiet<Answer: serde::de::DeserializeOwned>(&self, name: &str) -> Option<Answer> {
        self.fake.quiet(name, "")
    }
}

impl Settings for Ending {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        let mut config = AppConfig::default();
        config.agent.cli_paths = self.after_quiet("cli-paths").unwrap_or_default();
        config.git.auto_cleanup = self.after_quiet("auto-cleanup").unwrap_or(true);
        Rc::new(config)
    }

    fn global(&self) -> Rc<AppConfig> {
        Rc::new(AppConfig {
            stop_leftover_processes: self.after_quiet("stopping").unwrap_or(true),
            ..AppConfig::default()
        })
    }

    fn default_base_branch(&self, _: &str) -> String {
        unreachable!()
    }
}

fn caught(error: &Failure) -> Caught {
    Caught::named("Error", &error.to_string())
}

impl SessionEnds for FakeApp {
    fn kill(&self, session_id: &str) -> Result<(), Caught> {
        let killed = self.ask("kill", json!([session_id]));
        killed.map(drop).map_err(|error| caught(&error))
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        let gone = self.later("await-exit", json!([session_id]));
        Box::pin(async move { gone.await.map(drop).map_err(|error| caught(&error)) })
    }

    fn remove(&self, session_id: &str) -> Result<(), Caught> {
        let removed = self.ask("remove", json!([session_id]));
        removed.map(drop).map_err(|error| caught(&error))
    }
}

impl TaskSessions for FakeApp {
    fn remove_by_task_id(
        &self,
        task_id: &str,
        keep_shell_panes: bool,
    ) -> LocalBoxFuture<'static, ()> {
        let ended = self.later("remove-terminals", json!([task_id, keep_shell_panes]));
        Box::pin(ended.map(|ended| drop(ended.unwrap())))
    }

    fn reap_task_processes(
        &self,
        request: ReapRequest,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>> {
        let tasks = request.tasks.iter();
        let tasks: Vec<Value> = tasks
            .map(|task| json!([task.id, task.worktree_path]))
            .collect();
        let question = json!([
            request.project_path,
            tasks,
            request.stop,
            request.caller.as_str(),
            request.report_hold.is_some(),
            request.wsl_distros
        ]);
        *self.reaped.borrow_mut() = Some(request);
        let reaping = self.later("reap", question);
        Box::pin(async move {
            let entries: Option<_> =
                serde_json::from_value(reaping.await.map_err(|error| caught(&error))?).unwrap();
            Ok(entries.unwrap_or_default())
        })
    }

    fn check_reported_processes(
        &self,
        processes: Vec<ProcessIdentity>,
    ) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        let asked = processes
            .iter()
            .map(|process| json!({ "pid": process.pid, "startKey": process.start_key }));
        let question = json!([asked.collect::<Vec<Value>>()]);
        let checking = self.later("check-processes", question);
        Box::pin(async move {
            let running: Option<_> = serde_json::from_value(checking.await.unwrap()).unwrap();
            running.unwrap_or_else(|| vec![None; processes.len()])
        })
    }
}

impl TerminalStops for Ending {
    fn stop_before_reap<'a>(
        &'a self,
        project_path: Option<&'a str>,
        tasks: &'a [TerminalStopTask],
        signal: Option<&'a AbortSignal>,
    ) -> LocalBoxFuture<'a, ()> {
        let tasks = tasks
            .iter()
            .map(|task| json!([task.id, task.worktree_path, task.title]));
        let question = json!([
            project_path,
            tasks.collect::<Vec<Value>>(),
            signal.is_some()
        ]);
        self.certain("stop-script", question)
    }
}

impl DesignAgentEnds for Ending {
    fn end_for(
        &self,
        project_id: Option<&str>,
        task_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.done("end-design-agent", json!([project_id, task_id]))
    }
}

impl DraftRemoval for Ending {
    fn discard(
        &self,
        project_path: &str,
        task_id: &str,
        retire: bool,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.done("discard-draft", json!([project_path, task_id, retire]))
    }
}

impl FolderRemoval for Ending {
    fn remove(&self, folder: String) -> LocalBoxFuture<'_, Result<(), Failure>> {
        self.done("remove-folder", json!([folder]))
    }
}

/// Written down when it is let go of.
struct Unlocked(Rc<Bench>, String);

impl Drop for Unlocked {
    fn drop(&mut self) {
        self.0.log(json!(["unlock-task", self.1]));
    }
}

impl TaskLocks for FakeApp {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, TaskLock> {
        let locking = self.later("lock-task", json!([task_id]));
        let (bench, task_id) = (self.bench.clone(), task_id.to_owned());
        Box::pin(async move {
            locking.await.unwrap();
            Box::new(Unlocked(bench, task_id)) as TaskLock
        })
    }
}

impl TaskLocks for Ending {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, TaskLock> {
        self.fake.lock(task_id)
    }
}

impl ChurnReads for Ending {
    fn wait_for_churn_read<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()> {
        self.certain("wait-churn", json!([folder]))
    }
}

impl Distros for Ending {
    fn is_running<'a>(&'a self, distro: &'a str) -> LocalBoxFuture<'a, bool> {
        let asked = self.fake.later("distro-running", json!([distro]));
        Box::pin(async { asked.await.unwrap() != json!(false) })
    }

    fn facts<'a>(&'a self, distro: &'a str) -> LocalBoxFuture<'a, Result<WslDistroFacts, Failure>> {
        let asked = self.done("distro-facts", json!([distro]));
        Box::pin(async move {
            asked.await?;
            Ok(WslDistroFacts {
                distro: distro.to_owned(),
                home_linux: String::new(),
                home_unc: String::new(),
                unc_root: String::new(),
                interactive_path: String::new(),
                env: IndexMap::new(),
                networking_mode: NetworkingMode::Nat,
            })
        })
    }
}

fn owner_as_recorded(owner: &WorktreeOwner) -> Value {
    json!({ "id": owner.id, "branch": owner.branch })
}

impl RemovableWorktrees for Ending {
    fn is_on_host(&self, _: &str) -> bool {
        self.after_quiet("on-host").unwrap_or_default()
    }

    fn ownership<'a>(
        &'a self,
        project_path: &'a str,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> Work<'a, Option<RemoteWorktreeOwnership>> {
        if !self.is_on_host(project_path) {
            return Box::pin(std::future::ready(Ok(None)));
        }
        let question = json!([worktree_path, owner_as_recorded(owner)]);
        let asked = self.worktrees.work("ownership", question);
        Box::pin(async {
            Ok(Some(match asked.await?.as_str().unwrap() {
                "ours" => RemoteWorktreeOwnership::Ours,
                "not-ours" => RemoteWorktreeOwnership::NotOurs,
                _ => RemoteWorktreeOwnership::Gone,
            }))
        })
    }

    fn head<'a>(&'a self, worktree_path: &'a str) -> LocalBoxFuture<'a, WorktreeHead> {
        let asked = self.fake.later("head", json!([worktree_path]));
        Box::pin(async {
            let head = asked.await.unwrap();
            let text = |name: &str| head[name].as_str().map(str::to_owned);
            WorktreeHead {
                branch: text("branch"),
                sha: text("sha"),
            }
        })
    }

    fn wait_for_creation<'a>(&'a self, worktree_path: &'a str) -> LocalBoxFuture<'a, ()> {
        self.certain("wait-creation", json!([worktree_path]))
    }

    fn prepare<'a>(
        &'a self,
        worktree_path: &'a str,
        profile: WorktreeRemovalProfile,
    ) -> LocalBoxFuture<'a, ()> {
        self.certain("prepare", json!([worktree_path, name_of(profile)]))
    }

    fn remover<'a>(&'a self, project_path: &'a str) -> Work<'a, Rc<dyn WorktreeRemover>> {
        let made = self.worktrees.made().map(|()| {
            Rc::new(Remover {
                worktrees: self.worktrees.clone(),
                path: project_path.to_owned(),
            }) as Rc<dyn WorktreeRemover>
        });
        Box::pin(std::future::ready(made))
    }

    fn lock_in_background(&self, project_path: &str, label: String) -> Work<'static, Held> {
        self.worktrees
            .lock_as(project_path, label, GitQueuePriority::Background)
    }

    fn schedule_deletion(&self, project_path: &str) {
        self.fake.tell("schedule-deletion", json!([project_path]))
    }
}

struct Remover {
    worktrees: FakeWorktrees,
    path: String,
}

fn name_of(profile: WorktreeRemovalProfile) -> &'static str {
    match profile {
        WorktreeRemovalProfile::Thorough => "thorough",
        WorktreeRemovalProfile::Moderate => "moderate",
        WorktreeRemovalProfile::Fast => "fast",
    }
}

impl WorktreeRemover for Remover {
    fn remove<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Work<'a, bool> {
        let profile = name_of(options.profile);
        let removing = self.worktrees.work(
            "remove-worktree",
            json!([
                worktree_path,
                options.owner.as_ref().map(owner_as_recorded),
                profile,
                options.caller.map(WorktreeRemovalCaller::as_str),
                options.reap_left_running,
                options.stayed_for_ms
            ]),
        );
        Box::pin(async { Ok(removing.await? != json!(false)) })
    }

    fn move_aside<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Work<'a, bool> {
        let owner = options.owner.as_ref().map(owner_as_recorded);
        let moving = self
            .worktrees
            .work("move-aside", json!([worktree_path, owner]));
        Box::pin(async { Ok(moving.await? == json!(true)) })
    }

    fn prune(&self) -> Work<'_, ()> {
        self.worktrees.done("prune", json!([self.path]))
    }

    fn remove_branch<'a>(&'a self, branch_name: &'a str) -> LocalBoxFuture<'a, ()> {
        let removing = self
            .worktrees
            .certain("remove-branch", json!([branch_name]));
        Box::pin(removing.map(drop))
    }
}

impl TaskArtifacts for Ending {
    fn remove(&self, project_path: Option<&str>, task_id: &str) -> LocalBoxFuture<'static, ()> {
        self.certain("remove-artifacts", json!([project_path, task_id]))
    }
}

impl AskedTaskIds for Ending {
    fn read(&self) -> Vec<String> {
        self.after_quiet("asked-ids").unwrap_or_default()
    }

    fn save(&self, task_ids: Vec<String>) {
        self.fake.tell("save-asked-ids", json!([task_ids]))
    }
}

impl WorkflowNews for Ending {
    fn wake(&self) {
        self.fake.tell("wake-workflows", json!([]))
    }

    fn task_changed(&self, task: Option<&Task>, project_id: Option<&str>) {
        let task_id = task.map(|task| &task.id);
        self.fake
            .tell("tell-workflow", json!([task_id, project_id]))
    }
}

fn caller_of(name: &str) -> WorktreeRemovalCaller {
    use WorktreeRemovalCaller::{
        DoneRetryDelayed, DoneRetryFinal, DoneRetryRecheck, DoneRetryStop,
    };
    let callers = [
        DoneRetryDelayed,
        DoneRetryFinal,
        DoneRetryStop,
        DoneRetryRecheck,
    ];
    let mut callers = callers.into_iter();
    callers.find(|caller| caller.as_str() == name).unwrap()
}

fn reaper_of(name: &str) -> ReapCaller {
    use ReapCaller::{CommandTerminal, DoneMove, McpDelete};
    let mut callers = [DoneMove, McpDelete, CommandTerminal].into_iter();
    callers.find(|caller| caller.as_str() == name).unwrap()
}

#[derive(Deserialize)]
struct Ended {
    id: String,
    worktree_path: Option<String>,
    title: Option<String>,
}

/// The options of every call.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Options {
    signal: bool,
    keep_shell_panes: bool,
    wsl_distros: Vec<String>,
    skip_stop_script: bool,
    heard: bool,
    hold: bool,
    caller: Option<String>,
    reap_left_running: bool,
    stayed_for_ms: Option<i64>,
}

impl Options {
    fn signal(&self) -> Option<AbortSignal> {
        self.signal.then(|| AbortController::new().signal().clone())
    }

    fn of_cleanup(&self) -> CleanupOptions {
        CleanupOptions {
            signal: self.signal(),
            keep_shell_panes: self.keep_shell_panes,
        }
    }
}

struct App {
    ending: Ending,
    cleanup: TaskCleanup,
    deletion: TaskDeletion,
    rows: Rc<dyn ProjectRows>,
    /// As it was at the start.
    task: Option<Task>,
}

fn app(bench: &Rc<Bench>, given: GitWorld, platform: Platform) -> App {
    let (fake, disk) = given.into_app(bench);
    let ending = Ending {
        worktrees: FakeWorktrees::of(&fake),
        fake: fake.clone(),
    };
    let shared = Rc::new(ending.clone());
    let reports = LeftoverProcessReports::new(
        bench.timers.clone(),
        bench.clone(),
        fake.clone(),
        REPORT_QUIET,
        REPORT_MAX_WAIT,
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let cleanup = TaskCleanup {
        repos: fake.repos(),
        settings: shared.clone(),
        agents: Rc::new(FakeAgents(fake.clone())),
        accounts: fake.clone(),
        disk: session_disk(disk, platform),
        stop_scripts: shared.clone(),
        previews: None,
        sessions: fake.clone(),
        design_agents: shared.clone(),
        drafts: shared.clone(),
        windows: TaskWindows {
            pop_outs: fake.clone(),
            browsers: fake.clone(),
            reports: fake.clone(),
        },
        main_window: fake.clone(),
        leftovers: reports,
        worktrees: shared.clone(),
        folders: shared.clone(),
        locks: shared.clone(),
        churn: shared.clone(),
        timers: bench.timers.clone(),
        background: Rc::new(DiskWork::new(bench, &Rc::new(runtime))),
        platform,
        reports: fake.clone(),
        app: fake.clone(),
        retries: Rc::new(DoneRemovalRetries::default()),
    };
    let repos = fake.repos();
    let task = repos.of(Some("p")).ok();
    App {
        rows: fake.repos().rows("p"),
        task: task.and_then(|repos| repos.tasks().get_by_id(TASK).unwrap()),
        deletion: TaskDeletion {
            cleanup: cleanup.clone(),
            artifacts: shared.clone(),
            asked: shared.clone(),
            workflows: shared,
            global: Rc::new(global_in_memory(&**bench).unwrap()),
            dev_ports: Arc::default(),
            home_links: Arc::default(),
        },
        ending,
        cleanup,
    }
}

/// The bench's work, which may ask the disk. That runs on a thread of its own, and here is only one: what is put
/// behind a question ends after it.
pub(super) struct DiskWork {
    bench: Rc<Bench>,
    runtime: Rc<Runtime>,
}

impl DiskWork {
    pub(super) fn new(bench: &Rc<Bench>, runtime: &Rc<Runtime>) -> Self {
        Self {
            bench: bench.clone(),
            runtime: runtime.clone(),
        }
    }
}

impl Background for DiskWork {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.bench.spawn(asks_disk(&self.runtime, work));
    }
}

pub(super) fn asks_disk<Done: 'static>(
    runtime: &Rc<Runtime>,
    mut work: LocalBoxFuture<'static, Done>,
) -> LocalBoxFuture<'static, Done> {
    let runtime = runtime.clone();
    Box::pin(poll_fn(move |context| {
        let _entered = runtime.enter();
        // The disk begins when the poll is over. A read that is done within it would let its work overtake the one before.
        let (over, is_over) = mpsc::channel::<()>();
        runtime.spawn_blocking(move || is_over.recv());
        let polled = work.poll_unpin(context);
        drop(over);
        if polled.is_pending() {
            let (asked, answered) = mpsc::channel();
            runtime.spawn_blocking(move || asked.send(()).unwrap());
            answered.recv().unwrap();
        }
        polled
    }))
}

fn session_disk(files: Arc<FakeDisk>, platform: Platform) -> SessionDisk {
    SessionDisk { files, platform }
}

fn in_order(verdict: &ReapVerdict) -> Value {
    let left = verdict.tasks_left_running_in_worktree.iter();
    let mut left: Vec<&String> = left.collect();
    left.sort();
    json!(left)
}

impl App {
    fn task_with(&self, changes: Map<String, Value>) -> Task {
        with_changes(self.task.as_ref().unwrap(), changes)
    }

    fn removed(&self, knows_clis: bool) -> RemovedWorktrees {
        let fake = self.ending.fake.clone();
        RemovedWorktrees {
            agents: self.cleanup.agents.clone(),
            distros: Rc::new(self.ending.clone()),
            platform: self.cleanup.platform,
            cli_paths_of: knows_clis.then(|| {
                Rc::new(move |project_path: &str| fake.tell("cli-paths-of", json!([project_path])))
                    as crate::cleanup::task_cleanup::removed_worktrees::ProjectCliPaths
            }),
        }
    }

    fn reap(&self, values: &Values<'_>) -> Answer {
        let project_path: Option<String> = values.get(0);
        let tasks = values.get::<Vec<Ended>>(1).into_iter();
        let tasks: Vec<TerminalStopTask> = tasks
            .map(|task| TerminalStopTask {
                id: task.id,
                worktree_path: task.worktree_path,
                title: task.title,
            })
            .collect();
        let given: Options = values.get(2);
        let bench = self.ending.fake.bench.clone();
        let hold = bench.clone();
        let options = ReapOptions {
            signal: given.signal(),
            skip_stop_script: given.skip_stop_script,
            on_incomplete: given
                .heard
                .then(|| Rc::new(move || bench.log(json!(["incomplete"]))) as Rc<dyn Fn()>),
            report_hold: given.hold.then(|| Rc::new(FakeHold(hold)) as _),
            wsl_distros: given.wsl_distros,
            ..ReapOptions::of(reaper_of(given.caller.as_deref().unwrap()))
        };
        let cleanup = self.cleanup.clone();
        Answer::later(async move {
            let verdict = cleanup
                .reap_task_leftovers(project_path.as_deref(), &tasks, options)
                .await;
            Ok(in_order(&verdict))
        })
    }

    fn look(&self) -> Value {
        let tasks = "SELECT id, session_id, worktree_path, worktree_folder, branch_name, resolved_base_branch, \
                     head_sha, worktree_skip_reason FROM tasks ORDER BY id";
        let queries = [
            tasks,
            "SELECT id FROM sessions ORDER BY id",
            "SELECT id FROM task_attachments",
        ];
        queries
            .map(|query| self.ending.fake.rows("p", query))
            .into()
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let fake = &app.ending.fake;
    let cleanup = app.cleanup.clone();
    let optional = |index: usize| values.get::<Option<String>>(index);
    let options = |index: usize| values.get::<Option<Options>>(index).unwrap_or_default();
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "sql" => fake.execute("p", &values.text(0)),
        "close" => fake.close("p"),
        "look" => return Answer::Now(Ok(app.look())),
        "reap" => return app.reap(values),
        "late" => {
            let on_late = fake.reaped.borrow().as_ref().unwrap().on_late.clone();
            on_late(&values.get::<Vec<LeftoverEntry>>(0));
        }
        "not-finished" => {
            let reaped = fake.reaped.borrow();
            let on_incomplete = reaped.as_ref().unwrap().on_incomplete.clone();
            drop(reaped);
            on_incomplete();
        }
        "session" | "resources" => {
            let (task, rows) = (app.task_with(values.get(0)), app.rows.clone());
            let (id, path) = (optional(1), optional(2));
            let options = options(3).of_cleanup();
            let ends_only_session = method == "session";
            return Answer::later(async move {
                let project = ProjectOfTask {
                    id: id.as_deref(),
                    path: path.as_deref(),
                };
                if ends_only_session {
                    let ending = cleanup.cleanup_task_session(&task, &rows, project, &options);
                    return Ok(in_order(&ending.await?));
                }
                let ending = cleanup.cleanup_task_resources(&task, &rows, project, &options);
                ending.await.map(|()| Value::Null)
            });
        }
        "worktree" => {
            let (task, rows, path) = (app.task_with(values.get(0)), app.rows.clone(), optional(1));
            let given = options(2);
            let deletion = WorktreeDeletion {
                caller: given.caller.as_deref().map(caller_of),
                reap_left_running: given.reap_left_running,
                stayed_for_ms: given.stayed_for_ms,
            };
            return Answer::later(async move {
                let deleting =
                    cleanup.delete_task_worktree(&task, &rows, path.as_deref(), deletion);
                Ok(json!(deleting.await?))
            });
        }
        "retry" => {
            let (path, task_id, given) = (optional(0), values.text(1), options(2));
            let retry = DoneRetry {
                caller: caller_of(given.caller.as_deref().unwrap()),
                reap_left_running: given.reap_left_running,
                stayed_for_ms: given.stayed_for_ms,
            };
            return Answer::later(async move {
                let retrying =
                    cleanup.retry_done_worktree_removal(path.as_deref(), &task_id, retry);
                Ok(json!(retrying.await))
            });
        }
        "schedule" => {
            let steps = values.get::<Option<Vec<u64>>>(2).map(|steps| {
                let steps = steps.into_iter().map(std::time::Duration::from_millis);
                steps.collect::<Vec<_>>()
            });
            let steps = steps.as_deref().unwrap_or(&DONE_REMOVAL_RETRY_SCHEDULE);
            let (path, task_id) = (optional(0), values.text(1));
            cleanup.schedule_done_worktree_removal_retry(
                path.as_deref(),
                &task_id,
                steps,
                values.get(3),
            );
        }
        "sweep-enabled" => {
            let is_enabled = cleanup
                .leftover_sweep(&values.text(0))
                .is_stopping_enabled();
            return Answer::Now(Ok(json!(is_enabled)));
        }
        "sweep-distros" => {
            let distros = cleanup
                .leftover_sweep(&values.text(0))
                .wsl_distros_of(&values.get::<Vec<String>>(1));
            return Answer::Now(Ok(json!(distros.unwrap())));
        }
        "sweep-report" => {
            let entries: Vec<LeftoverEntry> = values.get(1);
            cleanup
                .leftover_sweep(&values.text(0))
                .report(&entries, &values.get(2));
        }
        "sweep-keep" => {
            let entries: Vec<LeftoverEntry> = values.get(1);
            cleanup.leftover_sweep(&values.text(0)).keep(&entries);
        }
        "removed" => {
            let (removed, path) = (app.removed(values.get(1)), values.text(0));
            return Answer::later(async move {
                removed.notify_removed(&path).await;
                Ok(Value::Null)
            });
        }
        "sweep-trust" => {
            let removed = app.removed(false);
            return Answer::later(
                async move { Ok(json!(removed.sweep_removed_folder_trust().await)) },
            );
        }
        "delete" => {
            let (id, path, task_id) = (optional(0), optional(1), values.text(2));
            let answer: Option<bool> = values.get(3);
            let (deletion, bench) = (app.deletion.clone(), fake.bench.clone());
            return Answer::later(async move {
                let only_if = |task: &Task| {
                    bench.log(json!(["only-if", task.id]));
                    answer.unwrap()
                };
                let deleting = deletion.delete_task_with_cleanup(
                    id.as_deref(),
                    path.as_deref(),
                    &task_id,
                    answer.is_some().then_some(&only_if as _),
                );
                Ok(json!(deleting.await?))
            });
        }
        "drain" => {
            let task_ids: Vec<String> = values.get(0);
            let task_ids: Vec<&str> = task_ids.iter().map(String::as_str).collect();
            drain_auto_name_asked_ids(&app.ending, &task_ids);
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

/// What a step of the end could not do is said in the log, with the task or the record it was for, as
/// `task-cleanup.ts` says it.
#[test]
fn says_which_task_a_step_of_the_end_failed_for() {
    let log = Log::listen();
    for fixture in [
        "cleanup-reaps",
        "cleanup-background-stops",
        "cleanup-resources",
        "cleanup-worktrees",
        "cleanup-retries",
    ] {
        replay(
            fixture,
            |bench, world| app(bench, world, Platform::Linux),
            call,
        );
    }
    for said in [
        &["WARN", "Leftover reap failed for 1 task(s) (non-fatal):"][..],
        &[
            "WARN",
            "could not stop a background session for record record-1 before the reap",
        ],
        &[
            "WARN",
            "background session stops passed 20000 ms; the reap goes ahead (2 still stopping, 1 not started)",
        ],
        &[
            "WARN",
            "Could not ask the host whose the worktree of task task-123 is:",
            "The host does not answer",
        ],
        &[
            "WARN",
            "Failed to remove annotation draft for task task-123:",
            "The draft is held",
        ],
        &[
            "ERROR",
            "Failed to clean up worktree for task task-123:",
            "The folder is held",
        ],
        &[
            "ERROR",
            "Failed to delete worktree for task task-123:",
            "It is held",
        ],
        &[
            "WARN",
            "Worktree removal retry (done_retry_recheck) failed for task-123 (non-fatal):",
            "The rows are kept",
        ],
        &[
            "INFO",
            "Deleted worktree for task task-123 on retry 2 after the Done move",
        ],
    ] {
        log.assert_says(said, &[]);
    }
}

/// The card keeps what names its worktree when that cannot be written off it, and the caller hears of it.
#[test]
fn a_card_that_cannot_be_changed_after_its_worktree_is_gone_fails_the_cleanup() {
    let columns =
        "id, title, swimlane_id, position, created_at, updated_at, display_id, worktree_path";
    let column = "00000000-0000-4000-8000-000000000007";
    let home = "/app/.kangentic/worktrees/12";
    let row = format!(
        "INSERT INTO tasks ({columns}) VALUES ('{TASK}', 'Fix it', '{column}', 0, 't', 't', 12, '{home}')"
    );
    let keep = "CREATE TRIGGER keep BEFORE UPDATE ON tasks \
                WHEN OLD.worktree_path IS NOT NULL AND NEW.worktree_path IS NULL \
                BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END";
    let world = json!({
        "open": { "id": "p", "path": "/app" },
        "projects": [{ "id": "p", "path": "/app" }],
        "sql": { "p": [row, keep] },
    });
    let world = serde_json::from_value(world).unwrap();
    let app = app(&Bench::new(), world, Platform::Linux);
    let task = app.task.clone().unwrap();
    let project = ProjectOfTask {
        id: Some("p"),
        path: Some("/app"),
    };
    let options = CleanupOptions::default();
    let cleaning = app
        .cleanup
        .cleanup_task_resources(&task, &app.rows, project, &options);
    let failed = cleaning.now_or_never().unwrap().unwrap_err();
    assert_eq!(failed.to_string(), "The rows are kept");
    let left = app.ending.fake.rows("p", "SELECT worktree_path FROM tasks");
    assert_eq!(left, json!([{ "worktree_path": home }]));
}

/// A failure that is not the database's is handed on to the workflow as the app's own, and the card stays.
#[test]
fn a_workflow_hears_why_the_app_could_not_delete_a_task() {
    let columns = "id, title, swimlane_id, position, created_at, updated_at, display_id";
    let column = "00000000-0000-4000-8000-000000000007";
    let row = format!(
        "INSERT INTO tasks ({columns}) VALUES ('{TASK}', 'Fix it', '{column}', 0, 't', 't', 12)"
    );
    let world = json!({
        "open": { "id": "p", "path": "/app" },
        "projects": [{ "id": "p", "path": "/app" }],
        "sql": { "p": [row] },
        "answers": { "end-design-agent": { "$throws": "It will not end" } },
    });
    let world = serde_json::from_value(world).unwrap();
    let app = app(&Bench::new(), world, Platform::Linux);
    let deleting = TaskRemovals::delete(&app.deletion, "p", Some("/app"), TASK, &|_| true);
    let failed = deleting.now_or_never().unwrap().unwrap_err();
    assert!(matches!(failed, WorkflowError::App(_)), "{failed:?}");
    assert_eq!(failed.to_string(), "It will not end");
    let left = app.ending.fake.rows("p", "SELECT title FROM tasks");
    assert_eq!(left, json!([{ "title": "Fix it" }]));
}

/// Writes down which worktrees it was asked to stop the previews of.
struct Previews(Rc<Bench>);

impl WorktreePreviews for Previews {
    fn stop<'a>(&'a self, worktree_paths: &'a [String]) -> LocalBoxFuture<'a, ()> {
        self.0.log(json!(["stop-previews", worktree_paths]));
        Box::pin(std::future::ready(()))
    }
}

/// `reapTaskLeftovers`: a preview in a task's worktree is asked to stop before the reap, unless the user turned
/// stopping off. A task without a worktree has none.
#[test]
fn the_previews_in_the_worktrees_of_ended_tasks_are_stopped_first() {
    let home = "/app/.kangentic/worktrees/12";
    for stopping in [true, false] {
        let world = json!({ "answers": { "stopping": stopping } });
        let world = serde_json::from_value(world).unwrap();
        let bench = Bench::new();
        let mut app = app(&bench, world, Platform::Linux);
        app.cleanup.previews = Some(Rc::new(Previews(bench.clone())));
        let tasks = [Some(home), None, Some("")].map(|worktree_path| TerminalStopTask {
            id: TASK.to_owned(),
            worktree_path: worktree_path.map(str::to_owned),
            title: None,
        });
        let options = ReapOptions::of(ReapCaller::DoneMove);
        let reaping = app
            .cleanup
            .reap_task_leftovers(Some("/app"), &tasks, options);
        reaping.now_or_never().unwrap();
        let events = bench.events();
        let previews = events.iter().position(|event| event[0] == "stop-previews");
        let reap = events.iter().position(|event| event[0] == "reap").unwrap();
        if stopping {
            let previews = previews.unwrap();
            assert_eq!(events[previews], json!(["stop-previews", [home]]));
            assert!(previews < reap, "{events:?}");
        } else {
            assert_eq!(previews, None, "{events:?}");
        }
    }
}

/// A workflow takes its tasks along when it is deleted, but none that an agent began on meanwhile. The answers are
/// those of the recording `task-deletions`.
#[test]
fn a_workflow_deletes_a_task_only_while_it_may_go() {
    let columns = "id, title, swimlane_id, position, created_at, updated_at, display_id";
    let column = "00000000-0000-4000-8000-000000000007";
    let row = format!(
        "INSERT INTO tasks ({columns}) VALUES ('{TASK}', 'Fix it', '{column}', 0, 't', 't', 12)"
    );
    let world = json!({
        "open": { "id": "p", "path": "/app" },
        "projects": [{ "id": "p", "path": "/app" }, { "id": "nowhere", "path": "/nowhere" }],
        "sql": { "p": [row] },
    });
    let world = serde_json::from_value(world).unwrap();
    let app = app(&Bench::new(), world, Platform::Linux);
    let delete = |project: &str, may_go: bool| {
        let only_if = |task: &Task| task.id == TASK && may_go;
        let deleting = TaskRemovals::delete(&app.deletion, project, None, TASK, &only_if);
        deleting.now_or_never().unwrap()
    };
    assert!(!delete("p", false).unwrap());
    let left = app.ending.fake.rows("p", "SELECT title FROM tasks");
    assert_eq!(left, json!([{ "title": "Fix it" }]));
    let failed = delete("nowhere", true).unwrap_err();
    assert!(matches!(failed, WorkflowError::Repository(_)), "{failed:?}");
    assert_eq!(failed.to_string(), "no such table: tasks");
}

/// Without accounts there is only the app's own login, and the agent's answer is the answer.
#[test]
fn a_background_session_is_stopped_on_the_apps_own_login() {
    let world = json!({ "answers": { "agents": { "$by": {
        "keeps": { "stops": true }, "ends": { "stops": false },
    } } } });
    let world: GitWorld = serde_json::from_value(world).unwrap();
    let agents = FakeAgents(world.into_app(&Bench::new()).0);
    let stops = AccountStops(Arc::default());
    let is_stopped = |agent: &str, conversation: &str| {
        let agent = agents.get(agent).unwrap();
        let stopping = stops.stop(&*agent, conversation, "/bin/agent", None);
        let stopped = stopping.now_or_never().unwrap();
        stopped.unwrap()
    };
    assert!(is_stopped("keeps", "held"));
    assert!(!is_stopped("keeps", "gone"));
    assert!(!is_stopped("ends", "held"));
}

#[test]
fn replays_the_end_of_a_task() {
    let fixtures = [
        "cleanup-reaps",
        "cleanup-background-stops",
        "cleanup-sessions",
        "cleanup-resources",
        "cleanup-worktrees",
        "cleanup-retries",
        "newer/cleanup-retries-on-boards",
        "cleanup-removed",
        "task-deletions",
    ];
    for fixture in fixtures {
        replay(
            fixture,
            |bench, world| app(bench, world, Platform::Linux),
            call,
        );
    }
    replay(
        "cleanup-windows",
        |bench, world| app(bench, world, Platform::Windows),
        call,
    );
}
