//! `run-stop-script.ts`: one run of the script for each task, and what became of it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::pin::pin;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{Either, LocalBoxFuture, Shared, select};
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::shared::child_env::child_process_env;
use kangentic_pty_output::process_tag::tag::TASK_PROCESS_TAG_ENV;
use kangentic_shared_domain::js;
use kangentic_shared_types::StopScriptFailure;
use kangentic_workflows::agent::agent_app::Background;

use super::{ScriptRun, StopScriptHost};
use crate::runner::abort::{AbortController, AbortSignal};
use crate::runner::started::{Started, timer_delay};
use crate::turn_end::short;

const LABEL: &str = "stop script";
const MAX_FAILURE_DETAIL_CHARS: usize = 300;

/// `StopScriptOutcome`
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StopScriptOutcome {
    Ok,
    Aborted,
    Failed(StopScriptFailure),
}

/// `RunStopScriptInput`
pub(crate) struct RunStopScript {
    pub task_id: String,
    pub script: String,
    pub folder: String,
    pub timeout_ms: f64,
    pub signal: Option<AbortSignal>,
}

#[derive(Clone)]
struct Run {
    outcome: Shared<Started<StopScriptOutcome>>,
    stop: AbortController,
}

/// The scripts that run now, by task.
pub(crate) struct StopScriptRuns {
    host: Rc<dyn StopScriptHost>,
    timers: Rc<Timers>,
    background: Rc<dyn Background>,
    runs: RefCell<HashMap<String, Run>>,
}

impl StopScriptRuns {
    pub(crate) fn new(
        host: Rc<dyn StopScriptHost>,
        timers: Rc<Timers>,
        background: Rc<dyn Background>,
    ) -> Rc<Self> {
        Rc::new(Self {
            host,
            timers,
            background,
            runs: RefCell::default(),
        })
    }

    /// `isStopScriptRunning`
    pub(crate) fn is_running(&self, task_id: &str) -> bool {
        self.runs.borrow().contains_key(task_id)
    }

    /// `stopScriptFolder`: the worktree while it is there, else the project's folder.
    pub(crate) async fn folder(&self, worktree_path: Option<&str>, project_path: &str) -> String {
        match worktree_path.filter(|path| !path.is_empty()) {
            Some(worktree) if self.host.folder_exists(worktree).await => worktree.to_owned(),
            _ => project_path.to_owned(),
        }
    }

    /// `runStopScript`. A second caller waits for the run there is, and ends it when its own time is up.
    pub(crate) fn run(
        self: &Rc<Self>,
        input: RunStopScript,
    ) -> LocalBoxFuture<'static, StopScriptOutcome> {
        let in_flight = self.runs.borrow().get(&input.task_id).cloned();
        if let Some(run) = in_flight {
            return Box::pin(join(
                self.timers.clone(),
                run,
                input.timeout_ms,
                input.signal,
            ));
        }
        let stop = AbortController::new();
        let signal = input.signal.as_ref().map_or_else(
            || stop.signal().clone(),
            |signal| AbortSignal::any(&[signal, stop.signal()]),
        );
        let is_over = Rc::new(Cell::new(false));
        let task_id = input.task_id.clone();
        let work = self.clone().run_script(input, signal, is_over.clone());
        let outcome = Started::new(&*self.background, work).shared();
        if !is_over.get() {
            let run = Run {
                outcome: outcome.clone(),
                stop,
            };
            self.runs.borrow_mut().insert(task_id, run);
        }
        Box::pin(outcome)
    }

    /// Says that it is over before it answers, so that the caller does not keep a run that ended at once.
    async fn run_script(
        self: Rc<Self>,
        input: RunStopScript,
        signal: AbortSignal,
        is_over: Rc<Cell<bool>>,
    ) -> StopScriptOutcome {
        let started_at = self.timers.now_ms();
        let run = ScriptRun {
            command: input.script,
            folder: input.folder,
            label: LABEL,
            timeout_ms: input.timeout_ms,
            env: child_process_env([(TASK_PROCESS_TAG_ENV, None)]),
            signal: signal.clone(),
        };
        let result = self.host.run_script(run).await;
        let (task, took) = (short(&input.task_id), self.timers.now_ms() - started_at);
        let outcome = result.map_or_else(
            |error| {
                classify_stop_script_error(
                    &error.to_string(),
                    input.timeout_ms,
                    signal.is_aborted(),
                )
            },
            |()| StopScriptOutcome::Ok,
        );
        match &outcome {
            StopScriptOutcome::Ok => {
                tracing::info!("[STOP-SCRIPT] task {task}: finished in {took} ms")
            }
            StopScriptOutcome::Aborted => {
                tracing::info!("[STOP-SCRIPT] task {task}: cancelled after {took} ms");
            }
            StopScriptOutcome::Failed(failure) => {
                tracing::warn!("[STOP-SCRIPT] task {task}: failed after {took} ms: {failure:?}");
            }
        }
        self.runs.borrow_mut().remove(&input.task_id);
        is_over.set(true);
        outcome
    }
}

/// `joinRun`
async fn join(
    timers: Rc<Timers>,
    run: Run,
    timeout_ms: f64,
    signal: Option<AbortSignal>,
) -> StopScriptOutcome {
    let time_is_up = AbortController::new();
    let timer = timers.after(timer_delay(timeout_ms), {
        let time_is_up = time_is_up.clone();
        move || time_is_up.abort()
    });
    let ended = signal.as_ref().map_or_else(
        || time_is_up.signal().clone(),
        |signal| AbortSignal::any(&[signal, time_is_up.signal()]),
    );
    let outcome = match select(pin!(ended.aborted()), run.outcome).await {
        Either::Left(_) => {
            run.stop.abort();
            StopScriptOutcome::Aborted
        }
        Either::Right((outcome, _)) => outcome,
    };
    timers.clear(timer);
    outcome
}

fn last_line_of(text: &str) -> String {
    let lines = text.split('\n').map(js::trim);
    let last = lines.rev().find(|line| !line.is_empty());
    crate::js::first_units(last.unwrap_or_default(), MAX_FAILURE_DETAIL_CHARS)
}

/// The code and the output of `stop script exited with code <code>: <output>`.
fn exit_of(message: &str) -> Option<(i64, &str)> {
    let said = message.strip_prefix("stop script exited with code ")?;
    let (code, output) = said.split_once(':')?;
    let digits = code.strip_prefix('-').unwrap_or(code);
    let is_code = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    Some((code.parse().ok().filter(|_| is_code)?, output))
}

/// `classifyStopScriptError`
pub(crate) fn classify_stop_script_error(
    message: &str,
    timeout_ms: f64,
    is_aborted: bool,
) -> StopScriptOutcome {
    if is_aborted {
        return StopScriptOutcome::Aborted;
    }
    StopScriptOutcome::Failed(if let Some((exit_code, output)) = exit_of(message) {
        StopScriptFailure::ExitCode {
            exit_code: exit_code.into(),
            detail: last_line_of(output),
        }
    } else if message.contains("timeout after") {
        StopScriptFailure::Timeout {
            timeout_ms: timeout_ms.into(),
        }
    } else {
        StopScriptFailure::Error {
            detail: crate::js::first_units(message, MAX_FAILURE_DETAIL_CHARS),
        }
    })
}
