//! What a workflow asks of the agents of its tasks, and of the one that plans it, in a core that runs none,
//! as every core that `may_start.rs` lets start none.

use std::collections::HashSet;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::OpenWork;
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::agent::prompt::agent_reply::AgentReply;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::launch::{FreshAgentSessionId, ShimLaunch, ShimLaunchStrategy};
use kangentic_ipc_handlers::sessions::session_reconcile::SessionReconcile;
use kangentic_ipc_handlers::tasks::task_lifecycle_lock::TaskLifecycleLocks;
use kangentic_shared_types::{
    ActivityReason, AgentDetectionInfo, ExitSequenceStep, OrUnknown, Project, Secret, Session,
    SpawnSessionInput, StoredCliTarget, SuspendedBy, Task,
};
use kangentic_transition_engine::resume::held_pause::is_held_pause_source;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::{
    AccountResume, Accounts, AgentAdapters, AgentCommand, AgentFacts, AgentLogin, AgentMessage,
    BuiltCommand, HistoryOf, HostFileSync, Hosts, LaunchRules, McpConnection, McpServer, Messages,
    OffTaskAgentTurns, PromptLaunch, SpawnCli, Spending,
};
use kangentic_workflows::app::{Deliveries, Sessions};
use kangentic_workflows::engine::engine_app::TaskStarts;
use kangentic_workflows::service::service_app::{Held, PauseOutcome, TaskAgents};
use kangentic_workflows::turn::turn_app::{
    ConditionAnswers, ConditionGap, ConditionGapCause, EndedTaskTurn, HungTurn, Judge,
    MovedMessage, Nudge, Nudges, Replies, StepQuestions, TaskMove, TaskMoves, UndeliveredNudge,
    UnreadReply,
};
use tokio_util::sync::CancellationToken;

use crate::no_agents::{NO_SESSION, NoAgents};

type Result<T> = std::result::Result<T, WorkflowError>;

fn no_agent<T>() -> Result<T> {
    Err(WorkflowError::App(NO_SESSION.into()))
}

fn soon<'a, T: 'a>(answer: T) -> LocalBoxFuture<'a, T> {
    Box::pin(async move { answer })
}

impl Sessions for NoAgents {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn current_work_serial(&self, _session_id: &str) -> Option<f64> {
        None
    }

    fn find_live_by_task(&self, _task_id: &str) -> Option<Session> {
        None
    }

    fn has_live_or_starting(&self, _task_id: &str) -> bool {
        false
    }

    fn is_blocked_for_automated_keys(&self, _session_id: &str) -> bool {
        false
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

    fn reported_transcript_path(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn shell(&self) -> LocalBoxFuture<'_, Result<String>> {
        soon(no_agent())
    }

    fn spawn(&self, _input: SpawnSessionInput) -> LocalBoxFuture<'_, Result<Session>> {
        soon(no_agent())
    }

    fn suspend<'a>(&'a self, _session_id: &'a str) -> LocalBoxFuture<'a, Result<()>> {
        soon(Ok(()))
    }

    fn kill(&self, _session_id: &str) {}

    fn await_exit(&self, _session_id: &str) -> LocalBoxFuture<'static, ()> {
        soon(())
    }

    fn remove(&self, _session_id: &str) {}

    fn raw_scrollback<'a>(&'a self, _session_id: &'a str) -> LocalBoxFuture<'a, Result<String>> {
        soon(Ok(String::new()))
    }

    fn mark_idle(&self, _session_id: &str) {}

    fn is_latest_turn(&self, _session_id: &str, _work_serial: f64) -> bool {
        false
    }

    fn open_work(&self, _session_id: &str) -> OpenWork {
        OpenWork::default()
    }

    fn held_background_shell_ids(&self, _session_id: &str) -> Vec<String> {
        Vec::new()
    }

    fn current_turn_anchor(&self, _session_id: &str) -> Option<TranscriptAnchor> {
        None
    }

    fn pending_draft(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn last_user_input_at(&self, _session_id: &str) -> Option<f64> {
        None
    }

    fn reports_background_commands(&self, _session_id: &str) -> bool {
        false
    }

    fn background_shell_output_bytes<'a>(
        &'a self,
        _session_id: &'a str,
        _shell_id: &'a str,
    ) -> LocalBoxFuture<'a, Option<f64>> {
        soon(None)
    }

    fn activity_reason(&self, _session_id: &str) -> Option<ActivityReason> {
        None
    }

    fn write(&self, _session_id: &str, _keys: &str) {}

    fn signal_user_interrupt(&self, _session_id: &str) {}

    fn is_in_own_call(&self, _session_id: &str) -> bool {
        false
    }

    fn refuses_automated_keys(&self, _session_id: &str, _source: &str) -> bool {
        false
    }

    fn free_agent_slots(&self) -> f64 {
        0.0
    }

    fn column_claims(&self, _project_id: &str) -> HashSet<String> {
        HashSet::new()
    }
}

/// No turn of an agent ends here, so nothing follows one.
pub struct NoTurns;

impl Deliveries for NoTurns {
    fn has_turn_end_group(&self, _task_id: &str) -> bool {
        false
    }

    fn has_move_follow_up(&self, _task_id: &str) -> bool {
        false
    }

    fn has_pending_message(&self, _task_id: &str) -> bool {
        false
    }

    fn has_pending_submit(&self, _task_id: &str) -> bool {
        false
    }

    fn is_starting(&self, _task_id: &str) -> bool {
        false
    }

    fn supersede_turn_end_work(&self, _task_id: &str) {}
}

impl Judge for NoTurns {
    fn gap<'a>(
        &'a self,
        _project_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Option<ConditionGapCause>> {
        soon(Some(ConditionGapCause::Unavailable))
    }

    fn check<'a>(
        &'a self,
        _questions: StepQuestions<'a>,
        _signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<ConditionAnswers, ConditionGap>> {
        soon(Err(ConditionGap {
            reason: NO_SESSION.to_owned(),
            cause: ConditionGapCause::Unavailable,
            call_id: None,
        }))
    }
}

/// A workflow moves a task to start it, or to set it back while it runs.
impl TaskMoves for NoTurns {
    fn move_task<'a>(&'a self, _task_move: TaskMove<'a>) -> LocalBoxFuture<'a, Result<()>> {
        soon(no_agent())
    }
}

impl Replies for NoTurns {
    fn final_reply<'a>(
        &'a self,
        _turn: &'a EndedTaskTurn,
    ) -> LocalBoxFuture<'a, std::result::Result<Option<AgentReply>, UnreadReply>> {
        soon(Ok(None))
    }
}

impl Nudges for NoTurns {
    fn deliver<'a>(
        &'a self,
        _nudge: Nudge<'a>,
        _signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<(), UndeliveredNudge>> {
        soon(Err(UndeliveredNudge::Failed(NO_SESSION.to_owned())))
    }

    fn take_moved_message(&self, _task_id: &str) -> Option<Box<dyn MovedMessage>> {
        None
    }
}

/// What starts the agents of a workflow, and pauses and resumes them.
pub struct NoWorkflowAgents {
    pub reconcile: SessionReconcile,
    pub locks: TaskLifecycleLocks,
}

impl TaskAgents for NoWorkflowAgents {
    fn pause<'a>(
        &'a self,
        _project_id: &'a str,
        _task_id: &'a str,
        _only_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<PauseOutcome>> {
        soon(Ok(PauseOutcome::NotLive))
    }

    fn resume<'a>(
        &'a self,
        _project_id: &'a str,
        _task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Session>>> {
        soon(no_agent())
    }

    fn start(&self, _: &str, _: &Task, _: &str) -> LocalBoxFuture<'static, Result<()>> {
        soon(no_agent())
    }

    fn reconcile(&self, project_id: &str, task_id: &str) -> Result<(Task, Option<Session>)> {
        let reconciled = self
            .reconcile
            .reconcile_task_session_ref(project_id, task_id);
        let reconciled = reconciled.map_err(WorkflowError::App)?;
        Ok((reconciled.task, reconciled.live_session))
    }

    fn lock<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, Held> {
        let place = self.locks.place(task_id);
        Box::pin(async move { Box::new(place.await) as Held })
    }

    fn is_held_pause(&self, suspended_by: SuspendedBy) -> bool {
        is_held_pause_source(Some(&OrUnknown::Known(suspended_by)))
    }

    fn mark_own_call(&self, _session_id: &str) -> Held {
        Box::new(())
    }

    fn wait_for_own_turn<'a>(&'a self, _: &'a str, _: &'a str) -> LocalBoxFuture<'a, Result<()>> {
        soon(Ok(()))
    }
}

impl TaskStarts for NoWorkflowAgents {
    fn start_blocked(&self, _project_id: &str, _task: &Task, _error: &WorkflowError) -> Result<()> {
        Ok(())
    }
}

impl McpServer for NoWorkflowAgents {
    fn connection(&self, _project_id: &str, _workflow_id: &str) -> Option<McpConnection> {
        None
    }
}

impl AgentAdapters for NoWorkflowAgents {
    fn facts(&self, _agent: &str) -> Option<AgentFacts> {
        None
    }

    fn list<'a>(
        &'a self,
        _cli_paths: &'a IndexMap<String, Option<String>>,
    ) -> LocalBoxFuture<'a, Result<Vec<AgentDetectionInfo>>> {
        soon(Ok(Vec::new()))
    }

    fn mcp_blocked_reason(&self, _: &str, _: &str, _: Option<&CliTarget>) -> Option<String> {
        None
    }

    fn create_session_id<'a>(
        &'a self,
        _agent: &'a str,
        _cli_path: &'a str,
        _folder: &'a str,
        _target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<FreshAgentSessionId>> {
        soon(no_agent())
    }

    fn ensure_trust<'a>(
        &'a self,
        _agent: &'a str,
        _folder: &'a str,
        _target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<()>> {
        soon(no_agent())
    }

    fn first_prompt_may_be_typed(&self, _agent: &str, _command: &AgentCommand) -> bool {
        false
    }

    fn build_command(&self, _agent: &str, _command: &AgentCommand) -> Result<String> {
        no_agent()
    }

    fn session_env(
        &self,
        _agent: &str,
        _command: &AgentCommand,
    ) -> Result<Option<IndexMap<String, Secret>>> {
        Ok(None)
    }

    fn exit_sequence(&self, _agent: &str) -> Option<Vec<ExitSequenceStep>> {
        None
    }

    fn describe_startup_failure(&self, _: &str, _: &str, _: i64) -> Option<String> {
        None
    }

    fn release_command_hold(&self, _agent: &str, _folder: &str, _session_id: &str) {}

    fn hung_turn(&self, _agent: &str) -> Option<HungTurn> {
        None
    }

    fn locate_history_file<'a>(
        &'a self,
        _agent: &'a str,
        _history: HistoryOf<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<String>>> {
        soon(Ok(None))
    }

    fn newest_subagent_write(&self, _agent: &str, _history: HistoryOf<'_>) -> Option<f64> {
        None
    }
}

impl Accounts for NoWorkflowAgents {
    fn for_spawn<'a>(
        &'a self,
        _agent: &'a str,
        _account_id: Option<&'a str>,
        _resume: Option<AccountResume<'a>>,
    ) -> LocalBoxFuture<'a, Option<AgentLogin>> {
        soon(None)
    }
}

impl Hosts for NoWorkflowAgents {
    fn resolve_cli<'a>(
        &'a self,
        _project_path: &'a str,
        _cwd: &'a str,
        _agent: &'a str,
        _cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<SpawnCli>>> {
        soon(no_agent())
    }

    fn pull_files<'a>(
        &'a self,
        _agent: &'a str,
        _folder: &'a str,
        _target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<Option<Box<dyn HostFileSync>>>> {
        soon(Ok(None))
    }

    /// Every project is on this computer.
    fn local_folder(&self, _project: &Project, folder: &str) -> String {
        folder.to_owned()
    }
}

impl LaunchRules for NoWorkflowAgents {
    fn shim<'a>(
        &'a self,
        agent_path: &'a str,
        _shell: &'a str,
        prompt: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ShimLaunch> {
        soon(ShimLaunch {
            agent_path: agent_path.to_owned(),
            prompt: prompt.map(str::to_owned),
            strategy: ShimLaunchStrategy::Unchanged,
        })
    }

    fn rides_command_line(&self, _launch: PromptLaunch<'_>) -> bool {
        false
    }

    fn may_be_typed_instead(&self, _: &str, _: bool, _: bool) -> bool {
        false
    }

    fn is_cut_short(&self, _built: BuiltCommand<'_>) -> Result<bool> {
        Ok(false)
    }
}

impl Spending for NoWorkflowAgents {
    fn capture(&self, _session: &Session) -> Result<()> {
        Ok(())
    }

    fn index_turns(&self, _turns: OffTaskAgentTurns) -> LocalBoxFuture<'static, Result<()>> {
        soon(Ok(()))
    }
}

impl Messages for NoWorkflowAgents {
    fn paste(&self, _message: AgentMessage, on_missed: Box<dyn FnOnce(&str)>) {
        on_missed(NO_SESSION);
    }
}
