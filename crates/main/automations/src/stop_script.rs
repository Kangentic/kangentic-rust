//! A project's Stop script: `src/main/stop-script/`. It ends what a task left running, when its agent was paused
//! for being idle and before the task's processes are ended for good.

mod computer;
mod held_off;
pub(crate) mod parked;
pub(crate) mod run;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use futures_util::StreamExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_db_repositories::{SessionRepository, TaskRepository};
use kangentic_pty_output::process_tag::reap::TaskProbe;
use kangentic_shared_types::{
    SessionRecordStatus, StopScriptFailedEvent, StopScriptFailure, SuspendedBy,
};
use kangentic_workflows::agent_app::{Background, Settings};
use kangentic_workflows::app::{Databases, Projects};

pub use self::computer::{StopScriptComputer, TaskProbes};
use self::held_off::HeldOffStops;
use self::parked::{
    ParkedStopDeps, ParkedStopResult, ParkedStopTarget, ParkedTaskFacts, stop_parked_task,
};
use self::run::{RunStopScript, StopScriptOutcome, StopScriptRuns};
use crate::abort::AbortSignal;
use crate::app::{AppState, Failure};
use crate::held_messages::{HeldMessages, HoldOutcome, HoldTaskMessage};
use crate::run_outcome::FailureWindow;
use crate::started::{Started, sleep};
use crate::turn_end::short;

const STOP_SCRIPT_PAUSE_TIMEOUT_MS: f64 = 120_000.0;
const STOP_SCRIPT_TERMINAL_TIMEOUT_MS: f64 = 30_000.0;
const TERMINAL_STOP_CONCURRENCY: usize = 2;
const FAILURE_TOAST_COOLDOWN_MS: f64 = 60_000.0;

/// A line of the project's shell to run: the target and the options of `spawnWithAbort`.
#[derive(Debug, Clone)]
pub struct ScriptRun {
    pub command: String,
    pub folder: String,
    /// What its errors call it.
    pub label: &'static str,
    pub timeout_ms: f64,
    /// Its whole environment.
    pub env: Environment,
    pub signal: AbortSignal,
}

/// A task to look for: its id and its worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbedTask {
    pub id: String,
    pub worktree_path: Option<String>,
}

/// What the Stop script asks of the rest of the app.
pub trait StopScriptHost {
    /// `boardConfigManager.getStopScriptForPath`
    fn stop_script(&self, project_path: &str) -> Option<String>;

    /// `spawnWithAbort`, with `signalKillAssertsTimeout: false`. The text of its error is read.
    fn run_script(&self, run: ScriptRun) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// Whether `fs.access` finds it.
    fn folder_exists(&self, folder: &str) -> LocalBoxFuture<'static, bool>;

    /// `sessionManager.probeTaskProcesses`: what each task left running. `None` when the host cannot say.
    fn probe(
        &self,
        project_path: &str,
        tasks: Vec<ProbedTask>,
        connections: bool,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<TaskProbe>>, Failure>>;

    /// `destroyLanesForTask` and `closeDesignBrowser`: closes the task's pages that nobody sees, and counts them.
    fn close_offscreen_pages(&self, task_id: &str) -> usize;
}

/// A task whose processes are about to be ended for good.
#[derive(Debug, Clone)]
pub struct TerminalStopTask {
    pub id: String,
    pub worktree_path: Option<String>,
    pub title: Option<String>,
}

/// The parts of the app that the Stop script needs.
#[derive(Clone)]
pub struct StopScriptParts {
    pub host: Rc<dyn StopScriptHost>,
    pub state: Rc<dyn AppState>,
    pub databases: Rc<dyn Databases>,
    pub settings: Rc<dyn Settings>,
    pub projects: Rc<dyn Projects>,
    pub window: Rc<dyn FailureWindow>,
    pub held: Rc<HeldMessages>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
}

/// The Stop scripts of every project.
pub struct StopScripts {
    parts: StopScriptParts,
    pub(crate) runs: Rc<StopScriptRuns>,
    held_off: Rc<HeldOffStops>,
    /// Tasks that are being stopped now.
    attempts: RefCell<HashSet<String>>,
    /// When a failure of each project was last shown.
    last_toasts: RefCell<HashMap<String, f64>>,
}

impl StopScripts {
    #[must_use]
    pub fn new(parts: StopScriptParts) -> Rc<Self> {
        let (host, timers) = (parts.host.clone(), parts.timers.clone());
        Rc::new(Self {
            runs: StopScriptRuns::new(host, timers, parts.background.clone()),
            parts,
            held_off: Rc::default(),
            attempts: RefCell::default(),
            last_toasts: RefCell::default(),
        })
    }

    /// `startParkedStop`: after a pause for being idle.
    pub fn start_parked(self: &Rc<Self>, project_id: &str, task_id: &str) {
        let project = match self.parts.projects.get(project_id) {
            Ok(project) => project,
            Err(error) => {
                let task = short(task_id);
                tracing::warn!(
                    "[STOP-SCRIPT] could not start the parked stop for task {task} (non-fatal): {error}"
                );
                return;
            }
        };
        if let Some(project) = project.filter(|project| !project.path.is_empty()) {
            let target = ParkedStopTarget {
                project_id: project_id.to_owned(),
                project_path: project.path,
                task_id: task_id.to_owned(),
            };
            let attempt = self.clone().attempt(target);
            drop(Started::new(&*self.parts.background, attempt));
        }
    }

    /// `tickHeldOffStops`: the clock of the stops that something connected holds off.
    pub fn tick_held_off(self: &Rc<Self>) {
        let scripts = self.clone();
        self.held_off
            .on_tick(&*self.parts.background, move |target| {
                Box::pin(scripts.clone().attempt(target))
            });
    }

    /// `attemptStop`
    async fn attempt(self: Rc<Self>, target: ParkedStopTarget) -> ParkedStopResult {
        if !self.attempts.borrow_mut().insert(target.task_id.clone()) {
            return ParkedStopResult::AlreadyRunning;
        }
        let result = stop_parked_task(&*self, &target).await;
        self.attempts.borrow_mut().remove(&target.task_id);
        match result {
            Ok(result) => {
                if result == ParkedStopResult::HeldOff {
                    self.held_off.add(target);
                }
                result
            }
            Err(error) => {
                let task = short(&target.task_id);
                tracing::warn!(
                    "[STOP-SCRIPT] parked stop failed for task {task} (non-fatal): {error}"
                );
                ParkedStopResult::Unknown
            }
        }
    }

    /// `stopBeforeReap`: runs the script once in each folder where one of the tasks left something running.
    pub async fn stop_before_reap(
        self: &Rc<Self>,
        project_path: Option<&str>,
        tasks: &[TerminalStopTask],
        signal: Option<&AbortSignal>,
    ) {
        let Some(project_path) = project_path.filter(|path| !path.is_empty() && !tasks.is_empty())
        else {
            return;
        };
        if let Err(error) = self.stop_each_folder(project_path, tasks, signal).await {
            tracing::warn!(
                "[STOP-SCRIPT] could not run the Stop script before the reap (non-fatal): {error}"
            );
        }
    }

    async fn stop_each_folder(
        self: &Rc<Self>,
        project_path: &str,
        tasks: &[TerminalStopTask],
        signal: Option<&AbortSignal>,
    ) -> Result<(), Failure> {
        let script = self
            .script_of(project_path)
            .filter(|script| !script.is_empty());
        let Some(script) =
            script.filter(|_| !self.is_shutting_down() && self.is_stopping_enabled())
        else {
            return Ok(());
        };
        let probed = tasks.iter().map(|task| ProbedTask {
            id: task.id.clone(),
            worktree_path: task.worktree_path.clone(),
        });
        let probe = self.parts.host.probe(project_path, probed.collect(), false);
        let Some(entries) = probe.await? else {
            return Ok(());
        };
        let running = entries.iter().filter(|entry| !entry.processes.is_empty());
        let running: HashSet<&str> = running.map(|entry| entry.task_id.as_str()).collect();
        let mut task_by_folder = IndexMap::new();
        for task in tasks
            .iter()
            .filter(|task| running.contains(task.id.as_str()))
        {
            let folder = self
                .runs
                .folder(task.worktree_path.as_deref(), project_path)
                .await;
            task_by_folder.entry(folder).or_insert(task);
        }
        if task_by_folder.is_empty() {
            return Ok(());
        }
        let projects = self.parts.projects.list()?;
        let project = projects
            .into_iter()
            .find(|project| project.path == project_path);
        let project_id = project.map(|project| project.id);
        let deadline = self.parts.timers.now_ms() + STOP_SCRIPT_TERMINAL_TIMEOUT_MS;
        let stops = task_by_folder.into_iter().map(|(folder, task)| {
            let (script, project_id) = (script.clone(), project_id.as_deref());
            async move {
                let timeout_ms = deadline - self.parts.timers.now_ms();
                if timeout_ms <= 0.0 || signal.is_some_and(AbortSignal::is_aborted) {
                    return;
                }
                let run = RunStopScript {
                    task_id: task.id.clone(),
                    script,
                    folder,
                    timeout_ms,
                    signal: signal.cloned(),
                };
                let outcome = self.runs.run(run).await;
                if let (StopScriptOutcome::Failed(failure), Some(project_id)) =
                    (outcome, project_id)
                {
                    let title = task.title.as_deref().unwrap_or_else(|| short(&task.id));
                    self.show_failure(project_id, &task.id, title, failure);
                }
            }
        });
        let stops = futures_util::stream::iter(stops).buffer_unordered(TERMINAL_STOP_CONCURRENCY);
        stops.collect::<()>().await;
        Ok(())
    }

    /// `reportStopScriptFailure`: tells the window, once a minute for each project.
    fn show_failure(
        &self,
        project_id: &str,
        task_id: &str,
        title: &str,
        failure: StopScriptFailure,
    ) {
        if self.parts.window.is_destroyed() {
            return;
        }
        let now = self.parts.timers.now_ms();
        let last_toast = self.last_toasts.borrow().get(project_id).copied();
        if last_toast.is_some_and(|last_toast| now - last_toast < FAILURE_TOAST_COOLDOWN_MS) {
            return;
        }
        self.last_toasts
            .borrow_mut()
            .insert(project_id.to_owned(), now);
        self.parts
            .window
            .stop_script_failed(&StopScriptFailedEvent {
                project_id: project_id.to_owned(),
                task_id: task_id.to_owned(),
                task_title: title.to_owned(),
                failure,
            });
    }
}

/// `createParkedStopDeps`
impl ParkedStopDeps for StopScripts {
    fn script_of(&self, project_path: &str) -> Option<String> {
        self.parts.host.stop_script(project_path)
    }

    fn is_stopping_enabled(&self) -> bool {
        self.parts.settings.global().stop_leftover_processes
    }

    fn is_shutting_down(&self) -> bool {
        self.parts.state.is_shutting_down()
    }

    fn parked_task(&self, target: &ParkedStopTarget) -> Result<Option<ParkedTaskFacts>, Failure> {
        let held = &self.parts.held.parts;
        let sessions = &held.messages.parts.sessions;
        let Some(connection) = self.parts.databases.open(&target.project_id) else {
            return Ok(None);
        };
        if sessions.find_live_by_task(&target.task_id).is_some() {
            return Ok(None);
        }
        let record = SessionRepository::new(&connection, &*held.stamps)
            .get_latest_for_task(&target.task_id)?;
        let is_idle_pause = record.is_some_and(|record| {
            let paused_by = record.suspended_by;
            record.status == SessionRecordStatus::Suspended
                && paused_by.is_some_and(|paused_by| paused_by == SuspendedBy::Auto)
        });
        if !is_idle_pause {
            return Ok(None);
        }
        let task = TaskRepository::new(&connection, &*held.stamps).get_by_id(&target.task_id)?;
        let task = task.filter(|task| task.archived_at.is_none());
        Ok(task.map(|task| ParkedTaskFacts {
            title: task.title,
            worktree_path: task.worktree_path,
        }))
    }

    fn is_script_running(&self, task_id: &str) -> bool {
        self.runs.is_running(task_id)
    }

    fn probe<'a>(
        &'a self,
        target: &'a ParkedStopTarget,
        worktree_path: Option<&'a str>,
        connections: bool,
    ) -> LocalBoxFuture<'a, Result<Option<TaskProbe>, Failure>> {
        let task = ProbedTask {
            id: target.task_id.clone(),
            worktree_path: worktree_path.map(str::to_owned),
        };
        let probe = self
            .parts
            .host
            .probe(&target.project_path, vec![task], connections);
        Box::pin(async move {
            let entries = probe.await?;
            Ok(entries.map(|entries| {
                let mut entries = entries.into_iter();
                let own = entries.find(|entry| entry.task_id == target.task_id);
                own.unwrap_or_else(|| TaskProbe {
                    task_id: target.task_id.clone(),
                    processes: Vec::new(),
                    connected: false,
                })
            }))
        })
    }

    fn close_offscreen_pages(&self, task_id: &str) -> usize {
        self.parts.host.close_offscreen_pages(task_id)
    }

    fn folder_of<'a>(
        &'a self,
        target: &'a ParkedStopTarget,
        worktree_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, String> {
        Box::pin(self.runs.folder(worktree_path, &target.project_path))
    }

    fn run_script(
        &self,
        task_id: &str,
        script: String,
        folder: String,
    ) -> LocalBoxFuture<'static, StopScriptOutcome> {
        self.runs.run(RunStopScript {
            task_id: task_id.to_owned(),
            script,
            folder,
            timeout_ms: STOP_SCRIPT_PAUSE_TIMEOUT_MS,
            signal: None,
        })
    }

    fn hold_message(&self, target: &ParkedStopTarget, message: String) -> Result<(), Failure> {
        let input = HoldTaskMessage {
            project_id: target.project_id.clone(),
            task_id: target.task_id.clone(),
            message,
            ..HoldTaskMessage::default()
        };
        if let HoldOutcome::Refused { error } = self.parts.held.hold(&input, None)? {
            let task = short(&target.task_id);
            tracing::warn!("[STOP-SCRIPT] task {task}: no message held: {error}");
        }
        Ok(())
    }

    fn report_failure(
        &self,
        target: &ParkedStopTarget,
        task_title: &str,
        failure: StopScriptFailure,
    ) {
        self.show_failure(&target.project_id, &target.task_id, task_title, failure);
    }

    fn wait(&self, milliseconds: f64) -> LocalBoxFuture<'static, ()> {
        Box::pin(sleep(&self.parts.timers, milliseconds))
    }

    fn now(&self) -> String {
        self.parts.held.parts.stamps.now()
    }
}

impl fmt::Debug for StopScripts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StopScripts")
            .finish_non_exhaustive()
    }
}
