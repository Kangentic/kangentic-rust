//! What tasks leave running, and the processes the app looks at or ends.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, join_all};
use indexmap::IndexSet;
use kangentic_pty_host::protocol::{HostProcessInfo, ProcessIdentity};
use kangentic_pty_host::scheduling_gap::GapMark;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::KILL_GRACE_MS;
use kangentic_pty_output::process_tag::reap::{
    LeftoverEntry, ReapFailureCode, StopProcessRequest, StopProcessResult, TaggedReapRequest,
    TaggedReapResult, TaggedReapTask, TaskProbe, TaskProbeRequest, leftover_log_line,
};
use kangentic_pty_output::process_tag::tag::{
    WslShellSpec, is_valid_task_tag, parse_wsl_shell_spec,
};
use kangentic_pty_output::process_tag::wsl::{WslReapTask, wsl_reap_specs};
use kangentic_shared_types::LeftoverStopOutcome;
use tokio::sync::oneshot;

use super::launches::milliseconds;
use super::{SessionManager, caught, late_answer};
use crate::reports::logged;
use crate::reports::task_reap::{
    TaskReapCaller, TaskReapFailure, TaskReapFailureSettlement, TaskReapFailureToSettle,
    TaskReapReport, TaskReapReportHold, TaskReapStage,
};
use crate::turns::{Answer, begin, start_now};

const TASK_REAP_TIMEOUT: Duration = Duration::from_secs(30);
const TASK_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const PARKED_EXIT_WAIT_MS: f64 = KILL_GRACE_MS + 1_500.0;
const REPORTED_PROCESS_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
const WORKTREE_HOLDER_STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// A task whose leftovers are looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskOfReap {
    pub id: String,
    pub worktree_path: Option<String>,
}

type HearLeftovers = Rc<dyn Fn(Vec<LeftoverEntry>)>;

/// The options of `reapTaskProcesses`.
pub struct ReapOptions {
    /// Ends what is found. Otherwise it is only listed.
    pub stop: bool,
    /// Hears of what a clean-up found that was slower than the wait for it.
    pub on_late_entries: Option<HearLeftovers>,
    /// Called once when not everything could be looked at.
    pub on_incomplete: Option<Box<dyn FnOnce()>>,
    /// Distros that an agent of the tasks ran in.
    pub wsl_distros: Vec<String>,
    pub caller: TaskReapCaller,
    pub report_hold: Option<Rc<TaskReapReportHold>>,
}

/// `TaskReapReportRoute`: where a failure is told.
#[derive(Clone)]
struct ReportRoute {
    caller: TaskReapCaller,
    hold: Option<Rc<TaskReapReportHold>>,
}

/// `HostReapOutcome`
#[derive(Default)]
struct HostReap {
    killed_pids: Vec<u32>,
    entries: Vec<LeftoverEntry>,
    failed: bool,
}

fn joined(pids: &[u32]) -> String {
    let pids: Vec<String> = pids.iter().map(u32::to_string).collect();
    pids.join(", ")
}

/// The failure a clean-up tells of, if any.
fn reap_failure(
    result: &TaggedReapResult,
    mark: GapMark,
    may_retry: bool,
    route: &ReportRoute,
) -> Option<TaskReapFailureToSettle> {
    let reason = result
        .failure_reason
        .as_ref()
        .filter(|reason| !reason.is_empty())?;
    let code = result.failure_code.unwrap_or(ReapFailureCode::ReapError);
    Some(TaskReapFailureToSettle {
        report: TaskReapReport {
            stage: TaskReapStage::Reap,
            code: code.into(),
            caller: route.caller,
            load_error: (code == ReapFailureCode::ReaderLoad).then(|| reason.clone()),
            pass: result.failure_pass,
            cause: result.failure_cause,
            host_gap: None,
            retried: !may_retry,
        },
        hold: route.hold.clone(),
        host_gap_mark: mark,
        may_retry,
    })
}

fn log_reap_result(result: &TaggedReapResult) {
    if let Some(reason) = result
        .failure_reason
        .as_ref()
        .filter(|reason| !reason.is_empty())
    {
        tracing::warn!("[TASK-REAP] reap failed (non-fatal): {reason}");
    }
    if result.unreadable_count > 0 {
        tracing::info!(
            "[TASK-REAP] {} same-user process(es) had an unreadable environment and were not checked",
            result.unreadable_count
        );
    }
    for line in result.entries.iter().filter_map(leftover_log_line) {
        tracing::info!("[TASK-REAP] {line}");
    }
}

impl SessionManager {
    /// `listProcesses()`: every process of this computer, or none when the host did not answer.
    pub fn list_processes(&self) -> LocalBoxFuture<'static, Vec<HostProcessInfo>> {
        let rows = self.parts.host.transport().list_processes(None);
        Box::pin(async move { rows.await.unwrap_or_default() })
    }

    /// Settles the failure, and does not wait for it.
    fn settle_soon(&self, failure: TaskReapFailureToSettle) {
        let reaps = self.parts.reaps.clone();
        start_now(&self.parts.main, async move {
            reaps.settle(failure).await;
        });
    }

    /// The tasks with their folders. One with no folder of its own to look in is left out.
    fn reap_tasks(
        &self,
        project_path: Option<&str>,
        tasks: Vec<TaskOfReap>,
    ) -> impl Future<Output = Vec<TaggedReapTask>> + 'static {
        let folders = self.parts.task_folders.clone();
        let project_path = project_path.map(str::to_owned);
        let (home, platform) = (self.parts.home.clone(), self.parts.platform);
        self.parts.main.with_files(move |files| {
            let with_folders = tasks.into_iter().map(|task| {
                let worktree = task.worktree_path.filter(|path| !path.is_empty());
                let directories = folders.directories_of(
                    project_path.as_deref(),
                    worktree.as_deref(),
                    &home,
                    platform,
                );
                let real_path = worktree.map(|path| files.real_path(&path).unwrap_or(path));
                TaggedReapTask {
                    task_id: task.id,
                    directories,
                    worktree_path: real_path,
                }
            });
            with_folders
                .filter(|task| !task.directories.is_empty())
                .collect()
        })
    }

    /// `reapTaskProcesses(projectPath, tasks, options)`: finds what the tasks left running, and ends it.
    pub fn reap_task_processes(
        self: &Rc<Self>,
        project_path: Option<&str>,
        mut tasks: Vec<TaskOfReap>,
        options: ReapOptions,
    ) -> Answer<Vec<LeftoverEntry>> {
        tasks.retain(|task| is_valid_task_tag(&task.id));
        let (manager, project_path) = (self.clone(), project_path.map(str::to_owned));
        begin(&self.parts.main, async move {
            if tasks.is_empty() {
                return Vec::new();
            }
            manager
                .run_reap(project_path.as_deref(), tasks, options)
                .await
        })
    }

    async fn run_reap(
        self: &Rc<Self>,
        project_path: Option<&str>,
        tasks: Vec<TaskOfReap>,
        options: ReapOptions,
    ) -> Vec<LeftoverEntry> {
        let task_count = tasks.len();
        self.await_task_exits(tasks.iter().map(|task| task.id.clone()).collect())
            .await;
        let reap_tasks = self.reap_tasks(project_path, tasks).await;
        if reap_tasks.is_empty() {
            return Vec::new();
        }
        let route = ReportRoute {
            caller: options.caller,
            hold: options.report_hold,
        };
        let request = TaggedReapRequest {
            tasks: reap_tasks.clone(),
            main_pid: self.parts.main_pid,
            stop: options.stop,
        };
        let reap = self
            .request_host_reap(request, true, options.on_late_entries, route.clone())
            .await;
        let mut killed_pids = reap.killed_pids;
        let on_incomplete = Cell::new(options.on_incomplete);
        let note_incomplete = || {
            if let Some(on_incomplete) = on_incomplete.take() {
                on_incomplete();
            }
        };
        if reap.failed {
            note_incomplete();
        }
        if self.parts.platform.is_windows() && options.stop {
            let shell = self.shell().await;
            for spec in wsl_reap_specs(parse_wsl_shell_spec(&shell), &options.wsl_distros) {
                let killed = self
                    .reap_in_distro(spec, &reap_tasks, &note_incomplete, &route)
                    .await;
                killed_pids.extend(killed);
            }
        }
        if !killed_pids.is_empty() {
            tracing::info!(
                "[TASK-REAP] killed {} leftover process(es) for {task_count} task(s): {}",
                killed_pids.len(),
                joined(&killed_pids)
            );
        }
        reap.entries
    }

    /// Asks the host for a clean-up. One whose first look was too slow is tried once more.
    fn request_host_reap(
        self: &Rc<Self>,
        request: TaggedReapRequest,
        may_retry: bool,
        on_late_entries: Option<HearLeftovers>,
        route: ReportRoute,
    ) -> LocalBoxFuture<'static, HostReap> {
        let manager = self.clone();
        Box::pin(async move {
            let mark = manager.parts.host_gap.mark();
            let (send_late, late) = oneshot::channel();
            let reporter = manager.parts.reporter.clone();
            let on_late =
                Box::new(move |answer| drop(send_late.send(late_answer(&reporter, answer))));
            let asked = manager.parts.host.transport().reap_tagged_processes(
                request.clone(),
                TASK_REAP_TIMEOUT,
                Some(on_late),
            );
            let hears_late = {
                let (manager, request) = (manager.clone(), request.clone());
                let (on_late_entries, route) = (on_late_entries.clone(), route.clone());
                async move {
                    if let Ok(Some(result)) = late.await {
                        manager
                            .settle_late_reap(
                                request,
                                result,
                                mark,
                                may_retry,
                                on_late_entries,
                                route,
                            )
                            .await;
                    }
                }
            };
            manager.parts.main.spawn(hears_late);
            let result = match asked.await {
                Ok(result) => result,
                Err(error) => {
                    tracing::warn!(
                        "[TASK-REAP] host reap failed (non-fatal): {}",
                        logged(&caught(&error))
                    );
                    manager.settle_soon(TaskReapFailureToSettle {
                        report: TaskReapReport {
                            stage: TaskReapStage::Reap,
                            code: TaskReapFailure::from(&error),
                            caller: route.caller,
                            load_error: None,
                            pass: None,
                            cause: None,
                            host_gap: None,
                            retried: !may_retry,
                        },
                        hold: route.hold,
                        host_gap_mark: mark,
                        may_retry: false,
                    });
                    return HostReap {
                        failed: true,
                        ..HostReap::default()
                    };
                }
            };
            log_reap_result(&result);
            let failure = reap_failure(&result, mark, may_retry, &route);
            let mut outcome = HostReap {
                killed_pids: result.killed_pids,
                entries: result.entries,
                failed: failure.is_some(),
            };
            let Some(failure) = failure else {
                return outcome;
            };
            if !failure.may_ask_for_retry() {
                manager.settle_soon(failure);
                return outcome;
            }
            if manager.parts.reaps.settle(failure).await != TaskReapFailureSettlement::Retry {
                return outcome;
            }
            let retry = manager
                .retry_host_reap(request, on_late_entries, route)
                .await;
            outcome.killed_pids.extend(retry.killed_pids);
            HostReap {
                killed_pids: outcome.killed_pids,
                ..retry
            }
        })
    }

    fn retry_host_reap(
        self: &Rc<Self>,
        request: TaggedReapRequest,
        on_late_entries: Option<HearLeftovers>,
        route: ReportRoute,
    ) -> LocalBoxFuture<'static, HostReap> {
        tracing::info!(
            "[TASK-REAP] a reap tool ran out of time before anything was signalled: reaping once more"
        );
        self.request_host_reap(request, false, on_late_entries, route)
    }

    /// The host answered after nobody waited any more.
    async fn settle_late_reap(
        self: &Rc<Self>,
        request: TaggedReapRequest,
        result: TaggedReapResult,
        mark: GapMark,
        may_retry: bool,
        on_late_entries: Option<HearLeftovers>,
        route: ReportRoute,
    ) {
        log_reap_result(&result);
        let task_count = request.tasks.len();
        let note_finished = |killed_pids: &[u32], entries: Vec<LeftoverEntry>| {
            if !killed_pids.is_empty() {
                tracing::info!(
                    "[TASK-REAP] a reap that timed out finished later: killed {} leftover process(es) for {task_count} task(s): {}",
                    killed_pids.len(),
                    joined(killed_pids)
                );
            }
            if let Some(hear) = on_late_entries.as_ref().filter(|_| !entries.is_empty()) {
                hear(entries);
            }
        };
        note_finished(&result.killed_pids, result.entries.clone());
        let Some(failure) = reap_failure(&result, mark, may_retry, &route) else {
            return;
        };
        if self.parts.reaps.settle(failure).await != TaskReapFailureSettlement::Retry {
            return;
        }
        let mut tasks = request.tasks.clone();
        tasks.retain(|task| !self.has_live_or_starting_session(&task.task_id));
        if tasks.is_empty() {
            if let Some(mut failure) = reap_failure(&result, mark, may_retry, &route) {
                failure.may_retry = false;
                self.parts.reaps.settle(failure).await;
            }
            return;
        }
        let request = TaggedReapRequest { tasks, ..request };
        let retry = self
            .retry_host_reap(request, on_late_entries.clone(), route)
            .await;
        note_finished(&retry.killed_pids, retry.entries);
    }

    async fn reap_in_distro(
        self: &Rc<Self>,
        spec: WslShellSpec,
        tasks: &[TaggedReapTask],
        note_incomplete: &dyn Fn(),
        route: &ReportRoute,
    ) -> Vec<u32> {
        let left_out = Rc::new(RefCell::new(IndexSet::new()));
        let keep_task: Rc<dyn Fn(&str) -> bool> = {
            let (manager, left_out) = (self.clone(), left_out.clone());
            Rc::new(move |task_id| {
                let is_busy = manager.has_live_or_starting_session(task_id);
                if is_busy {
                    left_out.borrow_mut().insert(task_id.to_owned());
                }
                !is_busy
            })
        };
        let reapable = tasks.iter().filter(|task| keep_task(&task.task_id));
        let reapable: Vec<WslReapTask> = reapable
            .map(|task| WslReapTask {
                task_id: task.task_id.clone(),
                directories: task.directories.clone(),
            })
            .collect();
        let mut killed_pids = Vec::new();
        if !reapable.is_empty() {
            let reap = self.parts.distros.reap(spec, reapable, keep_task).await;
            killed_pids = reap.killed_pids;
            if let Some(error) = reap.failure {
                tracing::warn!("[TASK-REAP] WSL reap failed (non-fatal): Error: {error}");
                let report = TaskReapReport {
                    stage: TaskReapStage::Reap,
                    code: TaskReapFailure::WslError,
                    caller: route.caller,
                    load_error: None,
                    pass: None,
                    cause: None,
                    host_gap: None,
                    retried: false,
                };
                self.parts
                    .reaps
                    .report_or_hold(report, route.hold.as_deref());
                note_incomplete();
            }
        }
        let left_out = left_out.borrow().len();
        if left_out > 0 {
            tracing::info!(
                "[TASK-REAP] WSL reap left out {left_out} task(s) with a live or starting session"
            );
        }
        killed_pids
    }

    fn settle_stop(
        &self,
        code: TaskReapFailure,
        result: Option<&StopProcessResult>,
        mark: GapMark,
    ) {
        self.settle_soon(TaskReapFailureToSettle {
            report: TaskReapReport {
                stage: TaskReapStage::Stop,
                code,
                caller: TaskReapCaller::LeftoverList,
                load_error: None,
                pass: result.and_then(|result| result.failure_pass),
                cause: result.and_then(|result| result.failure_cause),
                host_gap: None,
                retried: false,
            },
            hold: None,
            host_gap_mark: mark,
            may_retry: false,
        });
    }

    /// `noteHostStopResult(result, hostGapMark)`
    fn note_stop_result(&self, result: &StopProcessResult, mark: GapMark) {
        if let Some(code) = result.failure_code {
            let reason = result.failure_reason.as_deref().unwrap_or("null");
            tracing::warn!("[TASK-REAP] stop failed (non-fatal): {reason}");
            self.settle_stop(code.into(), Some(result), mark);
        }
    }

    /// `stopReportedProcess(pid, startKey, onLateOutcome)`: the user's own Stop of one leftover.
    pub fn stop_reported_process(
        self: &Rc<Self>,
        pid: u32,
        start_key: &str,
        on_late_outcome: Option<Box<dyn FnOnce(LeftoverStopOutcome)>>,
    ) -> Answer<LeftoverStopOutcome> {
        let mark = self.parts.host_gap.mark();
        let request = StopProcessRequest {
            pid,
            start_key: start_key.to_owned(),
            started_at_ms: None,
            main_pid: self.parts.main_pid,
        };
        let (send_late, late) = oneshot::channel::<Option<StopProcessResult>>();
        let reporter = self.parts.reporter.clone();
        let on_late = Box::new(move |answer| drop(send_late.send(late_answer(&reporter, answer))));
        let transport = self.parts.host.transport();
        let asked = transport.stop_reported_process(request, TASK_REAP_TIMEOUT, Some(on_late));
        let waits = self.clone();
        self.parts.main.spawn(async move {
            if let Ok(Some(result)) = late.await {
                waits.note_stop_result(&result, mark);
                tracing::info!(
                    "[TASK-REAP] a stop that timed out finished later: {}",
                    result.outcome.as_str()
                );
                if let Some(on_late_outcome) = on_late_outcome {
                    on_late_outcome(result.outcome);
                }
            }
        });
        let manager = self.clone();
        begin(&self.parts.main, async move {
            match asked.await {
                Ok(result) => {
                    manager.note_stop_result(&result, mark);
                    result.outcome
                }
                Err(error) => {
                    tracing::warn!(
                        "[TASK-REAP] stop failed (non-fatal): {}",
                        logged(&caught(&error))
                    );
                    manager.settle_stop(TaskReapFailure::from(&error), None, mark);
                    LeftoverStopOutcome::Failed
                }
            }
        })
    }

    /// `stopProcessByCreationTime(pid, startedAtMs)`: ends what holds a worktree's folder.
    pub fn stop_process_by_creation_time(
        &self,
        pid: u32,
        started_at_ms: i64,
    ) -> Answer<LeftoverStopOutcome> {
        let request = StopProcessRequest {
            pid,
            start_key: String::new(),
            started_at_ms: Some(started_at_ms),
            main_pid: self.parts.main_pid,
        };
        let reporter = self.parts.reporter.clone();
        let on_late = Box::new(move |answer| {
            let result: Option<StopProcessResult> = late_answer(&reporter, answer);
            if let Some(result) = result {
                tracing::info!(
                    "[REAPER] a worktree holder stop that timed out finished later: {} (pid={pid})",
                    result.outcome.as_str()
                );
            }
        });
        let transport = self.parts.host.transport();
        let asked =
            transport.stop_reported_process(request, WORKTREE_HOLDER_STOP_TIMEOUT, Some(on_late));
        begin(&self.parts.main, async move {
            match asked.await {
                Ok(result) => {
                    if result.failure_code.is_some() {
                        let reason = result.failure_reason.as_deref().unwrap_or("null");
                        tracing::warn!(
                            "[REAPER] worktree holder stop failed (pid={pid}): {reason}"
                        );
                    }
                    result.outcome
                }
                Err(error) => {
                    tracing::warn!("[REAPER] worktree holder stop failed (pid={pid}): {error}");
                    LeftoverStopOutcome::Failed
                }
            }
        })
    }

    /// Waits for terminals that were asked to exit, and for what they left.
    async fn await_task_exits(&self, task_ids: Vec<String>) {
        let parked: HashSet<String> = task_ids.iter().cloned().collect();
        let parked = self.deferred_kills.sessions_awaiting_exit(&parked);
        let wait = milliseconds(PARKED_EXIT_WAIT_MS);
        let exits = parked
            .iter()
            .map(|session_id| self.await_session_exit(session_id, wait));
        if join_all(exits).await.contains(&false) {
            tracing::warn!(
                "[TASK-REAP] a parked PTY did not exit within the wait; the host still protects it and what runs under it"
            );
        }
        self.await_agent_exit_of(task_ids, "[TASK-REAP]").await;
    }

    /// `probeTaskProcesses(projectPath, tasks, options)`: what the tasks have running. `None` when that could
    /// not be read.
    pub fn probe_task_processes(
        self: &Rc<Self>,
        project_path: Option<&str>,
        mut tasks: Vec<TaskOfReap>,
        read_connections: bool,
    ) -> Answer<Option<Vec<TaskProbe>>> {
        tasks.retain(|task| is_valid_task_tag(&task.id));
        let (manager, project_path) = (self.clone(), project_path.map(str::to_owned));
        begin(&self.parts.main, async move {
            if tasks.is_empty() {
                return Some(Vec::new());
            }
            manager
                .await_task_exits(tasks.iter().map(|task| task.id.clone()).collect())
                .await;
            let tasks = manager.reap_tasks(project_path.as_deref(), tasks).await;
            if tasks.is_empty() {
                return Some(Vec::new());
            }
            let request = TaskProbeRequest {
                tasks,
                main_pid: manager.parts.main_pid,
                read_connections,
            };
            let transport = manager.parts.host.transport();
            match transport
                .probe_task_processes(request, TASK_PROBE_TIMEOUT)
                .await
            {
                Ok(result) => (!result.failed).then_some(result.entries),
                Err(error) => {
                    manager.report(&super::caught(&error), "task_tree_probe");
                    tracing::warn!(
                        "[STOP-SCRIPT] host probe failed (non-fatal): {}",
                        logged(&caught(&error))
                    );
                    None
                }
            }
        })
    }

    /// `checkReportedProcesses(identities)`: for each whether it runs, or `None` when that is not known.
    pub fn check_reported_processes(
        &self,
        identities: Vec<ProcessIdentity>,
    ) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        let count = identities.len();
        if count == 0 {
            return std::future::ready(Vec::new()).boxed_local();
        }
        let transport = self.parts.host.transport();
        let answers =
            transport.check_reported_processes(identities, REPORTED_PROCESS_CHECK_TIMEOUT);
        Box::pin(async move {
            let mut answers = answers.await.unwrap_or_default();
            answers.resize(count, None);
            answers
        })
    }

    /// `hasLiveOrStartingSession(taskId)`
    #[must_use]
    pub fn has_live_or_starting_session(&self, task_id: &str) -> bool {
        self.registry
            .find_live_session_by_task_id(task_id)
            .is_some()
            || !self.in_flight_spawns_of(task_id).is_empty()
    }

    /// Whether anything runs in the project or is about to. An agent may not delete such a project.
    #[must_use]
    pub fn has_live_or_starting_session_in_project(&self, project_id: &str) -> bool {
        self.registry.has_live_session_in_project(project_id)
            || self.has_spawn_in_flight_in_project(project_id)
    }
}
