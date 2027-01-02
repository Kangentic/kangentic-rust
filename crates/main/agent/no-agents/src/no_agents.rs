//! What is true of a core that runs no session and no agent, for the parts that ask about sessions.
//!
//! `agent_parts.rs` names each part. Where agents start, `live.rs` answers for most of them.

use indexmap::IndexMap;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_ipc_handlers::app::RestartedSessions;
use kangentic_ipc_handlers::board::{AutomationReruns, PlanApprovals};
use kangentic_ipc_handlers::sessions::auto_spawn_reconcile::{
    PlannedSpawn, TaskStarts, TypedMessages,
};
use kangentic_ipc_handlers::sessions::session_metrics::{
    MeteredSessions, TranscriptAgents, TranscriptReads,
};
use kangentic_ipc_handlers::sessions::session_reconcile::{ResumeRequest, Resumes};
use kangentic_ipc_session_handlers::task_parts::TaskAgents;
use kangentic_ipc_session_handlers::usage_stats::LiveUsage;
use kangentic_ipc_task_handlers::app::SessionManager;
use kangentic_ipc_task_handlers::projects::{
    AgentPasses, HostedTerminal, HostedTerminals, ProjectAutoSpawn, ProjectResume, ProjectSessions,
    TerminalRestores,
};
use kangentic_ipc_task_handlers::task_move::outside::{Keystrokes, MoveSessions};
use kangentic_ipc_task_lifecycle::app as services;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::{
    DesignAgentEnds, ReapRequest, TaskSessions, TerminalStops,
};
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::{
    BackgroundMessages, OnMessageOutcome,
};
use kangentic_ipc_task_lifecycle::tasks::task_windows::TaskBrowsers;
use kangentic_pty_lifecycle::terminal_submit::InjectionCommand;
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_pty_sessions::manager::CommandSettings;
use kangentic_shared_types::{
    AutomationRunAgainResult, ConversationExpiredNotice, LaunchStartPath, Number, PerToolStat,
    Project, SessionUsage, StoredCliTarget, SuspendedBy,
};
use kangentic_transition_engine::cleanup::cleanup_outside::SessionEnds;
use kangentic_transition_engine::main_thread::Listening;
use kangentic_transition_engine::messages::injection_plan::EffortReports;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport as CommandReport, ReportOutcome, ScheduleKeystrokesOptions,
};
use kangentic_transition_engine::messages::turn_completion::{self, TurnSessions};
use kangentic_transition_engine::sessions::session_lifecycle::BrowserHolds;
use kangentic_transition_engine::spawn::column_capacity::ColumnHolder;
use kangentic_transition_engine::transition_engine::{SpawnOutcome, StartError};
use kangentic_transition_engine_session_startup::FirstAgent;
use std::collections::HashSet;
use std::error::Error;
use std::rc::Rc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::{MOVE_MESSAGE_MAX_CHARS, agent_can_run};
use kangentic_agent_core::project_context::{AgentSlotSessions, Approvals};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_agent_launch::running_work::{ApprovalDeed, ApprovalTask, OwnerApproval};
use kangentic_app_traits::PartError;
use kangentic_automations::AbortSignal;
use kangentic_automations::app::{
    AnswerAgent, AnswerAgents, BackgroundAccounts, BackgroundRunAccount, Failure, InjectionOutcome,
    InjectionReport, PasteErrors, StoppedTasks, TaskStop,
};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, CommentHost, KeyScheduler, KeysIdle, MessageRules, OnReport,
    PasteOptions, PromptVariables, TerminalPaste, TurnCompletion, TurnWait, TurnWaits,
};
use kangentic_boards_shared::error::BoardError;
use kangentic_config::outside::Later;
use kangentic_ipc_handlers::browser::PaneSessions;
use kangentic_ipc_task_handlers::leftover_processes::{OnLateOutcome, ReportedProcesses};
use kangentic_monitor::{ManagedSession, MonitorSessions, SessionSignal};
use kangentic_pr::git_actions::action_target::GitActionSessions;
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_pty_sessions::typing::slash_command::is_slash_command;
use kangentic_retrieval_index::retrieval_service::{
    IndexedSession, IndexedSessions, SessionListener,
};
use kangentic_shared_types::{ActivityReason, LeftoverStopOutcome, SessionEvent};
use kangentic_shared_types::{ActivityState, Session, SessionRecord, SwimlaneRole, Task};
use kangentic_transition_engine::spawn::spawn_intent::is_resume_eligible;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

/// What somebody reads who writes to an agent all the same.
pub const NO_SESSION: &str = "The core runs no agents yet";

/// `PAINT_GIVE_UP_MS`
const PAINT_GIVE_UP_MS: f64 = 120_000.0;

/// See the module.
#[derive(Clone)]
pub struct NoAgents;

impl AgentSessions for NoAgents {
    fn get(&self, _session_id: &str) -> Option<Session> {
        None
    }

    fn find_live_by_task(&self, _task_id: &str) -> Option<Session> {
        None
    }

    fn is_writable(&self, _session_id: &str) -> bool {
        false
    }

    fn is_agent_starting(&self, _session_id: &str) -> bool {
        false
    }

    fn agent_name(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn command_folder(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn queues_paste_mid_turn(&self, _session_id: &str) -> bool {
        false
    }

    fn is_in_bracketed_paste_mode(&self, _session_id: &str) -> bool {
        false
    }

    fn agent_launched(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        Box::pin(async { false })
    }

    fn agent_ready(&self, _session_id: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(async { false })
    }

    fn input_ready(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        Box::pin(async { false })
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        Box::pin(async { Ok(None) })
    }

    fn current_turn_anchor(&self, _session_id: &str) -> Option<TranscriptAnchor> {
        None
    }
}

impl TurnWaits for NoAgents {
    fn completion(&self, _: &str, _: TurnWait) -> LocalBoxFuture<'static, TurnCompletion> {
        Box::pin(async { TurnCompletion::Exited })
    }

    fn paint_give_up_ms(&self) -> f64 {
        PAINT_GIVE_UP_MS
    }
}

impl KeyScheduler for NoAgents {
    fn schedule(&self, message: AgentMessage, on_outcome: OnReport) {
        on_outcome(&InjectionReport {
            session_id: message.session_id,
            outcome: InjectionOutcome::Failed,
            reason: Some(NO_SESSION.to_owned()),
            may_have_reached_agent: false,
        });
    }

    fn deliver(
        &self,
        _: AgentMessage,
        _: &AbortSignal,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Err(NO_SESSION.into()) })
    }

    fn has_pending(&self, _task_id: &str) -> bool {
        false
    }

    fn idle(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, KeysIdle> {
        Box::pin(async { KeysIdle::Idle })
    }
}

impl TerminalPaste for NoAgents {
    fn submit(
        &self,
        _: &str,
        _: &str,
        _: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Err(NO_SESSION.into()) })
    }
}

/// Asked only once there is an agent to paste to. The files of one that is told of a long diff come with the sessions.
impl CommentHost for NoAgents {
    fn is_remote_project(&self, _project_path: &str) -> bool {
        false
    }

    fn paste_verifier(&self, _agent_name: &str) -> Option<CommandVerifier> {
        None
    }

    fn capture_folder(&self, _project_path: &str, _session_id: &str) -> Result<String, Failure> {
        Err(NO_SESSION.into())
    }

    fn path_for_agent(&self, _agent_folder: &str, file: &str) -> String {
        file.to_owned()
    }

    fn write_capture(
        &self,
        _file: &str,
        _text: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Err(NO_SESSION.into()) })
    }

    fn remove_capture(&self, _file: &str) -> LocalBoxFuture<'static, ()> {
        Box::pin(async {})
    }

    fn random_suffix(&self) -> String {
        String::new()
    }
}

impl PasteErrors for NoAgents {
    fn user_facing_detail(&self, _error: &(dyn Error + 'static)) -> Option<String> {
        None
    }

    fn wrote_nothing(&self, _error: &(dyn Error + 'static)) -> bool {
        true
    }

    fn reached_permission_prompt(&self, _error: &(dyn Error + 'static)) -> bool {
        false
    }

    fn sender_message(&self, _error: &(dyn Error + 'static)) -> Option<String> {
        None
    }
}

/// These rules ask no session.
impl MessageRules for NoAgents {
    fn is_slash_command(&self, message: &str) -> bool {
        is_slash_command(message)
    }

    fn longest_message(&self) -> usize {
        MOVE_MESSAGE_MAX_CHARS
    }

    fn agent_can_run(&self, task: &Task, role: Option<SwimlaneRole>) -> bool {
        agent_can_run(task, role)
    }

    fn can_resume(&self, record: Option<&SessionRecord>) -> bool {
        is_resume_eligible(record)
    }
}

impl PromptVariables for NoAgents {
    fn for_task(&self, _project_id: &str, _task: &Task) -> Result<TemplateVars, Failure> {
        Err(NO_SESSION.into())
    }
}

/// No agent is installed as far as the core knows, because finding one starts its program.
impl AnswerAgents for NoAgents {
    fn list(&self) -> Vec<Rc<dyn AnswerAgent>> {
        Vec::new()
    }
}

impl BackgroundAccounts for NoAgents {
    fn for_run<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Option<BackgroundRunAccount>> {
        Box::pin(async { None })
    }

    fn check_plan_after_failed_run(&self, _account_id: &str) {}
}

impl SessionTurns for NoAgents {
    fn activity(&self, _session_id: &str) -> Option<ActivityState> {
        None
    }

    fn is_turn_held_by_background_work(&self, _session_id: &str) -> bool {
        false
    }
}

impl GitActionSessions for NoAgents {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn command_cwd(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn live_session_of_task(&self, _task_id: &str) -> Option<String> {
        None
    }

    fn has_live_session_in(&self, _directory: &str) -> bool {
        false
    }
}

#[async_trait]
impl kangentic_app_traits::Sessions for NoAgents {
    fn get(&self, _session_id: &str) -> Option<Session> {
        None
    }

    fn agent_name(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn project_id(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn task_id(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn design_agent_for(&self, _session_id: &str) -> Option<String> {
        None
    }

    async fn raw_scrollback(&self, _: &str, _: Option<usize>) -> Result<String, PartError> {
        Ok(String::new())
    }
}

/// No session writes a conversation that the index has to read.
impl IndexedSessions for NoAgents {
    fn session(&self, _session_id: &str) -> Option<IndexedSession> {
        None
    }

    fn project_id_of(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn remote_transcript_settled(&self, _session_id: &str) -> Option<Later<()>> {
        None
    }

    fn listen(&self, _listener: SessionListener) {}
}

fn no_session() -> Caught {
    Caught::named("Error", NO_SESSION)
}

impl services::Sessions for NoAgents {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn get(&self, _session_id: &str) -> Option<Session> {
        None
    }

    fn agent_name(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn cli_target(&self, _session_id: &str) -> Option<StoredCliTarget> {
        None
    }

    fn home_account_id(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn path_context(&self, _session_id: &str) -> Option<services::SessionPathContext> {
        None
    }

    fn reported_plan_mode(&self, _session_id: &str) -> Option<bool> {
        None
    }

    fn end_command_terminal(&self, _session_id: &str) {}

    fn end_shell_pane(&self, _session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }
}

impl EffortReports for NoAgents {
    fn usage(&self, _session_id: &str) -> Option<SessionUsage> {
        None
    }

    fn first_reported_effort(&self, _session_id: &str) -> Option<String> {
        None
    }
}

impl MeteredSessions for NoAgents {
    fn tool_call_count(&self, _session_id: &str) -> Number {
        Number::ZERO
    }

    fn tool_breakdown(&self, _session_id: &str) -> Vec<PerToolStat> {
        Vec::new()
    }

    fn compaction_count(&self, _session_id: &str) -> Number {
        Number::ZERO
    }

    fn remote_transcript_settled(&self, _session_id: &str) -> Option<LocalBoxFuture<'static, ()>> {
        None
    }
}

impl RestartedSessions for NoAgents {
    fn live_of_task(&self, _task_id: &str) -> Option<Session> {
        None
    }

    fn suspend(
        &self,
        _: &str,
        _: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn hold_column_slot(&self, _project_id: &str, _task_id: &str) -> Box<dyn FnOnce()> {
        Box::new(|| {})
    }

    fn mark_idle_authoritative(&self, _session_id: &str) {}

    fn rebuild_queued_command(&self, _session_id: &str, _settings: &CommandSettings) -> bool {
        false
    }

    fn drain_queue(&self) {}
}

/// A session that is not there is ended already, as in the original.
impl SessionEnds for NoAgents {
    fn kill(&self, _session_id: &str) -> Result<(), Caught> {
        Ok(())
    }

    fn await_exit(&self, _session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        Box::pin(async { Ok(()) })
    }

    fn remove(&self, _session_id: &str) -> Result<(), Caught> {
        Ok(())
    }
}

impl SessionManager for NoAgents {
    fn project_id_of(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn suspend(
        &self,
        _: &str,
        _: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn kill(&self, _session_id: &str) -> Result<(), Failure> {
        Ok(())
    }

    fn await_exit(&self, _session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn end_ready_shells(&self, _project_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }
}

impl ProjectSessions for NoAgents {
    fn remove(&self, _session_id: &str) -> Result<(), Failure> {
        Ok(())
    }

    fn remove_of_task(&self, _task_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn close_in_host(&self, _project_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn has_live_or_starting_in_project(&self, _project_id: &str) -> bool {
        false
    }
}

/// An opened project brings no agent back and starts none. Its paused sessions stay paused.
impl AgentPasses for NoAgents {
    fn resume_suspended(
        &self,
        _project: &Project,
        _resume: ProjectResume,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn auto_spawn(
        &self,
        _project: &Project,
        _spawn: ProjectAutoSpawn,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn start_first_agent(
        &self,
        _project_id: &str,
        _agent: FirstAgent,
        _start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn conversation_expired(&self, _notice: ConversationExpiredNotice) {}
}

impl MoveSessions for NoAgents {
    fn drain_queue(&self) {}

    fn kill_by_task(&self, _task_id: &str) -> Result<(), Failure> {
        Ok(())
    }

    fn remove_by_task(&self, _task_id: &str) -> Result<(), Failure> {
        Ok(())
    }
}

impl services::ColumnSlots for NoAgents {
    fn blocks(&self, _project_id: &str, _task_id: &str) -> bool {
        false
    }

    fn holders(&self) -> Vec<ColumnHolder> {
        Vec::new()
    }

    fn claims(&self, _project_id: &str) -> HashSet<String> {
        HashSet::new()
    }

    fn queued(&self) -> Vec<services::QueuedStart> {
        Vec::new()
    }
}

/// The mark is shown on the activity of a session.
impl StoppedTasks for NoAgents {
    fn set_stopped(&self, _task_id: &str, _stop: Option<TaskStop>) {}
}

impl Keystrokes for NoAgents {
    fn cancel(&self, _task_id: &str) {}

    fn schedule(&self, _: &str, _: &str, _: &[InjectionCommand], _: ScheduleKeystrokesOptions) {}
}

impl TurnSessions for NoAgents {
    fn activity(&self, _session_id: &str) -> Option<ActivityState> {
        None
    }

    fn is_turn_held_by_background_work(&self, _session_id: &str) -> bool {
        false
    }

    fn on_activity(&self, _listener: turn_completion::ActivityListener) -> Listening {
        Box::new(())
    }

    fn on_output_seen(&self, _listener: turn_completion::SessionListener) -> Listening {
        Box::new(())
    }

    fn on_exit(&self, _listener: turn_completion::SessionListener) -> Listening {
        Box::new(())
    }
}

impl TaskAgents for NoAgents {
    fn activity(&self, _session_id: &str) -> Option<ActivityState> {
        None
    }

    fn drain_queue(&self) {}
}

/// The Command Terminals of an earlier run stay where they are.
impl TerminalRestores for NoAgents {
    fn claim(&self, _project_id: &str) {}

    fn start(&self, _project_id: &str) {}

    fn skip(&self, _project_id: &str) {}
}

impl HostedTerminals for NoAgents {
    fn list(&self, _project_id: &str) -> Result<Vec<HostedTerminal>, Failure> {
        Ok(Vec::new())
    }

    fn recover(&self, _project: &Project) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }
}

impl TaskSessions for NoAgents {
    fn remove_by_task_id(
        &self,
        _task_id: &str,
        _keep_shell_panes: bool,
    ) -> LocalBoxFuture<'static, ()> {
        Box::pin(async {})
    }

    /// Looks at no process of this computer, and stops none.
    fn reap_task_processes(
        &self,
        _request: ReapRequest,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn check_reported_processes(
        &self,
        processes: Vec<ProcessIdentity>,
    ) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        Box::pin(async move { vec![None; processes.len()] })
    }
}

/// A Stop script starts a program of the user's, so there is none without agents.
impl TerminalStops for NoAgents {
    fn stop_before_reap<'a>(
        &'a self,
        _project_path: Option<&'a str>,
        _tasks: &'a [TerminalStopTask],
        _signal: Option<&'a AbortSignal>,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

impl DesignAgentEnds for NoAgents {
    fn end_for(&self, _: Option<&str>, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }
}

impl services::Agents for NoAgents {
    fn get(&self, _name: &str) -> Option<Rc<dyn services::ServiceAgent>> {
        None
    }

    fn names(&self) -> Vec<String> {
        Vec::new()
    }
}

impl LiveUsage for NoAgents {
    fn sessions(&self) -> Vec<Session> {
        Vec::new()
    }

    fn usage(&self, _project_id: Option<&str>) -> IndexMap<String, SessionUsage> {
        IndexMap::new()
    }

    fn tool_call_count(&self, _session_id: &str) -> Number {
        Number::ZERO
    }

    fn agent_name(&self, _session_id: &str) -> Option<String> {
        None
    }
}

impl TranscriptAgents for NoAgents {
    fn by_name(&self, _name: &str) -> Option<TranscriptReads> {
        None
    }

    fn by_session_type(&self, _session_type: &str) -> Option<TranscriptReads> {
        None
    }
}

impl Resumes for NoAgents {
    fn resume(
        &self,
        _project_id: &str,
        _project_path: &str,
        _request: ResumeRequest,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, StartError>> {
        Box::pin(async { Err(StartError::Failed(no_session())) })
    }
}

impl BackgroundMessages for NoAgents {
    fn send(&self, message: AgentMessage, on_outcome: OnMessageOutcome) {
        let report = CommandReport {
            task_id: message.task_id,
            session_id: message.session_id,
            commands: vec![message.message.clone()],
            outcome: ReportOutcome::Failed,
            unconfirmed_commands: vec![message.message],
            discarded_draft: None,
            interrupted_turn: false,
            escalated: false,
            reason: Some(NO_SESSION.to_owned()),
            text_reached_agent: false,
            reached_permission_prompt: false,
        };
        // Its caller made the outcome itself, and has nobody to give this failure to.
        if let Err(error) = on_outcome(report) {
            tracing::error!("[message] {error}");
        }
    }
}

impl TypedMessages for NoAgents {
    fn cancel(&self, _task_id: &str) {}
}

/// A column that begins to start agents starts none.
impl TaskStarts for NoAgents {
    fn start(&self, _: &str, _: &PlannedSpawn) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }
}

impl PlanApprovals for NoAgents {
    fn refresh(&self, _project_id: Option<&str>) {}
}

impl AutomationReruns for NoAgents {
    fn run(
        &self,
        _project_id: &str,
        _task_id: &str,
        _automation_id: &str,
    ) -> LocalBoxFuture<'static, Result<AutomationRunAgainResult, Failure>> {
        Box::pin(async { Err(NO_SESSION.into()) })
    }
}

impl PaneSessions for NoAgents {
    fn is_agent_starting(&self, _session_id: &str) -> bool {
        false
    }

    fn command_folder(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn project_of(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn has_live_session_for_task(&self, _task_id: &str) -> bool {
        false
    }
}

/// The browser until it is made.
pub struct NoPanes;

impl BrowserHolds for NoPanes {
    fn destroy_lanes(&self, _session_id: &str) -> Result<(), Caught> {
        Ok(())
    }

    fn clear_pane_reasons(&self, _session_id: &str) {}

    fn release_overrides(&self, _session_id: &str) {}
}

impl TaskBrowsers for NoPanes {
    fn forget_agent_control(&self, _project_id: Option<&str>, _task_id: &str) {}

    fn destroy_lanes(&self, _task_id: &str) -> usize {
        0
    }

    fn forget_design_browser(&self, _task_id: &str) -> usize {
        0
    }
}

#[async_trait]
impl MonitorSessions for NoAgents {
    fn list(&self) -> Vec<ManagedSession> {
        Vec::new()
    }

    fn activity(&self, _session_id: &str) -> Option<ActivityState> {
        None
    }

    fn activity_reason(&self, _session_id: &str) -> Option<ActivityReason> {
        None
    }

    fn last_event(&self, _session_id: &str) -> Option<SessionEvent> {
        None
    }

    fn usage(&self, _session_id: &str) -> Option<SessionUsage> {
        None
    }

    async fn output_peek(&self, _session_id: &str) -> Result<Vec<String>, BoardError> {
        Ok(Vec::new())
    }

    fn signals(&self) -> UnboundedReceiver<SessionSignal> {
        unbounded_channel().1
    }
}

/// The core ends no process and looks at none. So a Stop answers that it failed, and nothing is known of the others.
impl ReportedProcesses for NoAgents {
    fn stop(
        &self,
        _process: &ProcessIdentity,
        _on_late: OnLateOutcome,
    ) -> LocalBoxFuture<'static, LeftoverStopOutcome> {
        Box::pin(async { LeftoverStopOutcome::Failed })
    }

    fn check(&self, processes: Vec<ProcessIdentity>) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        Box::pin(async move { vec![None; processes.len()] })
    }
}

impl AgentSlotSessions for NoAgents {
    fn slots_in_use(&self) -> usize {
        0
    }

    fn queued(&self) -> usize {
        0
    }

    fn work_turn_started_at(&self, _session_id: &str) -> Option<i64> {
        None
    }

    fn drain_queue(&self) {}
}

/// The owner's yes is read from a session, and there is none to read.
impl Approvals for NoAgents {
    fn resolve<'a>(
        &'a self,
        _caller_session_id: &'a str,
        _tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, OwnerApproval> {
        Box::pin(async { OwnerApproval::Refused })
    }

    fn resolve_deed<'a>(
        &'a self,
        _caller_session_id: &'a str,
        _deed: &'a ApprovalDeed,
    ) -> LocalBoxFuture<'a, OwnerApproval> {
        Box::pin(async { OwnerApproval::Refused })
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_launch::running_work::{DeedVerb, NamedInQuestion};
    use tokio::sync::mpsc::error::TryRecvError;

    use super::*;

    /// Whoever waits for a sign of an agent hears that none will come.
    #[test]
    fn without_agents_the_signals_of_the_sessions_are_over() {
        let mut signals = MonitorSessions::signals(&NoAgents);
        assert_eq!(signals.try_recv(), Err(TryRecvError::Disconnected));
    }

    /// A deed, such as the move of a started task, needs a yes that only a session can be read for.
    #[tokio::test]
    async fn without_agents_no_deed_gets_a_yes() {
        let deed = ApprovalDeed {
            verb: DeedVerb::Move,
            subject: "task".to_owned(),
            key: "task".to_owned(),
            done_to: NamedInQuestion::Project {
                name: "Notes".to_owned(),
            },
            also_named: Vec::new(),
            question: "Move it?".to_owned(),
        };

        let answer = Approvals::resolve_deed(&NoAgents, "session", &deed).await;

        assert_eq!(answer, OwnerApproval::Refused);
    }
}
