//! `adapter.runtime`: how what an agent writes while it runs is read. `AgentAdapter` of `agent-core` leaves this out,
//! because each agent's crate has readers of its own.
//!
//! What the terminal host reads of `runtime` is not here: it runs in a process of its own, see
//! [`agents_of_host`](crate::agents_of_host).
//!
//! A member that an agent lacks keeps the default, which is the answer of a missing one.

use std::path::PathBuf;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::SessionParser;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::SessionIdStrategy;
use kangentic_pty_lifecycle::readers::session_history_reader::SessionHistoryHook;
use kangentic_pty_lifecycle::readers::status_file_reader::StatusFileHook;
use kangentic_pty_sessions::agent::{
    BackgroundMove, Conversation, HookLoadQuery, LoginQuery, LongPaste, Look, StoreQuery,
};
use kangentic_shared_types::{
    Number, SessionIdHookLoadEvidence, SessionIdLoginEvidence, SessionIdStoreEvidence,
    SessionStartReport, StoredCliTarget,
};

pub trait AgentRuntime {
    /// `activity`, and what the telemetry reads of `sessionId` and `statusFile`.
    fn session_parser(&self) -> Rc<dyn SessionParser>;

    /// `sessionId`
    fn session_id(&self) -> Option<&dyn SessionIdStrategy> {
        None
    }

    /// `statusFile`
    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> {
        None
    }

    /// `statusFile.parseSessionStart`. `None` when it is not there.
    fn session_start_parser(&self) -> Option<fn(&str) -> Option<SessionStartReport>> {
        None
    }

    /// `statusFile.confirmsBackgroundMove`
    fn confirm_background_move(
        &self,
        _moved: BackgroundMove,
    ) -> Option<LocalBoxFuture<'static, bool>> {
        None
    }

    /// `sessionHistory`
    fn session_history(&self) -> Option<Rc<dyn SessionHistoryHook>> {
        None
    }

    /// `sessionHistory.suppressesPtyFallback`
    fn history_suppresses_output_guess(&self) -> bool {
        true
    }

    /// `streamOutput.recordsEveryTurn`
    fn records_every_turn(&self, _cli_version: Option<&str>) -> bool {
        false
    }

    /// `streamOutput.suppressesPtyFallback`
    fn stream_suppresses_output_guess(&self) -> bool {
        true
    }

    /// `sessionId.storeEvidence`
    fn session_id_store(&self) -> Option<Look<StoreQuery, SessionIdStoreEvidence>> {
        None
    }

    /// `sessionId.loginEvidence`
    fn session_id_login(&self) -> Option<Look<LoginQuery, SessionIdLoginEvidence>> {
        None
    }

    /// `sessionId.hookLoadEvidence`
    fn session_id_hook_load(&self) -> Option<Look<HookLoadQuery, SessionIdHookLoadEvidence>> {
        None
    }

    /// `backgroundShells.resolveOutputFile`. `reported_path` is what the agent itself said, as it wrote it.
    fn background_shell_output_file(
        &self,
        _cwd: &str,
        _shell_id: &str,
        _cli_target: Option<&StoredCliTarget>,
        _reported_path: Option<&str>,
    ) -> Option<PathBuf> {
        None
    }

    /// `backgroundShells.reportTerminatedShells`
    fn terminated_shells(
        &self,
        _conversation: Conversation<'_>,
        _shell_ids: &[String],
    ) -> Vec<String> {
        Vec::new()
    }

    /// `backgroundShells.reportTerminatedShells` is there: the agent's transcript tells of the end of each shell.
    fn reports_shell_ends(&self) -> bool {
        false
    }

    /// `permissionPrompts.reportRejectedPromptTools`
    fn rejected_prompt_tools(
        &self,
        _conversation: Conversation<'_>,
        _tool_ids: &[&str],
        _since_ms: Number,
    ) -> Vec<String> {
        Vec::new()
    }

    /// `pasteQueuesMidTurn`
    fn paste_queues_mid_turn(&self) -> bool {
        false
    }

    /// `longPasteShownAs`
    fn long_paste_shown_as(&self) -> Option<LongPaste> {
        None
    }
}
