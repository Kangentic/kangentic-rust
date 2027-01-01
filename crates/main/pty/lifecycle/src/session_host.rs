//! What a start asks of the terminal host and of the session manager.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_shared_types::ExitSequenceStep;
use serde::Serialize;

use crate::pty_handle::{PtyDisposable, PtyHandle, PtyId};
use crate::session_row::{Grid, SessionRow};
use crate::spawn::start_error::SpawnFailure;

/// `PtyHostSpawnParams`, without what the client adds itself.
#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnParams {
    pub session_id: String,
    pub project_id: String,
    /// `None` for a session with no agent.
    pub agent_name: Option<String>,
    pub transient: bool,
    pub file: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: Environment,
    #[serde(flatten)]
    pub grid: Grid,
    /// The session whose scrollback the new one goes on with.
    pub carryover_from_session_id: Option<String>,
    pub agent_session_id_known: bool,
    pub exit_sequence: Vec<ExitSequenceStep>,
    pub task_id: String,
    /// The SSH host it runs on. `None` for this computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// The ids in the command that are not the agent's own. Its terminal prints them too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quoted_session_ids: Vec<String>,
}

/// How a terminal ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtyExit {
    /// Windows has codes that do not fit in 32 bits with a sign.
    pub exit_code: i64,
    pub signal: Option<i64>,
}

/// `PtyHostClient`, as far as a start and an end use it.
pub trait SessionHost {
    fn spawn(
        &self,
        params: SpawnParams,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PtyHandle>, SpawnFailure>>;

    /// Calls `listener` once when the terminal ends. The last one set for a terminal is the only one.
    /// What it returns takes back this `listener`, and leaves one that was set after it alone.
    fn on_pty_exit(&self, pty_id: PtyId, listener: Box<dyn FnOnce(PtyExit)>) -> PtyDisposable;

    /// `post({ type: 'initSession', sessionId, scrollback, cols })`
    fn init_session(&self, session_id: &str, scrollback: String, cols: u32);

    /// `post({ type: 'resizeBuffer', sessionId, cols, rows })`: what the host keeps of its output gets this size.
    fn resize_session(&self, session_id: &str, grid: Grid);

    /// `post({ type: 'removeSession', sessionId })`
    fn remove_session(&self, session_id: &str);

    /// `getRawScrollback(sessionId)`. `None` when the host did not answer.
    fn raw_scrollback(&self, session_id: &str) -> LocalBoxFuture<'static, Option<String>>;

    /// `liveRemotePtys(hostId)`: the sessions with a terminal on that host this computer holds.
    fn live_remote_sessions(&self, host_id: &str) -> Vec<String>;
}

/// The session manager, as a start and an end see it: its events, and what it keeps for each session.
pub trait SpawnSessions {
    /// `emit('session-changed', id, toSession(row))`
    fn session_changed(&self, row: &Rc<dyn SessionRow>);
    /// `emit('exit', id, exitCode, intentional)`
    fn exited(&self, session_id: &str, exit_code: i64, intentional: bool);
    /// `emit('pty-resize', id, cols, rows, 'spawn')`
    fn pty_sized_at_spawn(&self, session_id: &str, grid: Grid);
    /// `emit('branch-pushed', id, branch)`
    fn branch_pushed(&self, session_id: &str, branch: &str);
    /// `emit('pr-candidate', id, scrollback)`
    fn pull_request_candidate(&self, session_id: &str, scrollback: &str);
    /// `sessionQueue.notifySlotFreed()`
    fn notify_slot_freed(&self);

    /// The host got a fresh buffer of this width for the session.
    fn set_buffer_cols(&self, session_id: &str, cols: u32);
    /// The shell of the settings.
    fn shell(&self) -> LocalBoxFuture<'static, Result<String, String>>;
    /// The size a window asked for while the session was queued. It is asked for once.
    fn take_pending_resize(&self, session_id: &str) -> Option<Grid>;
    fn discard_pending_resize(&self, session_id: &str);
    fn forget_session_grid(&self, session_id: &str);
    fn forget_transcript_anchors(&self, session_id: &str);
    /// The size the session after this one starts at.
    fn inherited_grid(&self, predecessor: &Rc<dyn SessionRow>) -> Option<Grid>;
    /// The size a session's record keeps, when it is still usable.
    fn restored_grid(&self, cols: f64, rows: f64) -> Option<Grid>;
    fn load_earlier_runs(&self, session_id: &str);

    /// The session was ended while it was being started.
    fn is_spawn_cancelled(&self, session_id: &str) -> bool;
    /// A terminal that was started for a session that had ended. It ends too, and `exited` says when.
    fn on_spawn_abandoned(&self, session_id: &str, exited: LocalBoxFuture<'static, ()>);
    fn on_launch_ended(&self, row: &Rc<dyn SessionRow>, exit: PtyExit, intentional: bool);
    fn on_pty_exited(&self, session_id: &str);

    /// Ends when the line editor of the session's shell reads what is typed. bash, zsh and fish say so, by asking that
    /// pasted text is marked. It never ends for a shell that does not.
    fn shell_reads(&self, session_id: &str) -> LocalBoxFuture<'static, ()>;

    /// `isShuttingDown()`
    fn is_shutting_down(&self) -> bool;
    /// `traceTerminal(id, 'deferred-write-skipped', { bytes })`: a line was not typed, because the session no
    /// longer has the terminal it was for.
    fn trace_skipped_write(&self, session_id: &str, length: usize);
}
