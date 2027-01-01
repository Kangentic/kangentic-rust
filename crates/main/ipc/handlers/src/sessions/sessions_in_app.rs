//! The app's session manager and its windows as each part of this crate asks for them, and what the messages about
//! sessions, tasks and projects ask of the parts here. Nothing here decides anything.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::OpenWork;
use kangentic_artifacts::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_i18n::Locale;
use kangentic_ipc_session_handlers::sessions::in_app::AppTerminals;
use kangentic_ipc_session_handlers::sessions::parts::{EndedRun, RunMetrics};
use kangentic_ipc_session_handlers::system::AppWindows;
use kangentic_ipc_session_handlers::system::settings::AppBadge as RefreshedBadge;
use kangentic_ipc_session_handlers::system::windows::AppWindow as WindowOfApp;
use kangentic_ipc_task_handlers::app::{Held, TaskSessions};
use kangentic_ipc_task_handlers::metrics_snapshot_timer::UsageCaptures;
use kangentic_ipc_task_handlers::projects::TerminalRestores;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::OpenBoard;
use kangentic_ipc_task_lifecycle::agents::program_update_sessions::RestartEnd;
use kangentic_ipc_task_lifecycle::app::AgentSessionReport;
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::TerminalSessions;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_pty_lifecycle::terminal_submit::InjectionCommand;
use kangentic_pty_sessions::agent::SessionAgent;
use kangentic_pty_sessions::events::{EventKind, Events, ManagerEvent};
use kangentic_pty_sessions::manager::{
    AccountHome, CommandSettings, CommandTerminalEnd, EndCommandTerminal, RemoteAdoption,
    SessionManager, StartError, StartInput,
};
use kangentic_pty_sessions::typing::safe_point::SafePointReader;
use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshot, Number, PerToolStat, Session,
    SessionRecord, SessionUsage, SpawnSessionInputRestoredGrid, StoredCliTarget, SuspendedBy, Task,
};
use kangentic_transition_engine::main_thread::Listening;
use kangentic_transition_engine::messages::injection_plan::EffortReports;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    ScheduleKeystrokesOptions, TerminalSubmitScheduler,
};
use kangentic_workflows::agent::agent_app::Settings;
use rusqlite::Connection;
use serde_json::Value;

use crate::accounts::AccountSessions;
use crate::app::{
    Background, Failure, RestartedSessions, SessionPathContext, Sessions, WatchedSessions, Windows,
};
use crate::browser::PaneSessions;
use crate::command_terminals::{
    CommandTerminalSessions, CommandTerminals, LinkListener, TerminalRestartEnd,
};
use crate::notifications::app_badge::AppBadge;
use crate::register_all::answers::TerminalTags;
use crate::register_all::detached::detach;
use crate::register_all::ipc_context::AppWindow;
use crate::register_all::send_to_renderer::Renderer;
use crate::sessions::session_metrics::{MeteredSessions, SessionMetrics};
use crate::sessions::session_reconcile::SessionReconcile;
use crate::tasks::git_stats_capture::{GitStatsCapture, resolve_default_base_branch};
use crate::tasks::task_lifecycle_lock::TaskLifecycleLocks;

/// Gives the agent as the session manager holds one. In the original both are the one adapter.
pub type AsSessionAgent = Rc<dyn Fn(Rc<dyn AgentParser>) -> Rc<dyn SessionAgent>>;

/// `context.sessionManager` for this crate, with what types into its sessions.
pub struct AppSessionManager {
    pub terminals: AppTerminals,
    pub agent: AsSessionAgent,
    pub scheduler: Rc<TerminalSubmitScheduler>,
    pub locale: Rc<dyn Fn() -> Locale>,
}

impl AppSessionManager {
    const fn manager(&self) -> &Rc<SessionManager> {
        &self.terminals.0
    }

    fn start(&self, request: SpawnRequest) -> StartInput {
        StartInput {
            agent: request.agent.map(|agent| (self.agent)(agent)),
            ..request.input.into()
        }
    }
}

fn restored(grid: Grid) -> SpawnSessionInputRestoredGrid {
    SpawnSessionInputRestoredGrid {
        cols: grid.cols.into(),
        rows: grid.rows.into(),
    }
}

impl Sessions for AppSessionManager {
    fn list(&self) -> Vec<Session> {
        self.terminals.list()
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        self.terminals.get(session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.terminals.agent_name(session_id)
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.terminals.cli_target(session_id)
    }

    fn home_account_id(&self, session_id: &str) -> Option<String> {
        self.terminals.home_account_id(session_id)
    }

    fn path_context(&self, session_id: &str) -> Option<SessionPathContext> {
        self.terminals.path_context(session_id)
    }

    fn reported_plan_mode(&self, session_id: &str) -> Option<bool> {
        self.terminals.reported_plan_mode(session_id)
    }

    fn end_command_terminal(&self, session_id: &str) {
        self.terminals.end_command_terminal(session_id);
    }

    fn end_shell_pane(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.terminals.end_shell_pane(session_id)
    }
}

impl EffortReports for AppSessionManager {
    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        self.manager().usage_cache().swap_remove(session_id)
    }

    fn first_reported_effort(&self, session_id: &str) -> Option<String> {
        self.manager().telemetry().first_reported_effort(session_id)
    }
}

impl SafePointReader for AppSessionManager {
    fn automated_keys_blocker(&self, session_id: &str) -> Option<String> {
        SafePointReader::automated_keys_blocker(&**self.manager(), session_id)
    }

    fn open_work(&self, session_id: &str) -> OpenWork {
        SafePointReader::open_work(&**self.manager(), session_id)
    }

    fn activity_stats_snapshot(&self, session_id: &str) -> Option<ActivityStatsSnapshot> {
        SafePointReader::activity_stats_snapshot(&**self.manager(), session_id)
    }

    fn pending_draft(&self, session_id: &str) -> Option<String> {
        SafePointReader::pending_draft(&**self.manager(), session_id)
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        SafePointReader::activity(&**self.manager(), session_id)
    }
}

impl WatchedSessions for AppSessionManager {
    fn events(&self) -> &Events {
        self.manager().events()
    }

    fn activity(&self) -> IndexMap<String, ActivityState> {
        self.manager().activity_cache()
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.manager().activity_reason(session_id)
    }
}

impl RestartedSessions for AppSessionManager {
    fn live_of_task(&self, task_id: &str) -> Option<Session> {
        self.manager().find_live_session_by_task_id(task_id)
    }

    fn suspend(
        &self,
        session_id: &str,
        suspended_by: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let suspending = self.manager().suspend(session_id, suspended_by);
        Box::pin(async move {
            suspending.await;
            Ok(())
        })
    }

    fn hold_column_slot(&self, project_id: &str, task_id: &str) -> Box<dyn FnOnce()> {
        self.manager().hold_column_slot(project_id, task_id)
    }

    fn mark_idle_authoritative(&self, session_id: &str) {
        self.manager()
            .telemetry()
            .mark_idle_authoritative(session_id);
    }

    fn rebuild_queued_command(&self, session_id: &str, settings: &CommandSettings) -> bool {
        self.manager().rebuild_queued_command(session_id, settings)
    }

    fn drain_queue(&self) {
        self.manager().drain_queue();
    }
}

impl AccountSessions for AppSessionManager {
    fn events(&self) -> &Events {
        self.manager().events()
    }

    fn repoint_account(&self, home_account_id: &str, to_account_id: &str) -> usize {
        self.manager()
            .repoint_account(home_account_id, to_account_id)
    }

    fn read_pending_draft(&self, session_id: &str) -> LocalBoxFuture<'static, Option<String>> {
        self.manager().read_pending_draft(session_id)
    }

    fn set_account_home_resolver(&self, resolver: Box<dyn Fn(&str) -> AccountHome>) {
        self.manager().set_account_home_resolver(resolver);
    }
}

impl PaneSessions for AppSessionManager {
    fn is_agent_starting(&self, session_id: &str) -> bool {
        self.manager().agent_start_pending(session_id)
    }

    fn command_folder(&self, session_id: &str) -> Option<String> {
        self.manager().command_cwd(session_id)
    }

    fn project_of(&self, session_id: &str) -> Option<String> {
        self.manager().sessions().session_project_id(session_id)
    }

    fn has_live_session_for_task(&self, task_id: &str) -> bool {
        self.manager().sessions().has_live_session_for_task(task_id)
    }
}

impl MeteredSessions for AppSessionManager {
    fn tool_call_count(&self, session_id: &str) -> Number {
        self.manager().telemetry().tool_call_count(session_id)
    }

    fn tool_breakdown(&self, session_id: &str) -> Vec<PerToolStat> {
        self.manager().telemetry().tool_breakdown(session_id)
    }

    fn compaction_count(&self, session_id: &str) -> Number {
        self.manager().telemetry().compaction_count(session_id)
    }

    fn remote_transcript_settled(&self, session_id: &str) -> Option<LocalBoxFuture<'static, ()>> {
        self.manager().remote_transcript_settled(session_id)
    }
}

impl TerminalTags for AppSessionManager {
    fn has_live_or_starting(&self, task_id: &str) -> bool {
        self.manager().has_live_or_starting_session(task_id)
    }
}

impl TerminalSessions for AppSessionManager {
    fn adopt_remote_session(
        &self,
        request: SpawnRequest,
    ) -> LocalBoxFuture<'static, Result<Option<Session>, Failure>> {
        let adopting = self.manager().adopt_remote_session(RemoteAdoption {
            start: self.start(request),
            run_so_far: None,
            model_so_far: None,
            occupancy_so_far: None,
            // This one is a shell. It has no agent and no command.
            opening_text: None,
        });
        Box::pin(async move { Ok(adopting.await?) })
    }

    fn rename_command_terminal(&self, session_id: &str, name: Option<&str>) {
        self.rename_terminal(session_id, name);
    }

    fn set_command_terminal_label(&self, session_id: &str, label: &str) {
        self.manager().set_command_terminal_label(session_id, label);
    }

    fn announce_agent_session_id(&self, report: AgentSessionReport<'_>) {
        self.manager().events().emit(&ManagerEvent::AgentSessionId {
            session_id: report.session_id.to_owned(),
            task_id: report.task_id.to_owned(),
            project_id: report.project_id.to_owned(),
            agent_session_id: report.agent_session_id.to_owned(),
        });
    }
}

impl CommandTerminalSessions for AppSessionManager {
    fn shell(&self) -> LocalBoxFuture<'static, Result<String, Failure>> {
        let reading = self.manager().shell();
        Box::pin(async move { Ok(reading.await) })
    }

    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'static, Result<Session, StartError>> {
        Box::pin(self.manager().spawn(self.start(request)))
    }

    fn open_ready_shell(
        &self,
        request: SpawnRequest,
    ) -> LocalBoxFuture<'static, Result<(), StartError>> {
        let (manager, start) = (Rc::clone(self.manager()), self.start(request));
        Box::pin(async move { manager.open_ready_shell(start).await })
    }

    fn is_shell_ready(&self, session_id: &str) -> bool {
        self.manager().is_shell_ready(session_id)
    }

    fn claim_ready_shell(&self, session_id: &str) -> bool {
        self.manager().claim_ready_shell(session_id)
    }

    fn end_ready_shell(&self, session_id: &str) {
        self.manager().end_ready_shell(session_id);
    }

    fn end_terminal(&self, session_id: &str, respawn: bool) -> CommandTerminalEnd {
        let options = EndCommandTerminal {
            respawn,
            ..EndCommandTerminal::default()
        };
        self.manager().end_command_terminal(session_id, options)
    }

    fn rename_terminal(&self, session_id: &str, name: Option<&str>) -> bool {
        self.manager()
            .rename_command_terminal(session_id, name, (self.locale)())
    }

    fn set_branch(&self, session_id: &str, branch: &str) {
        self.manager()
            .set_command_terminal_branch(session_id, branch);
    }

    fn last_desktop_grid(&self, session_id: &str) -> Option<SpawnSessionInputRestoredGrid> {
        self.manager().last_desktop_grid(session_id).map(restored)
    }

    fn grid(&self, session_id: &str) -> Option<SpawnSessionInputRestoredGrid> {
        self.manager().dimensions(session_id).map(restored)
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.manager().await_exit(session_id))
    }

    fn has_live_or_starting(&self, task_id: &str) -> bool {
        self.manager().has_live_or_starting_session(task_id)
    }

    fn on_remote_link(&self, listener: Rc<LinkListener>) -> Listening {
        let events = self.manager().events();
        Box::new(events.on(EventKind::RemoteLink, move |event| {
            if let ManagerEvent::RemoteLink { host_id, state, .. } = event {
                listener(host_id, *state);
            }
        }))
    }

    fn schedule_keystrokes(&self, session_id: &str, commands: Vec<String>) {
        let commands: Vec<InjectionCommand> =
            commands.iter().map(|text| text.as_str().into()).collect();
        let options = ScheduleKeystrokesOptions::default();
        self.scheduler
            .schedule_keystrokes(session_id, session_id, &commands, options);
    }
}

impl fmt::Debug for AppSessionManager {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppSessionManager")
            .finish_non_exhaustive()
    }
}

/// `session-metrics.ts` and `git-stats-capture.ts`, for the messages about sessions.
#[derive(Clone)]
pub struct AppRunMetrics {
    pub metrics: Rc<SessionMetrics>,
    pub churn: Rc<GitStatsCapture>,
    pub board: Rc<dyn OpenBoard>,
    pub settings: Rc<dyn Settings>,
}

impl RunMetrics for AppRunMetrics {
    fn capture(&self, run: EndedRun<'_>) -> Result<(), Failure> {
        let session_type = Some(run.session_type);
        self.metrics.capture_session_metrics(
            run.project_id,
            run.session_id,
            run.record_id,
            run.started_at,
            session_type,
        );
        Ok(())
    }

    fn refine_tokens(&self, run: EndedRun<'_>) {
        self.metrics
            .refine_transcript_tokens(run.project_id, run.session_id, run.record_id);
    }

    fn refine_tool_counts(&self, run: EndedRun<'_>) {
        self.metrics
            .refine_transcript_tool_counts(run.project_id, run.session_id, run.record_id);
    }

    fn default_base_branch(&self, project_path: Option<&str>) -> String {
        resolve_default_base_branch(&*self.board, &*self.settings, project_path)
    }

    fn churn(&self, run: EndedRun<'_>, task: &Task, project_path: Option<&str>, base_branch: &str) {
        self.churn.capture_git_churn(
            task,
            run.project_id,
            run.record_id,
            project_path,
            Some(base_branch),
        );
    }

    fn tool_result_tokens(
        &self,
        project_id: Option<&str>,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<IndexMap<String, Number>>, Failure>> {
        let metrics = self.metrics.clone();
        let (project_id, session_id) = (project_id.map(str::to_owned), session_id.to_owned());
        Box::pin(async move {
            Ok(metrics
                .read_transcript_tool_result_tokens(project_id.as_deref(), &session_id)
                .await)
        })
    }
}

impl fmt::Debug for AppRunMetrics {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppRunMetrics")
            .finish_non_exhaustive()
    }
}

/// The same, for the timer that writes what every session has used so far.
#[derive(Clone)]
pub struct AppUsageCaptures {
    pub metrics: Rc<SessionMetrics>,
    /// `None` in an app that runs no Design agents.
    pub design_agents: Option<Arc<DesignAgentUsage>>,
}

impl UsageCaptures for AppUsageCaptures {
    fn workflow_agent(&self, database: &Connection, session: &Session) -> Result<(), Failure> {
        let captured = self.metrics.capture_workflow_agent(database, session);
        self.metrics
            .report_capture(captured, "workflow_usage_capture");
        Ok(())
    }

    fn design_agent(&self, database: &Connection, session: &Session) {
        if let Some(design_agents) = &self.design_agents {
            design_agents.capture(database, session);
        }
    }

    fn session(
        &self,
        database: &Connection,
        session_id: &str,
        record: &SessionRecord,
    ) -> Result<(), Failure> {
        let session_type = Some(&*record.session_type);
        let captured = self.metrics.capture(
            database,
            session_id,
            &record.id,
            &record.started_at,
            session_type,
        );
        self.metrics.report_capture(captured, "metrics_capture");
        Ok(())
    }
}

impl fmt::Debug for AppUsageCaptures {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppUsageCaptures")
            .finish_non_exhaustive()
    }
}

impl RefreshedBadge for AppBadge {
    fn refresh(&self) {
        Self::refresh(self);
    }
}

/// `task-lifecycle-lock.ts` and `session-reconcile.ts`, for the messages about tasks.
#[derive(Debug, Clone)]
pub struct AppTaskSessions {
    pub locks: TaskLifecycleLocks,
    pub reconcile: SessionReconcile,
}

impl TaskSessions for AppTaskSessions {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, Held> {
        let place = self.locks.place(task_id);
        Box::pin(async move { Box::new(place.await) as Held })
    }

    fn reconcile(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<(Task, Option<Session>), Failure> {
        let found = self
            .reconcile
            .reconcile_task_session_ref(project_id, task_id)?;
        Ok((found.task, found.live_session))
    }

    fn write_suspend(
        &self,
        project_id: &str,
        task_id: &str,
        suspended_by: SuspendedBy,
    ) -> Result<(), Failure> {
        self.reconcile
            .apply_suspend_db_writes(project_id, task_id, suspended_by)
    }
}

/// `command-terminal-restore.ts`, for the opening of a project.
#[derive(Clone)]
pub struct AppTerminalRestores {
    pub terminals: Rc<CommandTerminals>,
    pub background: Rc<dyn Background>,
}

impl TerminalRestores for AppTerminalRestores {
    fn claim(&self, project_id: &str) {
        self.terminals.claim_restore(project_id);
    }

    fn start(&self, project_id: &str) {
        let (terminals, project_id) = (self.terminals.clone(), project_id.to_owned());
        detach(&*self.background, async move {
            terminals.start_restore(&project_id).await
        });
    }

    fn skip(&self, project_id: &str) {
        self.terminals.skip_restore(project_id);
    }
}

impl fmt::Debug for AppTerminalRestores {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppTerminalRestores")
            .finish_non_exhaustive()
    }
}

impl From<TerminalRestartEnd> for RestartEnd {
    fn from(end: TerminalRestartEnd) -> Self {
        match end {
            TerminalRestartEnd::Ended(ended) => Self::Ended(Rc::new(ended)),
            TerminalRestartEnd::Deferred => Self::Deferred,
            TerminalRestartEnd::Failed => Self::Failed,
        }
    }
}

impl Windows for AppWindows {
    fn broadcast(&self, channel: &str, values: &[Value]) {
        self.others.send(&*self.main, channel, values);
    }
}

/// The main window, for [`IpcContext`](crate::register_all::ipc_context::IpcContext).
#[derive(Clone)]
pub struct AppMainWindow(pub Rc<dyn WindowOfApp>);

impl Renderer for AppMainWindow {
    fn is_destroyed(&self) -> bool {
        self.0.is_destroyed()
    }

    fn send(&self, channel: &str, values: &[Value]) -> Result<(), Failure> {
        self.0.send(channel, values);
        Ok(())
    }
}

impl AppWindow for AppMainWindow {
    fn is_focused(&self) -> bool {
        self.0.is_focused()
    }

    fn flash_frame(&self) {
        self.0.flash(true);
    }
}

impl fmt::Debug for AppMainWindow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppMainWindow")
            .finish_non_exhaustive()
    }
}
