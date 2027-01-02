//! What the telemetry asks its owner, and tells it.

use std::path::{Path, PathBuf};

use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshot, Number, SessionEvent, SessionStartReport,
    SessionUsage,
};
use serde::{Deserialize, Serialize};

use crate::background_shell::RootProcess;
use crate::engine::{EndedTurn, TurnStartCause};

/// How an agent's session id was found (`SessionIdCaptureSource`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionIdCaptureSource {
    /// The agent's own hook.
    Hook,
    /// Its status line.
    Status,
    /// A status line's id that counts only as the first one.
    StatusFirst,
    /// The terminal's output, as it came.
    Output,
    /// The whole scrollback, read when the session was paused.
    Scrollback,
    /// A file the agent wrote.
    Filesystem,
    /// Worked out from the CLI's list of sessions on a host.
    Index,
    /// The row holds an id nobody reported.
    Unknown,
}

/// How an agent session id came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSessionIdReport {
    pub source: SessionIdCaptureSource,
    /// A hook said that the live conversation went on under this id.
    pub conversation_moved: bool,
    /// The id was worked out, and the agent did not name it.
    pub inferred: bool,
}

impl AgentSessionIdReport {
    pub(super) const fn from_source(source: SessionIdCaptureSource) -> Self {
        Self {
            source,
            conversation_moved: false,
            inferred: false,
        }
    }
}

/// Where an agent's activity is read from (`runtime.activity.kind` of its adapter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivitySource {
    Hooks,
    /// The terminal's output alone.
    Pty,
    /// The output until the first hook that starts work, and the hooks from then on.
    HooksAndPty,
}

/// The parts of an agent's adapter that this crate reads (`AgentParser.runtime`).
pub trait SessionParser {
    /// The agent session id a hook names (`sessionId.fromHook`).
    fn session_id_from_hook(&self, hook_context: &str) -> Option<String>;

    /// A hook alone moves the conversation, because no status line reports the new id
    /// (`sessionId.followsSessionStartMoves`).
    fn follows_session_start_moves(&self) -> bool;

    /// Whether the agent's session start hooks are read (`statusFile.parseSessionStart` is there).
    fn reads_session_start_hooks(&self) -> bool;

    /// The session start hook on a line of the hook log (`sessionStartOfLine`).
    fn session_start_of_line(&self, line: &str) -> Option<SessionStartReport>;

    /// Whether the adapter can tell a conversation that moved to the background from a copy that started
    /// there (`statusFile.confirmsBackgroundMove` is there).
    fn confirms_background_moves(&self) -> bool;

    fn activity_source(&self) -> Option<ActivitySource>;

    /// An idle prompt on the screen ends a turn the hooks still hold open.
    fn idle_prompt_ends_open_turn(&self) -> bool;
}

/// The session manager, to the telemetry. A call may call the telemetry again.
///
/// The telemetry holds this for as long as it lives. An owner that holds the telemetry gives it an object
/// that only points back at the owner weakly.
pub trait TelemetryHost {
    fn on_usage_change(&self, session_id: &str, usage: &SessionUsage);

    fn on_activity_change(
        &self,
        session_id: &str,
        activity: ActivityState,
        reason: &ActivityReason,
    );

    /// The activity is the same, for another reason.
    fn on_reason_change(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason);

    /// `held_reported` says that the same turn was given to [`Self::on_turn_ended_held`] before.
    fn on_turn_ended(&self, session_id: &str, turn: EndedTurn, held_reported: bool);

    /// The agent ended its turn, and the background work it left goes on.
    fn on_turn_ended_held(&self, session_id: &str, turn: EndedTurn);

    fn on_turn_started(&self, session_id: &str, started_at: Number, cause: TurnStartCause);

    /// Every event of the activity log, as it comes.
    fn on_event(&self, session_id: &str, event: &SessionEvent);

    /// The session was idle for too long, and [`Self::request_suspend`] was called.
    fn on_idle_timeout(&self, session_id: &str);

    /// The agent left plan mode.
    fn on_plan_exit(&self, session_id: &str);

    /// A command that opens a pull request has ended.
    fn on_pull_request_candidate(&self, session_id: &str);

    fn on_branch_pushed(&self, session_id: &str, branch: &str);

    fn on_artifact_published(&self, session_id: &str, urls: &[String], title: Option<&str>);

    fn on_artifact_published_without_link(&self, session_id: &str);

    fn on_agent_session_id(
        &self,
        session_id: &str,
        agent_session_id: &str,
        report: AgentSessionIdReport,
    );

    /// The agent session id the session's row holds.
    fn agent_session_id_of(&self, session_id: &str) -> Option<String>;

    /// A session start hook named the conversation's transcript file.
    fn on_session_start_transcript_path(
        &self,
        session_id: &str,
        agent_session_id: &str,
        transcript_path: &str,
    );

    /// Asks the adapter whether a conversation moved to the background, and calls `done` with the answer.
    /// A check that fails answers `false`.
    ///
    /// Call `done` after this call has returned, because the original waits on a promise here.
    fn confirm_background_move(
        &self,
        session_id: &str,
        from_agent_session_id: &str,
        to_agent_session_id: &str,
        done: Box<dyn FnOnce(bool)>,
    );

    fn request_suspend(&self, session_id: &str);

    fn is_session_running(&self, session_id: &str) -> bool;

    /// The idle sweep passes this session over.
    fn is_idle_timeout_exempt(&self, session_id: &str) -> bool;

    /// Somebody looks at the session's task.
    fn is_task_open(&self, session_id: &str) -> bool;

    /// Silence means nothing now, because the session's computer cannot be reached.
    fn is_activity_held(&self, session_id: &str) -> bool;

    /// Where the shell of the session's terminal runs. `None` for a session without a terminal.
    fn session_root_process(&self, session_id: &str) -> Option<RootProcess>;

    /// Where the agent writes a background shell's output.
    fn background_shell_output_file(&self, session_id: &str, shell_id: &str) -> Option<PathBuf>;

    /// Which of these shells have ended, by the agent's transcript.
    fn terminated_background_shells(&self, session_id: &str, shell_ids: &[String]) -> Vec<String>;

    /// Whether the agent reports the end of each background shell, and its conversation is known, so that
    /// [`Self::terminated_background_shells`] can look.
    fn reports_background_shell_ends(&self, session_id: &str) -> bool;

    /// Which of these tool calls the user refused, by the transcript written since then.
    fn rejected_permission_tools(
        &self,
        session_id: &str,
        tool_ids: &[&str],
        since_ms: Number,
    ) -> Vec<String>;

    fn approves_plan_automatically(&self, session_id: &str) -> bool;

    fn may_approve_plan_tool(&self, session_id: &str, tool: &str) -> bool;

    /// Whether the session's agent may be judged as gone.
    fn is_agent_absence_candidate(&self, session_id: &str) -> bool;

    /// The terminal runs, and its agent does not.
    fn retire_agentless_session(&self, session_id: &str);
}

/// Writes the engine's state to a file for each session, for debugging (`ActivitySnapshotWriter`).
pub trait DebugSnapshots {
    /// The folder the files go to, which is asked for each time. `None` when they are turned off.
    fn folder(&self) -> Option<PathBuf>;

    fn write(&self, folder: &Path, session_id: &str, snapshot: ActivityStatsSnapshot);
}
