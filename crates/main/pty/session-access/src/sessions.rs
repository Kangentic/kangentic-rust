//! The list of sessions that run, as the parts of the core each ask for it. Nothing here decides anything.
//!
//! What this thread asks is answered by [`LiveSessions`]. The parts with threads of their own have [`SessionsAfar`],
//! which leads back here.

use std::any::Any;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::OpenWork;
use kangentic_agent_common::Platform;
use kangentic_agent_core::project_context::AgentSlotSessions;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_app_traits::PartError;
use kangentic_automations::app::{StoppedTasks, TaskStop};
use kangentic_config::outside::Later;
use kangentic_git_core::error::Cause;
use kangentic_git_core::process::zombie_reaper::IdentityTreeStop;
use kangentic_ipc_session_handlers::app_thread::AppThread;
use kangentic_ipc_session_handlers::sessions::in_app::AppTerminals;
use kangentic_ipc_task_handlers::sessions::own_call_turn_wait::OwnCalls;
use kangentic_ipc_task_lifecycle::app::{
    ColumnSlots, Failure, QueuedStart, SessionPathContext, Sessions,
};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::{
    ReapCaller, ReapRequest, TaskSessions,
};
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_leftovers::{
    LaterReapOutcome, ReapReportHold,
};
use kangentic_ipc_task_lifecycle::worktrees::directory_occupant::find_live_session_in_directory;
use kangentic_pr::git_actions::action_target::GitActionSessions;
use kangentic_pty_host::protocol::{self, WriteOrigin};
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent};
use kangentic_pty_sessions::manager::{
    self, CommandSettings, ReapOptions, RebuildCommand, SessionManager, StartInput, TaskOfReap,
};
use kangentic_pty_sessions::queue::{GatedInput, is_column_exempt};
use kangentic_pty_sessions::reports::task_reap::{self, TaskReapCaller, TaskReapReportHold};
use kangentic_retrieval_index::retrieval_service::{
    IndexedSession, IndexedSessions, SessionListener, SessionNews,
};
use kangentic_shared_types::{
    ActivityReason, ActivityState, LeftoverStopOutcome, Number, Session, SessionStatus,
    SpawnSessionInput, StoredCliTarget,
};
use kangentic_transition_engine::cleanup::cleanup_outside::SessionEnds;
use kangentic_transition_engine::spawn::column_capacity::ColumnHolder;
use kangentic_transition_engine::transition_engine::{AgentStart, LaunchAgent as _, StartSessions};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app as workflows;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use kangentic_agent_bridge::BridgedAgents;
use kangentic_boards_import_script::UsersShell;
use kangentic_boards_shared::error::BoardError;
use kangentic_ipc_task_lifecycle::agents::program_update_sessions::HostedSessions;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_pty_sessions::registry::SuspendedPlaceholderInput;
use kangentic_pty_sessions::typing::automated_keys::AutomatedKeys;
use kangentic_pty_sessions::typing::safe_point::{QuickSafePoint, quick_safe_point};
use kangentic_shared_types::OrUnknown;
use kangentic_transition_engine_session_startup::{
    ListedSession, StartedSession, StartupSessions, SuspendedPlaceholder,
};

/// The sessions of this thread. A copy is the same one.
#[derive(Clone)]
pub struct LiveSessions {
    pub terminals: AppTerminals,
    pub agents: BridgedAgents,
    pub keys: Rc<AutomatedKeys>,
    pub own_calls: OwnCalls,
}

impl LiveSessions {
    const fn manager(&self) -> &Rc<SessionManager> {
        &self.terminals.0
    }
}

fn activity_of(manager: &SessionManager, session_id: &str) -> Option<ActivityState> {
    manager.shown_activity(session_id)
}

impl SessionTurns for LiveSessions {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        activity_of(self.manager(), session_id)
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.manager()
            .telemetry()
            .is_turn_held_by_background_work(session_id)
    }
}

impl Sessions for LiveSessions {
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

impl SessionEnds for LiveSessions {
    fn kill(&self, session_id: &str) -> Result<(), Caught> {
        self.manager().kill(session_id);
        Ok(())
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.manager().await_exit(session_id).map(Ok).boxed_local()
    }

    fn remove(&self, session_id: &str) -> Result<(), Caught> {
        self.manager().remove(session_id);
        Ok(())
    }
}

impl StartSessions for LiveSessions {
    fn shell(&self) -> LocalBoxFuture<'_, Result<String, Caught>> {
        self.manager().shell().map(Ok).boxed_local()
    }

    fn spawn(&self, start: AgentStart) -> LocalBoxFuture<'_, Result<SessionStatus, Caught>> {
        let agent = start.request.agent;
        let started = self.manager().spawn(StartInput {
            input: start.request.input,
            agent: agent.map(|agent| (self.agents.as_session_agent())(agent)),
            rebuild_command: start.rebuild.map(|rebuild| -> RebuildCommand {
                Rc::new(move |settings: &CommandSettings| {
                    rebuild(settings.model.as_deref(), settings.effort.as_deref())
                })
            }),
        });
        Box::pin(async move {
            let session = started.await.map_err(Caught::from)?;
            Ok(session.status)
        })
    }

    fn mark_idle(&self, session_id: &str) {
        self.manager()
            .telemetry()
            .mark_idle_authoritative(session_id);
    }

    fn reported_transcript_path(&self, session_id: &str) -> Option<String> {
        self.manager().agent_reported_transcript_path(session_id)
    }

    fn reannounce_open_turn(&self, session_id: &str) {
        self.manager().reannounce_open_turn(session_id);
    }

    fn is_hidden_until_adopted(&self, session_id: &str) -> bool {
        self.manager().is_hidden(session_id)
    }

    fn await_alt_screen<'a>(
        &'a self,
        session_id: &'a str,
        wait: Duration,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, bool> {
        let shown = self
            .manager()
            .await_alt_screen(session_id, wait, Some(signal.clone()));
        shown.boxed_local()
    }

    fn adopt(&self, session_id: &str) -> bool {
        self.manager().adopt_session(session_id)
    }

    fn agent_session_id(&self, session_id: &str) -> Option<String> {
        self.manager()
            .sessions()
            .session(session_id)?
            .agent_session_id
    }

    fn has_free_agent_slot(&self) -> bool {
        self.manager().free_agent_slots() > 0.0
    }

    fn has_session_for_task(&self, task_id: &str) -> bool {
        self.manager().sessions().has_session_for_task(task_id)
    }

    fn column_blocks(&self, task_id: &str, project_id: &str) -> bool {
        self.manager().column_blocks(&GatedInput {
            task_id,
            project_id,
            transient: false,
            workflow_id: None,
            shell_for: None,
            design_agent_for: None,
        })
    }
}

const fn caller(caller: ReapCaller) -> TaskReapCaller {
    match caller {
        ReapCaller::DoneMove => TaskReapCaller::DoneMove,
        ReapCaller::TaskCleanup => TaskReapCaller::TaskCleanup,
        ReapCaller::McpDelete => TaskReapCaller::McpDelete,
        ReapCaller::ProjectDelete => TaskReapCaller::ProjectDelete,
        ReapCaller::StartupSweep => TaskReapCaller::StartupSweep,
        ReapCaller::CommandTerminal => TaskReapCaller::CommandTerminal,
        ReapCaller::LostCommandTerminal => TaskReapCaller::LostCommandTerminal,
        ReapCaller::LeftoverList => TaskReapCaller::LeftoverList,
    }
}

impl ColumnSlots for LiveSessions {
    fn blocks(&self, project_id: &str, task_id: &str) -> bool {
        StartSessions::column_blocks(self, task_id, project_id)
    }

    fn holders(&self) -> Vec<ColumnHolder> {
        self.manager().column_holders()
    }

    fn claims(&self, project_id: &str) -> HashSet<String> {
        self.manager()
            .column_claims(project_id)
            .into_iter()
            .collect()
    }

    fn queued(&self) -> Vec<QueuedStart> {
        let queued = self.manager().queued_inputs().into_iter();
        let starts = queued.map(|input| QueuedStart {
            column_exempt: is_column_exempt(&GatedInput::from(&input)),
            id: input.id.unwrap_or_default(),
            project_id: input.project_id,
            task_id: input.task_id,
        });
        starts.collect()
    }
}

impl AgentSlotSessions for LiveSessions {
    fn slots_in_use(&self) -> usize {
        self.manager().agent_slots_in_use()
    }

    fn queued(&self) -> usize {
        self.manager().queued_count()
    }

    fn work_turn_started_at(&self, session_id: &str) -> Option<i64> {
        let started = self.manager().work_turn_started_at(session_id)?;
        #[expect(clippy::cast_possible_truncation, reason = "a time in milliseconds")]
        Some(started.get() as i64)
    }

    fn drain_queue(&self) {
        self.manager().drain_queue();
    }
}

impl StoppedTasks for LiveSessions {
    fn set_stopped(&self, task_id: &str, stop: Option<TaskStop>) {
        let stop = stop.map(|stop| match stop {
            TaskStop::Turn => manager::TaskStop::Turn,
            TaskStop::Visit => manager::TaskStop::Visit,
        });
        self.manager().set_task_stopped(task_id, stop);
    }
}

/// Keeps back what a failed reap reports, until the later one is over.
pub struct HeldReport(pub Rc<TaskReapReportHold>);

impl ReapReportHold for HeldReport {
    fn settle(&self, outcome: LaterReapOutcome) {
        self.0.settle(outcome_for_report(outcome));
    }
}

const fn outcome_for_report(outcome: LaterReapOutcome) -> task_reap::LaterReapOutcome {
    match outcome {
        LaterReapOutcome::Failed => task_reap::LaterReapOutcome::Failed,
        LaterReapOutcome::Done => task_reap::LaterReapOutcome::Done,
        LaterReapOutcome::Skipped => task_reap::LaterReapOutcome::Skipped,
        LaterReapOutcome::NoneDue => task_reap::LaterReapOutcome::NoneDue,
    }
}

impl TaskSessions for LiveSessions {
    fn remove_by_task_id(
        &self,
        task_id: &str,
        keep_shell_panes: bool,
    ) -> LocalBoxFuture<'static, ()> {
        self.manager()
            .remove_by_task_id(task_id, keep_shell_panes)
            .boxed_local()
    }

    fn reap_task_processes(
        &self,
        request: ReapRequest,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>> {
        let tasks = request.tasks.into_iter().map(|task| TaskOfReap {
            id: task.id,
            worktree_path: task.worktree_path,
        });
        let (late, incomplete) = (request.on_late, request.on_incomplete);
        // The core makes no other kind of hold.
        let held = request.report_hold.and_then(|hold| {
            let hold: Rc<dyn Any> = hold;
            hold.downcast::<HeldReport>().ok()
        });
        let options = ReapOptions {
            stop: request.stop,
            on_late_entries: Some(Rc::new(move |entries| late(&entries))),
            on_incomplete: Some(Box::new(move || incomplete())),
            wsl_distros: request.wsl_distros,
            caller: caller(request.caller),
            report_hold: held.map(|held| Rc::clone(&held.0)),
        };
        self.manager()
            .reap_task_processes(request.project_path.as_deref(), tasks.collect(), options)
            .map(Ok)
            .boxed_local()
    }

    fn check_reported_processes(
        &self,
        processes: Vec<ProcessIdentity>,
    ) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        let processes = processes
            .into_iter()
            .map(|process| protocol::ProcessIdentity {
                pid: process.pid,
                start_key: process.start_key,
            });
        self.manager().check_reported_processes(processes.collect())
    }
}

type Work<'a, T> = LocalBoxFuture<'a, Result<T, WorkflowError>>;

impl workflows::Sessions for LiveSessions {
    fn list(&self) -> Vec<Session> {
        self.manager().list_sessions()
    }

    fn current_work_serial(&self, session_id: &str) -> Option<f64> {
        self.manager()
            .telemetry()
            .work_serial(session_id)
            .map(f64::from)
    }

    fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
        self.manager().find_live_session_by_task_id(task_id)
    }

    fn has_live_or_starting(&self, task_id: &str) -> bool {
        self.manager().has_live_or_starting_session(task_id)
    }

    fn is_blocked_for_automated_keys(&self, session_id: &str) -> bool {
        self.manager().automated_keys_blocker(session_id).is_some()
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        self.manager().sessions().session(session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.manager().sessions().session_agent_name(session_id)
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.manager().cli_target(session_id)
    }

    fn reported_transcript_path(&self, session_id: &str) -> Option<String> {
        self.manager()
            .telemetry()
            .reported_transcript_path(session_id)
    }

    fn shell(&self) -> Work<'_, String> {
        self.manager().shell().map(Ok).boxed_local()
    }

    fn spawn(&self, input: SpawnSessionInput) -> Work<'_, Session> {
        let agent = input
            .agent_name
            .as_deref()
            .and_then(|name| self.agents.find(name));
        let agent = agent.map(|agent| (self.agents.as_session_agent())(agent.parser()));
        let started = self.manager().spawn(StartInput {
            agent,
            ..input.into()
        });
        Box::pin(async move {
            started
                .await
                .map_err(|error| WorkflowError::App(error.into()))
        })
    }

    fn suspend<'a>(&'a self, session_id: &'a str) -> Work<'a, ()> {
        self.manager()
            .suspend(session_id, None)
            .map(Ok)
            .boxed_local()
    }

    fn kill(&self, session_id: &str) {
        self.manager().kill(session_id);
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, ()> {
        self.manager().await_exit(session_id).boxed_local()
    }

    fn remove(&self, session_id: &str) {
        self.manager().remove(session_id);
    }

    fn raw_scrollback<'a>(&'a self, session_id: &'a str) -> Work<'a, String> {
        let asked = self.manager().raw_scrollback(session_id, None);
        Box::pin(async move {
            asked
                .await
                .map_err(|error| WorkflowError::App(error.into()))
        })
    }

    fn mark_idle(&self, session_id: &str) {
        self.manager()
            .telemetry()
            .mark_idle_authoritative(session_id);
    }

    fn is_latest_turn(&self, session_id: &str, work_serial: f64) -> bool {
        workflows::Sessions::current_work_serial(self, session_id) == Some(work_serial)
    }

    fn open_work(&self, session_id: &str) -> OpenWork {
        self.manager().telemetry().open_work(session_id)
    }

    fn held_background_shell_ids(&self, session_id: &str) -> Vec<String> {
        self.manager()
            .telemetry()
            .held_background_shell_ids(session_id)
    }

    fn current_turn_anchor(&self, session_id: &str) -> Option<TranscriptAnchor> {
        self.manager().current_turn_anchor(session_id)
    }

    fn pending_draft(&self, session_id: &str) -> Option<String> {
        self.manager().pending_draft(session_id)
    }

    fn last_user_input_at(&self, session_id: &str) -> Option<f64> {
        self.manager().last_user_input_at(session_id)
    }

    fn reports_background_commands(&self, session_id: &str) -> bool {
        self.manager().reports_background_commands(session_id)
    }

    fn background_shell_output_bytes<'a>(
        &'a self,
        session_id: &'a str,
        shell_id: &'a str,
    ) -> LocalBoxFuture<'a, Option<f64>> {
        let bytes = self
            .manager()
            .background_shell_output_bytes(session_id, shell_id);
        #[expect(
            clippy::cast_precision_loss,
            reason = "Node gives the same rounded number"
        )]
        bytes
            .map(|bytes| bytes.map(|bytes| bytes as f64))
            .boxed_local()
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.manager().activity_reason(session_id)
    }

    fn write(&self, session_id: &str, keys: &str) {
        self.manager().write(session_id, keys, WriteOrigin::System);
    }

    fn signal_user_interrupt(&self, session_id: &str) {
        self.manager().telemetry().notify_user_interrupt(session_id);
    }

    fn is_in_own_call(&self, session_id: &str) -> bool {
        self.own_calls.is_in_own_call(session_id)
    }

    fn refuses_automated_keys(&self, session_id: &str, source: &str) -> bool {
        let sessions: &SessionManager = self.manager();
        self.keys.refusal(sessions, session_id, source).is_some()
    }

    fn free_agent_slots(&self) -> f64 {
        self.manager().free_agent_slots()
    }

    fn column_claims(&self, project_id: &str) -> HashSet<String> {
        self.manager()
            .column_claims(project_id)
            .into_iter()
            .collect()
    }
}

/// The sessions for a part with threads of its own. Once the sessions are gone it answers as if there were none.
#[derive(Clone)]
pub struct SessionsAfar(pub AppThread<SessionManager>);

impl SessionsAfar {
    pub fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Rc<SessionManager>) -> T + Send + 'static,
    ) -> Option<T> {
        self.0.ask(work)
    }

    pub fn of<T: Send + 'static>(
        &self,
        id: &str,
        work: impl FnOnce(&Rc<SessionManager>, &str) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let id = id.to_owned();
        self.ask(move |manager| work(manager, &id)).flatten()
    }
}

/// Ends a process through the process of the terminals, and only when it was created at the time the scan read. The
/// worktrees ask from any thread. Once the sessions are gone nothing is ended.
pub fn stop_by_identity<Manager: 'static, Stopped>(
    sessions: AppThread<Manager>,
    stop: fn(&Manager, u32, i64) -> Stopped,
) -> IdentityTreeStop
where
    Stopped: Future<Output = LeftoverStopOutcome> + 'static,
{
    Arc::new(move |target| {
        let (tell, told) = oneshot::channel();
        sessions.tell(move |manager| {
            let stopped = stop(manager, target.pid, target.started_at_ms);
            tokio::task::spawn_local(async move {
                // Nobody waits any more when this fails.
                let _ = tell.send(stopped.await);
            });
        });
        Box::pin(async move { told.await.map_err(|error| Arc::new(error) as Cause) })
    })
}

impl SessionTurns for SessionsAfar {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.of(session_id, |manager, id| activity_of(manager, id))
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        let held = self.of(session_id, |manager, id| {
            Some(manager.telemetry().is_turn_held_by_background_work(id))
        });
        held.unwrap_or_default()
    }
}

impl GitActionSessions for SessionsAfar {
    fn list(&self) -> Vec<Session> {
        self.ask(|manager| manager.list_sessions())
            .unwrap_or_default()
    }

    fn command_cwd(&self, session_id: &str) -> Option<String> {
        self.of(session_id, |manager, id| manager.command_cwd(id))
    }

    fn live_session_of_task(&self, task_id: &str) -> Option<String> {
        self.of(task_id, |manager, id| {
            Some(manager.find_live_session_by_task_id(id)?.id)
        })
    }

    fn has_live_session_in(&self, directory: &str) -> bool {
        let occupied = self.of(directory, |manager, directory| {
            let sessions = AppTerminals(Rc::clone(manager));
            find_live_session_in_directory(&sessions, Platform::current(), directory, None)
        });
        occupied.is_some()
    }
}

#[async_trait]
impl kangentic_app_traits::Sessions for SessionsAfar {
    fn get(&self, session_id: &str) -> Option<Session> {
        self.of(session_id, |manager, id| manager.sessions().session(id))
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.of(session_id, |manager, id| {
            manager.sessions().session_agent_name(id)
        })
    }

    fn project_id(&self, session_id: &str) -> Option<String> {
        self.of(session_id, |manager, id| {
            manager.sessions().session_project_id(id)
        })
    }

    fn task_id(&self, session_id: &str) -> Option<String> {
        self.of(session_id, |manager, id| {
            manager.sessions().session_task_id(id)
        })
    }

    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.of(session_id, |manager, id| manager.design_agent_for(id))
    }

    async fn raw_scrollback(
        &self,
        session_id: &str,
        tail_chars: Option<usize>,
    ) -> Result<String, PartError> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        let id = session_id.to_owned();
        self.0.tell(move |manager| {
            #[expect(clippy::cast_precision_loss, reason = "a length far below 2^53")]
            let tail = tail_chars.map(|count| Number::new(count as f64));
            let asked = manager.raw_scrollback(&id, tail);
            tokio::task::spawn_local(async move {
                let read = asked.await.map_err(|error| {
                    let error: &(dyn std::error::Error + 'static) = &error;
                    PartError::from(kangentic_ipc_handlers::register_all::messages::caught(
                        error,
                    ))
                });
                // Nobody waits any more when this fails.
                let _ = answer.send(read);
            });
        });
        answered.await.unwrap_or_else(|_| Ok(String::new()))
    }
}

impl IndexedSessions for SessionsAfar {
    fn session(&self, session_id: &str) -> Option<IndexedSession> {
        self.of(session_id, |manager, id| {
            let session = manager.sessions().session(id)?;
            Some(IndexedSession {
                transient: session.transient.unwrap_or_default(),
                workflow_id: session.workflow_id.flatten(),
            })
        })
    }

    fn project_id_of(&self, session_id: &str) -> Option<String> {
        self.of(session_id, |manager, id| {
            manager.sessions().session_project_id(id)
        })
    }

    fn remote_transcript_settled(&self, session_id: &str) -> Option<Later<()>> {
        let (settle, settled) = tokio::sync::oneshot::channel::<()>();
        self.of(session_id, |manager, id| {
            let waiting = manager.remote_transcript_settled(id)?;
            tokio::task::spawn_local(async move {
                waiting.await;
                // Nobody waits any more when this fails.
                let _ = settle.send(());
            });
            Some(())
        })?;
        Some(Box::pin(async move {
            // The sessions are gone when it is let go of, and then there is nothing to wait for.
            let _ = settled.await;
        }))
    }

    fn listen(&self, listener: SessionListener) {
        self.0.tell(move |manager| {
            for kind in [
                EventKind::Exit,
                EventKind::SessionChanged,
                EventKind::Activity,
            ] {
                let listener = SessionListener::clone(&listener);
                let listening = manager.events().on(kind, move |event| match event {
                    ManagerEvent::Exit { session_id, .. } => {
                        listener(SessionNews::Exited { session_id })
                    }
                    ManagerEvent::SessionChanged {
                        session_id,
                        session,
                    } => listener(SessionNews::Changed {
                        session_id,
                        status: session.status,
                    }),
                    ManagerEvent::Activity {
                        session_id,
                        activity,
                        ..
                    } => listener(SessionNews::Activity {
                        session_id,
                        activity: *activity,
                    }),
                    _ => {}
                });
                // The index listens for as long as the sessions are there.
                std::mem::forget(listening);
            }
        });
    }
}

#[async_trait]
impl UsersShell for SessionsAfar {
    async fn shell(&self) -> Result<String, BoardError> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        self.0.tell(move |manager| {
            let shell = manager.shell();
            tokio::task::spawn_local(async move {
                // Nobody waits any more when this fails.
                let _ = answer.send(shell.await);
            });
        });
        answered
            .await
            .map_err(|error| BoardError::Other(error.to_string()))
    }
}

impl StartupSessions for LiveSessions {
    fn sessions(&self) -> Vec<ListedSession> {
        let listed = self.terminals.0.list_sessions().into_iter();
        let listed = listed.map(|session| ListedSession {
            id: session.id,
            task_id: session.task_id,
            status: session.status,
        });
        listed.collect()
    }

    fn has_session_for_task(&self, task_id: &str) -> bool {
        self.terminals.0.sessions().has_session_for_task(task_id)
    }

    fn has_live_session(&self, task_id: &str) -> bool {
        self.terminals
            .0
            .find_live_session_by_task_id(task_id)
            .is_some()
    }

    fn shell(&self) -> LocalBoxFuture<'_, Result<String, Caught>> {
        self.terminals.0.shell().map(Ok).boxed_local()
    }

    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'_, Result<StartedSession, Caught>> {
        let SpawnRequest { input, agent } = request;
        let started = self.terminals.0.spawn(StartInput {
            agent: agent.map(|agent| (self.agents.as_session_agent())(agent)),
            ..input.into()
        });
        Box::pin(async move {
            let Session { id, status, .. } = started.await.map_err(Caught::from)?;
            Ok(StartedSession { id, status })
        })
    }

    fn register_suspended_placeholder(
        &self,
        placeholder: SuspendedPlaceholder,
    ) -> Result<(), Caught> {
        // The app itself writes both reasons, so each is one it knows.
        self.terminals
            .0
            .register_suspended_placeholder(SuspendedPlaceholderInput {
                task_id: placeholder.task_id,
                project_id: placeholder.project_id,
                cwd: placeholder.cwd,
                start_blocked_reason: placeholder
                    .start_blocked_reason
                    .as_ref()
                    .and_then(OrUnknown::known),
                suspended_by: placeholder.suspended_by.as_ref().and_then(OrUnknown::known),
            });
        Ok(())
    }

    fn reannounce_open_turn(&self, session_id: &str) -> Result<(), Caught> {
        self.terminals.0.reannounce_open_turn(session_id);
        Ok(())
    }
}

impl HostedSessions for LiveSessions {
    fn live_on_host(&self, host_id: &str) -> Vec<String> {
        let routes = self
            .terminals
            .0
            .host()
            .live_remote_ptys(host_id)
            .into_iter();
        routes.map(|route| route.session_id).collect()
    }

    fn is_idle_at_safe_point(&self, session_id: &str) -> bool {
        quick_safe_point(&*self.terminals.0, session_id) == Some(QuickSafePoint::Idle)
    }

    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        let draft = self.terminals.0.read_pending_draft(session_id);
        Box::pin(async move { Ok(draft.await) })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use kangentic_app_traits::Sessions as _;
    use kangentic_git_core::process::zombie_reaper::StopTarget;
    use kangentic_ipc_session_handlers::app_thread::app_thread;
    use tokio::task::LocalSet;

    use super::*;

    /// What it was asked to end.
    type Asked = RefCell<Vec<(u32, i64)>>;

    fn stop(
        asked: &Asked,
        pid: u32,
        started_at_ms: i64,
    ) -> impl Future<Output = LeftoverStopOutcome> + use<> {
        asked.borrow_mut().push((pid, started_at_ms));
        async {
            // The process of the terminals takes its time.
            tokio::task::yield_now().await;
            LeftoverStopOutcome::Ended
        }
    }

    const TARGET: StopTarget = StopTarget {
        pid: 7,
        started_at_ms: 1_700_000_000_123,
    };

    #[tokio::test]
    async fn a_worktrees_process_is_stopped_by_its_number_and_its_time_from_any_thread() {
        let (sessions, jobs) = app_thread::<Asked>();
        let stop = stop_by_identity(sessions, stop);
        let asked = Rc::new(Asked::default());
        let work = LocalSet::new();
        work.spawn_local(jobs.serve(&asked));
        let answers = work.run_until(async {
            let elsewhere = tokio::task::spawn_blocking({
                let stop = Arc::clone(&stop);
                move || stop(TARGET)
            });
            let elsewhere = elsewhere.await.unwrap().await;
            (elsewhere, stop(TARGET).await)
        });
        let (elsewhere, here) = answers.await;
        assert_eq!(elsewhere.unwrap(), LeftoverStopOutcome::Ended);
        assert_eq!(here.unwrap(), LeftoverStopOutcome::Ended);
        assert_eq!(*asked.borrow(), [(TARGET.pid, TARGET.started_at_ms); 2]);
    }

    #[tokio::test]
    async fn nothing_is_stopped_once_the_sessions_are_gone() {
        let (sessions, jobs) = app_thread::<Asked>();
        drop(jobs);
        assert!(stop_by_identity(sessions, stop)(TARGET).await.is_err());
    }

    /// Whoever asks from another thread must not wait for sessions that the end of the app took away.
    #[tokio::test]
    async fn sessions_that_are_gone_have_no_text_and_nothing_to_wait_for() {
        let gone = SessionsAfar(app_thread().0);
        assert_eq!(gone.raw_scrollback("s", Some(100)).await.unwrap(), "");
        assert!(gone.remote_transcript_settled("s").is_none());
    }

    /// Nobody may take a session that is gone for one that works or holds a folder.
    #[test]
    fn sessions_that_are_gone_work_on_nothing_and_are_in_no_folder() {
        let gone = SessionsAfar(app_thread().0);
        assert_eq!(gone.activity("s"), None);
        assert!(!gone.is_turn_held_by_background_work("s"));
        assert!(GitActionSessions::list(&gone).is_empty());
        assert_eq!(gone.command_cwd("s"), None);
        assert_eq!(gone.live_session_of_task("t"), None);
        assert!(!gone.has_live_session_in("/work"));
        assert_eq!(kangentic_app_traits::Sessions::get(&gone, "s"), None);
        let named = [
            gone.agent_name("s"),
            gone.project_id("s"),
            gone.task_id("s"),
            gone.design_agent_for("s"),
            gone.project_id_of("s"),
        ];
        assert!(named.iter().all(Option::is_none), "{named:?}");
        assert!(IndexedSessions::session(&gone, "s").is_none());
    }

    /// The report of a clean-up that failed says who asked for it, in the words of `TaskReapCaller`.
    #[test]
    fn a_report_of_a_clean_up_names_who_asked_and_what_came_later() {
        for (asked, word) in [
            (ReapCaller::DoneMove, "done_move"),
            (ReapCaller::TaskCleanup, "task_cleanup"),
            (ReapCaller::McpDelete, "mcp_delete"),
            (ReapCaller::ProjectDelete, "project_delete"),
            (ReapCaller::StartupSweep, "startup_sweep"),
            (ReapCaller::CommandTerminal, "command_terminal"),
            (ReapCaller::LostCommandTerminal, "lost_command_terminal"),
            (ReapCaller::LeftoverList, "leftover_list"),
        ] {
            assert_eq!(caller(asked).as_str(), word);
        }
        for (outcome, word) in [
            (LaterReapOutcome::Failed, "failed"),
            (LaterReapOutcome::Done, "done"),
            (LaterReapOutcome::Skipped, "skipped"),
            (LaterReapOutcome::NoneDue, "none_due"),
        ] {
            assert_eq!(outcome_for_report(outcome).as_str(), word);
        }
    }
}
