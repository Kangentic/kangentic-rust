//! What the manager can be asked: output, screens, activity, names and caches.

use std::path::PathBuf;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::{BackgroundShellServiceOutcome, SessionTelemetry};
use kangentic_i18n::Locale;
use kangentic_pty_host::client::RawScrollbackOptions;
use kangentic_pty_host::client::transport::RequestOptions;
use kangentic_pty_host::protocol::{HostCommand, HostDiagnostics, HostRequest, SeedFrame};
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::command_terminal::{
    command_terminal_display_name, normalize_command_terminal_name,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::{PTY_HOST_LOST_EXIT_CODE, ScrollbackInvokeResult};
use kangentic_shared_domain::sessions::{
    find_live_command_terminal_session, is_command_terminal_session, is_shell_pane_session,
};
use kangentic_shared_types::{
    ActivityReason, ActivityState, HistoryViewOpenResult, Number, PerToolStat, Session,
    SessionEvent, SessionStatus, SessionUsage, StoredCliTarget,
};
use kangentic_usage_stats::merge_tool_breakdowns;
use serde::Serialize;

use super::SessionManager;
use super::launches::is_on_ssh_host;
use crate::events::ManagerEvent;
use crate::registry::{
    ManagedSession, ManagedSessionSummary, SessionRegistry, filter_cache_by_project,
};
use crate::reports::launch::OutputUnreadable;
use crate::reports::launch::facts::ended_on_its_own;

/// Why a task shows as stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStop {
    /// Until its agent works again.
    Turn,
    /// For as long as the task is in this column.
    Visit,
}

/// `SessionPipelineStats`: how much of a session's output is on its way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPipelineStats {
    pub session_id: String,
    pub task_id: String,
    pub status: SessionStatus,
    pub focused: bool,
    pub pending_bytes: u64,
    pub scrollback_bytes: u64,
    pub paused: bool,
    pub in_flight_bytes: u64,
}

/// `SessionTerminalDimensions`: every size that is known of a session's terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTerminalDimensions {
    pub session_id: String,
    pub task_id: String,
    pub status: SessionStatus,
    pub pty_cols: Option<u32>,
    pub pty_rows: Option<u32>,
    pub last_cols: Option<u32>,
    pub last_rows: Option<u32>,
    pub last_desktop_cols: Option<u32>,
    pub last_desktop_rows: Option<u32>,
    pub pending_resize_cols: Option<u32>,
    pub pending_resize_rows: Option<u32>,
    pub pending_repaint_at: Option<u64>,
    pub pending_repaint_stacked: bool,
    pub in_alt_screen: bool,
    pub geometry_changed_at_ring_index: Option<u64>,
}

/// What it takes to turn a path that a session prints into one of this computer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPathContext {
    pub shell: String,
    pub command_cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub project_id: String,
}

type Asked<T> = LocalBoxFuture<'static, Result<T, HostRequestError>>;

impl SessionManager {
    /// The rows, for what only reads them. A row is added, ended and removed through the manager.
    #[must_use]
    pub fn sessions(&self) -> &SessionRegistry {
        &self.registry
    }

    /// What the agents report. The original's manager only hands on what is asked of it here: usage, open work,
    /// tool counts, events, plan mode, held shells and the serial of the turn.
    #[must_use]
    pub fn telemetry(&self) -> &SessionTelemetry {
        &self.telemetry
    }

    pub(super) fn has_terminal(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        session.is_some_and(|session| session.pty.borrow().is_some())
    }

    /// `getScrollback(sessionId)`
    #[must_use]
    pub fn scrollback(&self, session_id: &str) -> Asked<String> {
        self.parts
            .host
            .scrollback(session_id, self.has_terminal(session_id))
    }

    /// `getScrollbackForRenderer(sessionId, rendererId, requestId)`
    #[must_use]
    pub fn scrollback_for_renderer(
        &self,
        session_id: &str,
        renderer_id: u64,
        request_id: u64,
    ) -> Asked<ScrollbackInvokeResult> {
        let settle = self.has_terminal(session_id);
        let host = &self.parts.host;
        host.scrollback_for_renderer(session_id, settle, renderer_id, request_id)
    }

    /// `getSerializedFrame(sessionId)`
    #[must_use]
    pub fn serialized_frame(&self, session_id: &str) -> Asked<String> {
        self.parts
            .host
            .serialized_frame(session_id, self.has_terminal(session_id))
    }

    /// `getSeedFrame(sessionId, scrollbackLines)`
    #[must_use]
    pub fn seed_frame(&self, session_id: &str, scrollback_lines: Option<u32>) -> Asked<SeedFrame> {
        let settle = self.has_terminal(session_id);
        self.parts
            .host
            .seed_frame(session_id, settle, scrollback_lines)
    }

    /// `getRawScrollback(sessionId, { tailChars })`
    #[must_use]
    pub fn raw_scrollback(&self, session_id: &str, tail_chars: Option<Number>) -> Asked<String> {
        let options = RawScrollbackOptions {
            tail_chars,
            ..RawScrollbackOptions::default()
        };
        self.parts.host.raw_output(session_id, options)
    }

    /// `getLaunchOutput(sessionId)`: what this start printed, without what an earlier one left.
    pub(super) fn launch_output(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<String, OutputUnreadable>> {
        let output = self.parts.host.own_raw_output(session_id);
        Box::pin(async move {
            output
                .await
                .map_err(|error| OutputUnreadable(error.to_string()))
        })
    }

    /// `getOutputPeek(sessionId)`
    #[must_use]
    pub fn output_peek(&self, session_id: &str) -> Asked<Vec<String>> {
        self.parts.host.output_peek(session_id)
    }

    /// `openHistoryView(sessionId)`
    pub fn open_history_view(self: &Rc<Self>, session_id: &str) -> Asked<HistoryViewOpenResult> {
        let session = self.registry.get(session_id).filter(|session| {
            session.status.get() == SessionStatus::Running && session.pty.borrow().is_some()
        });
        let Some(session) = session else {
            return Box::pin(std::future::ready(Ok(HistoryViewOpenResult::NotRunning)));
        };
        let opened = self.parts.host.open_history_view(session_id);
        let manager = self.clone();
        Box::pin(async move {
            let result = opened.await?;
            if result == HistoryViewOpenResult::UnrecognizedView {
                manager.parts.history_views.report_unrecognized(&session);
            }
            Ok(result)
        })
    }

    /// `closeHistoryView(sessionId)`
    pub fn close_history_view(&self, session_id: &str) {
        if self.has_terminal(session_id) {
            self.post(HostCommand::CloseHistoryView {
                session_id: session_id.to_owned(),
            });
        }
    }

    fn diagnostics(&self) -> Asked<HostDiagnostics> {
        let transport = self.parts.host.transport();
        transport.ask(HostRequest::GetDiagnostics {}, RequestOptions::default())
    }

    /// `getPipelineStats()`
    pub fn pipeline_stats(self: &Rc<Self>) -> Asked<Vec<SessionPipelineStats>> {
        let (manager, diagnostics) = (self.clone(), self.diagnostics());
        Box::pin(async move {
            let pipeline = diagnostics.await?.pipeline;
            let stats_of = |session: Rc<ManagedSession>| {
                let buffer = pipeline
                    .iter()
                    .rfind(|entry| entry.session_id == session.id);
                SessionPipelineStats {
                    session_id: session.id.clone(),
                    task_id: session.task_id.clone(),
                    status: session.status.get(),
                    focused: manager.focused.has(&session.id),
                    pending_bytes: buffer.map_or(0, |buffer| buffer.pending_bytes),
                    scrollback_bytes: buffer.map_or(0, |buffer| buffer.scrollback_bytes),
                    paused: buffer.is_some_and(|buffer| buffer.paused),
                    in_flight_bytes: buffer.map_or(0, |buffer| buffer.in_flight_bytes),
                }
            };
            Ok(manager
                .registry
                .values()
                .into_iter()
                .map(stats_of)
                .collect())
        })
    }

    /// `getTerminalDimensions()`
    pub fn terminal_dimensions(self: &Rc<Self>) -> Asked<Vec<SessionTerminalDimensions>> {
        let (manager, diagnostics) = (self.clone(), self.diagnostics());
        Box::pin(async move {
            let dimensions = diagnostics.await?.dimensions;
            let row_of = |session: Rc<ManagedSession>| {
                let buffer = dimensions
                    .iter()
                    .rfind(|entry| entry.session_id == session.id);
                let pty = session.pty.borrow().clone();
                let desktop = manager.last_desktop_grid(&session.id);
                let pending = manager.pending_resizes.borrow().get(&session.id).copied();
                SessionTerminalDimensions {
                    session_id: session.id.clone(),
                    task_id: session.task_id.clone(),
                    status: session.status.get(),
                    pty_cols: pty.as_ref().map(|pty| pty.columns()),
                    pty_rows: pty.as_ref().map(|pty| pty.rows()),
                    last_cols: buffer.map(|buffer| buffer.last_cols),
                    last_rows: buffer.map(|buffer| buffer.last_rows),
                    last_desktop_cols: desktop.map(|grid| grid.cols),
                    last_desktop_rows: desktop.map(|grid| grid.rows),
                    pending_resize_cols: pending.map(|grid| grid.cols),
                    pending_resize_rows: pending.map(|grid| grid.rows),
                    pending_repaint_at: buffer.and_then(|buffer| buffer.pending_repaint_at),
                    pending_repaint_stacked: buffer
                        .is_some_and(|buffer| buffer.pending_repaint_stacked),
                    in_alt_screen: buffer.is_some_and(|buffer| buffer.in_alt_screen),
                    geometry_changed_at_ring_index: buffer
                        .and_then(|buffer| buffer.geometry_changed_at_ring_index),
                }
            };
            Ok(manager.registry.values().into_iter().map(row_of).collect())
        })
    }

    /// `localRunningSessionIds()`: what runs on this computer, hidden agents aside.
    #[must_use]
    pub fn local_running_session_ids(&self) -> Vec<String> {
        let runs_here = |session: &Rc<ManagedSession>| {
            session.status.get() == SessionStatus::Running
                && !is_on_ssh_host(session)
                && !self.is_hidden(&session.id)
        };
        let sessions = self.registry.values().into_iter().filter(runs_here);
        sessions.map(|session| session.id.clone()).collect()
    }

    #[must_use]
    pub fn list_sessions(&self) -> Vec<Session> {
        let mut sessions = self.registry.list_sessions();
        sessions.retain(|session| !self.is_hidden(&session.id));
        sessions
    }

    #[must_use]
    pub fn list_managed_summaries(&self) -> Vec<ManagedSessionSummary> {
        let mut summaries = self.registry.list_managed_summaries();
        summaries.retain(|summary| !self.is_hidden(&summary.id));
        summaries
    }

    #[must_use]
    pub fn find_live_session_by_task_id(&self, task_id: &str) -> Option<Session> {
        let session = self.registry.find_live_session_by_task_id(task_id);
        session.filter(|session| !self.is_hidden(&session.id))
    }

    /// `getAgentReportedTranscriptPath(sessionId)`: where the agent said its transcript is, as this computer
    /// reaches it.
    #[must_use]
    pub fn agent_reported_transcript_path(&self, session_id: &str) -> Option<String> {
        let session = self.registry.get(session_id);
        let from_status_line = self.telemetry.reported_transcript_path(session_id);
        if let Some(path) = from_status_line.filter(|path| !path.is_empty()) {
            let target = session.and_then(|session| session.cli_target.clone());
            return Some(self.path_from_host(&path, target.as_ref()));
        }
        let session = session?;
        let (agent_session_id, path) = session.session_start_transcript.borrow().clone()?;
        let is_current = session.agent_session_id.borrow().as_ref() == Some(&agent_session_id);
        is_current.then_some(path)
    }

    fn command_terminal(&self, session_id: &str) -> Option<Rc<ManagedSession>> {
        let session = self.registry.get(session_id)?;
        is_command_terminal_session(&*session).then_some(session)
    }

    /// `setCommandTerminalLabel(sessionId, label)`: a name the app made up, which never replaces one.
    pub fn set_command_terminal_label(&self, session_id: &str, label: &str) -> bool {
        let Some(session) = self.command_terminal(session_id) else {
            return false;
        };
        let has_label = session
            .command_terminal_label
            .borrow()
            .as_ref()
            .is_some_and(|label| !label.is_empty());
        let label = js::trim(label);
        if has_label
            || session.command_terminal_named_by_user.get() == Some(true)
            || label.is_empty()
        {
            return false;
        }
        *session.command_terminal_label.borrow_mut() = Some(label.to_owned());
        self.session_changed(&session);
        true
    }

    /// `renameCommandTerminal(sessionId, name)`: whether the name is another one now.
    pub fn rename_command_terminal(
        &self,
        session_id: &str,
        name: Option<&str>,
        locale: Locale,
    ) -> bool {
        let Some(session) = self.command_terminal(session_id) else {
            return false;
        };
        let label =
            normalize_command_terminal_name(name, session.command_terminal_slot.as_deref(), locale);
        let changed = *session.command_terminal_label.borrow() != label;
        if !changed && session.command_terminal_named_by_user.get() == Some(true) {
            return false;
        }
        *session.command_terminal_label.borrow_mut() = label;
        session.command_terminal_named_by_user.set(Some(true));
        self.session_changed(&session);
        changed
    }

    /// `setCommandTerminalBranch(sessionId, branch)`. Nobody is told.
    pub fn set_command_terminal_branch(&self, session_id: &str, branch: &str) {
        let branch = js::trim(branch);
        if let Some(session) = self
            .command_terminal(session_id)
            .filter(|_| !branch.is_empty())
        {
            *session.command_terminal_branch.borrow_mut() = Some(branch.to_owned());
        }
    }

    #[must_use]
    pub fn command_terminal_slot(&self, session_id: &str) -> Option<String> {
        self.command_terminal(session_id)?
            .command_terminal_slot
            .clone()
    }

    #[must_use]
    pub fn live_command_terminal(&self, project_id: &str, slot: &str) -> Option<Session> {
        let sessions = self.registry.list_sessions();
        find_live_command_terminal_session(&sessions, project_id, slot).cloned()
    }

    /// `getCommandTerminalName(projectId, slot)`. In English, because an agent reads it.
    #[must_use]
    pub fn command_terminal_name(&self, project_id: &str, slot: &str) -> Option<String> {
        let session = self.live_command_terminal(project_id, slot)?;
        let label = session.command_terminal_label.flatten();
        Some(command_terminal_display_name(
            label.as_deref(),
            Some(slot),
            Locale::En,
        ))
    }

    pub(super) fn tracks_activity(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        session.is_some_and(|session| !is_shell_pane_session(&*session))
    }

    #[must_use]
    pub fn usage_cache(&self) -> IndexMap<String, SessionUsage> {
        self.without_hidden(self.telemetry.usage_cache())
    }

    #[must_use]
    pub fn activity_cache(&self) -> IndexMap<String, ActivityState> {
        self.without_hidden(self.telemetry.activity_cache())
    }

    /// One session's part of [`Self::activity_cache`].
    #[must_use]
    pub fn shown_activity(&self, session_id: &str) -> Option<ActivityState> {
        if self.is_hidden(session_id) {
            return None;
        }
        self.telemetry.session_activity(session_id)
    }

    #[must_use]
    pub fn events_cache(&self) -> IndexMap<String, Vec<SessionEvent>> {
        self.without_hidden(self.telemetry.events_cache())
    }

    #[must_use]
    pub fn activity_reasons_cache(&self) -> IndexMap<String, ActivityReason> {
        let reasons = self.without_hidden(self.telemetry.activity_reasons_cache());
        let marked = reasons.into_iter().map(|(session_id, reason)| {
            let reason = self.with_stopped_mark(&session_id, reason);
            (session_id, reason)
        });
        marked.collect()
    }

    /// `getFirstOutputCache()`: the sessions whose terminal can be shown.
    #[must_use]
    pub fn first_output_cache(&self) -> IndexMap<String, bool> {
        let shown = self.first_output.snapshot().into_iter();
        shown
            .filter(|session_id| !self.is_hidden(session_id))
            .map(|session_id| (session_id, true))
            .collect()
    }

    /// One of the caches above, for one project.
    #[must_use]
    pub fn of_project<T>(
        &self,
        cache: IndexMap<String, T>,
        project_id: &str,
    ) -> IndexMap<String, T> {
        filter_cache_by_project(
            cache,
            |session_id| self.registry.session_project_id(session_id),
            project_id,
        )
    }

    /// `getActivityReason(sessionId)`
    #[must_use]
    pub fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        let reason = self.telemetry.activity_reason(session_id)?;
        Some(self.with_stopped_mark(session_id, reason))
    }

    /// `setTaskStopped(taskId, stop)`: the board stopped the task, or let it go on.
    pub fn set_task_stopped(&self, task_id: &str, stop: Option<TaskStop>) {
        let was_stopped = self.stopped_tasks.borrow().contains_key(task_id);
        let activities = self.telemetry.activity_cache();
        let sessions = self.registry.list_by_task_id(task_id);
        let is_working = sessions
            .iter()
            .any(|session| is_active(activities.get(&session.id).copied()));
        let standing = stop.filter(|stop| *stop != TaskStop::Turn || !is_working);
        match standing {
            None => self.stopped_tasks.borrow_mut().remove(task_id),
            Some(stop) => self
                .stopped_tasks
                .borrow_mut()
                .insert(task_id.to_owned(), stop),
        };
        if was_stopped == standing.is_some() {
            return;
        }
        for session in sessions {
            let is_idle = activities.get(&session.id) == Some(&ActivityState::Idle);
            if !is_idle || self.is_hidden(&session.id) {
                continue;
            }
            if let Some(reason) = self.activity_reason(&session.id) {
                self.emit(&ManagerEvent::ActivityReason {
                    session_id: session.id.clone(),
                    activity: ActivityState::Idle,
                    reason,
                });
            }
        }
    }

    pub(super) fn with_stopped_mark(
        &self,
        session_id: &str,
        mut reason: ActivityReason,
    ) -> ActivityReason {
        if let ActivityReason::Idle { stopped, .. } = &mut reason {
            let task_id = self.registry.session_task_id(session_id);
            let stops = self.stopped_tasks.borrow();
            if task_id.is_some_and(|task_id| stops.contains_key(&task_id)) {
                *stopped = Some(true);
            }
        }
        reason
    }

    pub(super) fn release_turn_stop(&self, session_id: &str) {
        if let Some(task_id) = self.registry.session_task_id(session_id) {
            let mut stops = self.stopped_tasks.borrow_mut();
            if stops.get(&task_id) == Some(&TaskStop::Turn) {
                stops.remove(&task_id);
            }
        }
    }

    /// Whether no turn has begun since this one.
    #[must_use]
    pub fn is_latest_turn(&self, session_id: &str, work_serial: u32) -> bool {
        self.telemetry.work_serial(session_id) == Some(work_serial)
    }

    /// The file a background command writes to, as this computer can open it.
    pub(super) fn background_shell_output_file(
        &self,
        session_id: &str,
        shell_id: &str,
    ) -> Option<PathBuf> {
        let session = self.registry.get(session_id)?;
        let agent = session.agent.as_ref()?;
        let reported = self
            .telemetry
            .reported_shell_output_path(session_id, shell_id);
        agent.background_shell_output_file(
            &session.cwd,
            shell_id,
            session.cli_target.as_ref(),
            reported.as_deref(),
        )
    }

    /// `getBackgroundShellOutputBytes(sessionId, shellId)`: how much a background command has printed.
    pub fn background_shell_output_bytes(
        &self,
        session_id: &str,
        shell_id: &str,
    ) -> LocalBoxFuture<'static, Option<u64>> {
        let output_file = self.background_shell_output_file(session_id, shell_id);
        let Some(output_file) = output_file else {
            return Box::pin(std::future::ready(None));
        };
        Box::pin(self.parts.main.with_files(move |files| {
            let stat = files.stat(&output_file.to_string_lossy());
            stat.ok().map(|stat| stat.size)
        }))
    }

    /// `markBackgroundShellsAsServices(sessionId, shellIds)`. `None` for a session that does not run.
    pub fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>> {
        let session = self.registry.get(session_id)?;
        if session.status.get() != SessionStatus::Running {
            return None;
        }
        self.telemetry
            .mark_background_shells_as_services(session_id, shell_ids)
    }

    #[must_use]
    pub fn reports_background_commands(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        session.is_some_and(|session| session.reports_background_commands)
    }

    #[must_use]
    pub fn permission_prompt_open(&self, session_id: &str) -> bool {
        self.telemetry.session_activity(session_id) == Some(ActivityState::Permission)
    }

    /// `refreshToolBreakdownAcrossRuns(sessionId)`: this run's tool calls with those of the task's earlier runs.
    pub fn refresh_tool_breakdown(&self, session_id: &str) -> Vec<PerToolStat> {
        let live = self.telemetry.tool_breakdown(session_id);
        match self.refresh_earlier_totals(session_id) {
            Some((_, totals)) => merge_tool_breakdowns(&[totals.tool_breakdown, live]),
            None => live,
        }
    }

    #[must_use]
    pub fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.registry.get(session_id)?.design_agent_for.clone()
    }

    /// `agentDiedUnasked(sessionId)`: nobody ended it, and it did not say goodbye.
    #[must_use]
    pub fn agent_died_unasked(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        let Some(session) = session.filter(|session| session.status.get() == SessionStatus::Exited)
        else {
            return false;
        };
        !self.is_shutting_down()
            && session.exit_code.get() != Some(i64::from(PTY_HOST_LOST_EXIT_CODE))
            && session.agent_announced_end_at.get().is_none()
            && ended_on_its_own(&session)
    }

    #[must_use]
    pub fn command_cwd(&self, session_id: &str) -> Option<String> {
        Some(self.registry.get(session_id)?.command_cwd.clone())
    }

    #[must_use]
    pub fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.registry.get(session_id)?.cli_target.clone()
    }

    #[must_use]
    pub fn path_context(&self, session_id: &str) -> Option<SessionPathContext> {
        let session = self.registry.get(session_id)?;
        Some(SessionPathContext {
            shell: session.shell.clone(),
            command_cwd: session.command_cwd.clone(),
            cli_target: session.cli_target.clone(),
            project_id: session.project_id.clone(),
        })
    }
}
