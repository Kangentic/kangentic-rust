//! `parked-stop.ts`: stops what a task left running when its agent was paused for being idle.

use futures_util::future::LocalBoxFuture;
use kangentic_pty_output::process_tag::reap::{ProbedProcess, TaskProbe};
use kangentic_shared_types::StopScriptFailure;

use super::run::StopScriptOutcome;
use crate::app::Failure;
use crate::turn_end::short;

const LANE_CLOSE_SETTLE_MS: f64 = 1_000.0;
const STOP_SETTLE_MS: f64 = 1_000.0;
const MAX_NAMED_PROCESSES: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParkedStopTarget {
    pub project_id: String,
    pub project_path: String,
    pub task_id: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ParkedTaskFacts {
    pub title: String,
    pub worktree_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParkedStopResult {
    Skipped,
    NotPaused,
    AlreadyRunning,
    NothingRunning,
    Unknown,
    HeldOff,
    Stopped,
    NoEffect,
    Failed,
}

/// `ParkedStopDeps`: what the decision asks.
pub(crate) trait ParkedStopDeps {
    fn script_of(&self, project_path: &str) -> Option<String>;

    fn is_stopping_enabled(&self) -> bool;

    fn is_shutting_down(&self) -> bool;

    /// `None` for a task that is not paused for being idle.
    fn parked_task(&self, target: &ParkedStopTarget) -> Result<Option<ParkedTaskFacts>, Failure>;

    fn is_script_running(&self, task_id: &str) -> bool;

    fn probe<'a>(
        &'a self,
        target: &'a ParkedStopTarget,
        worktree_path: Option<&'a str>,
        connections: bool,
    ) -> LocalBoxFuture<'a, Result<Option<TaskProbe>, Failure>>;

    /// How many it closed.
    fn close_offscreen_pages(&self, task_id: &str) -> usize;

    fn folder_of<'a>(
        &'a self,
        target: &'a ParkedStopTarget,
        worktree_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, String>;

    fn run_script(
        &self,
        task_id: &str,
        script: String,
        folder: String,
    ) -> LocalBoxFuture<'static, StopScriptOutcome>;

    fn hold_message(&self, target: &ParkedStopTarget, message: String) -> Result<(), Failure>;

    fn report_failure(
        &self,
        target: &ParkedStopTarget,
        task_title: &str,
        failure: StopScriptFailure,
    );

    fn wait(&self, milliseconds: f64) -> LocalBoxFuture<'static, ()>;

    /// An ISO timestamp.
    fn now(&self) -> String;
}

/// `stoppedProcessesMessage`. `stopped_at` is an ISO timestamp.
pub(crate) fn stopped_processes_message(labels: &[&str], stopped_at: &str) -> String {
    let named = labels[..labels.len().min(MAX_NAMED_PROCESSES)].join(", ");
    let list = if labels.len() > MAX_NAMED_PROCESSES {
        format!("{named} and {} more", labels.len() - MAX_NAMED_PROCESSES)
    } else {
        named
    };
    let (date, time) = stopped_at.split_once('T').unwrap_or((stopped_at, ""));
    let time = time.get(..5).unwrap_or(time);
    format!(
        "On {date} at {time} UTC, the project's Stop script stopped what this task left running while its agent \
         was paused for being idle: {list}. Start them again if you need them."
    )
}

fn is_same_process(left: &ProbedProcess, right: &ProbedProcess) -> bool {
    left.pid == right.pid && left.start_key == right.start_key
}

/// `stopParkedTask`
pub(crate) async fn stop_parked_task(
    deps: &dyn ParkedStopDeps,
    target: &ParkedStopTarget,
) -> Result<ParkedStopResult, Failure> {
    let script = deps
        .script_of(&target.project_path)
        .filter(|script| !script.is_empty());
    let Some(script) = script.filter(|_| deps.is_stopping_enabled() && !deps.is_shutting_down())
    else {
        return Ok(ParkedStopResult::Skipped);
    };
    let Some(parked) = deps.parked_task(target)? else {
        return Ok(ParkedStopResult::NotPaused);
    };
    if deps.is_script_running(&target.task_id) {
        return Ok(ParkedStopResult::AlreadyRunning);
    }
    let worktree = parked.worktree_path.as_deref();
    let Some(mut found) = deps.probe(target, worktree, true).await? else {
        return Ok(ParkedStopResult::Unknown);
    };
    if found.processes.is_empty() {
        return Ok(ParkedStopResult::NothingRunning);
    }
    if found.connected && deps.close_offscreen_pages(&target.task_id) > 0 {
        deps.wait(LANE_CLOSE_SETTLE_MS).await;
        let Some(again) = deps.probe(target, worktree, true).await? else {
            return Ok(ParkedStopResult::Unknown);
        };
        if again.processes.is_empty() {
            return Ok(ParkedStopResult::NothingRunning);
        }
        found = again;
    }
    if found.connected {
        return Ok(ParkedStopResult::HeldOff);
    }
    let folder = deps.folder_of(target, worktree).await;
    if deps.parked_task(target)?.is_none() {
        return Ok(ParkedStopResult::NotPaused);
    }
    if deps.is_shutting_down() {
        return Ok(ParkedStopResult::Skipped);
    }
    let outcome = deps.run_script(&target.task_id, script, folder).await;
    let stopped_at = deps.now();
    match outcome {
        StopScriptOutcome::Ok => {}
        StopScriptOutcome::Aborted => return Ok(ParkedStopResult::Failed),
        StopScriptOutcome::Failed(failure) => {
            deps.report_failure(target, &parked.title, failure);
            return Ok(ParkedStopResult::Failed);
        }
    }
    deps.wait(STOP_SETTLE_MS).await;
    let task = short(&target.task_id);
    let Some(after) = deps.probe(target, worktree, false).await? else {
        tracing::warn!(
            "[STOP-SCRIPT] task {task}: the script exited clean and the host could not say what it stopped"
        );
        return Ok(ParkedStopResult::NoEffect);
    };
    let is_left = |probed: &ProbedProcess| {
        after
            .processes
            .iter()
            .any(|left| is_same_process(probed, left))
    };
    let ended = found.processes.iter().filter(|probed| !is_left(probed));
    let ended: Vec<&str> = ended.map(|probed| probed.label.as_str()).collect();
    if ended.is_empty() {
        tracing::warn!(
            "[STOP-SCRIPT] task {task}: the script exited clean and stopped nothing it could see"
        );
        return Ok(ParkedStopResult::NoEffect);
    }
    deps.hold_message(target, stopped_processes_message(&ended, &stopped_at))?;
    Ok(ParkedStopResult::Stopped)
}
