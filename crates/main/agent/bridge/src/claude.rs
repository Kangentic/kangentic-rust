//! `ClaudeAdapter.runtime`.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{ActivitySource, SessionParser};
use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::background::background_sessions::claude_confirms_background_move;
use kangentic_agent_claude::claude::status_parser::{parse_session_start, parse_status};
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptQuery;
use kangentic_agent_claude_sessions::claude::ClaudeAdapter;
use kangentic_agent_claude_sessions::claude::history_view::{
    CLAUDE_HISTORY_TOGGLE_KEYS, CLAUDE_HISTORY_WRITE_OUT_KEYS, is_claude_history_view_showing,
};
use kangentic_agent_claude_sessions::claude::permission_rejection_transcript::report_rejected_prompt_tools;
use kangentic_agent_claude_sessions::claude::session_history_parser::{
    locate_claude_session_history, parse_claude_session_history,
};
use kangentic_agent_common::agent::cli::cli_target::place_from_stored;
use kangentic_agent_common::agent::hooks::hook_utils::parse_bridge_event_line;
use kangentic_agent_launch::conversation::session_start_of_line;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_host::core::agent::{HistoryView, TerminalAgent};
use kangentic_pty_lifecycle::readers::session_history_reader::{
    HistoryLookup, HistoryParser, HistoryReading, SessionHistoryHook,
};
use kangentic_pty_lifecycle::readers::status_file_reader::StatusFileHook;
use kangentic_pty_sessions::agent::{BackgroundMove, Conversation};
use kangentic_shared_types::{
    Number, SessionEvent, SessionStartReport, SessionUsage, StoredCliTarget,
};

use crate::runtime::AgentRuntime;

#[derive(Clone)]
pub struct ClaudeRuntime {
    adapter: Arc<ClaudeAdapter>,
    machine: Machine,
}

impl ClaudeRuntime {
    /// `machine` is the one the adapter was made with.
    #[must_use]
    pub const fn new(adapter: Arc<ClaudeAdapter>, machine: Machine) -> Self {
        Self { adapter, machine }
    }
}

fn query(conversation: Conversation<'_>) -> ClaudeTranscriptQuery {
    ClaudeTranscriptQuery::new(conversation.agent_session_id, conversation.cwd)
        .in_place(conversation.cli_target.and_then(place_from_stored))
        .reported(conversation.transcript_path.map(str::to_owned))
}

impl AgentRuntime for ClaudeRuntime {
    fn session_parser(&self) -> Rc<dyn SessionParser> {
        Rc::new(ClaudeHooks)
    }

    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> {
        Some(Rc::new(ClaudeHooks))
    }

    fn session_start_parser(&self) -> Option<fn(&str) -> Option<SessionStartReport>> {
        Some(parse_session_start)
    }

    fn confirm_background_move(
        &self,
        moved: BackgroundMove,
    ) -> Option<LocalBoxFuture<'static, bool>> {
        let adapter = Arc::clone(&self.adapter);
        // It reads two conversations.
        let looked = tokio::task::spawn_blocking(move || {
            claude_confirms_background_move(
                adapter.locator(),
                &moved.cwd,
                &moved.from_agent_session_id,
                &moved.to_agent_session_id,
                moved.cli_target.as_ref(),
                moved.transcript_path.as_deref(),
            )
        });
        Some(Box::pin(async move { looked.await.unwrap_or(false) }))
    }

    fn session_history(&self) -> Option<Rc<dyn SessionHistoryHook>> {
        Some(Rc::new(self.clone()))
    }

    fn background_shell_output_file(
        &self,
        cwd: &str,
        shell_id: &str,
        cli_target: Option<&StoredCliTarget>,
        reported_path: Option<&str>,
    ) -> Option<PathBuf> {
        let file = self
            .adapter
            .background_output_file(cwd, shell_id, cli_target, reported_path);
        file.map(PathBuf::from)
    }

    fn terminated_shells(
        &self,
        conversation: Conversation<'_>,
        shell_ids: &[String],
    ) -> Vec<String> {
        self.adapter
            .report_terminated_shells(&query(conversation), shell_ids)
    }

    fn reports_shell_ends(&self) -> bool {
        true
    }

    fn rejected_prompt_tools(
        &self,
        conversation: Conversation<'_>,
        tool_ids: &[&str],
        since_ms: Number,
    ) -> Vec<String> {
        let tool_ids: Vec<String> = tool_ids.iter().map(|id| (*id).to_owned()).collect();
        report_rejected_prompt_tools(
            &self.machine,
            self.adapter.locator(),
            &query(conversation),
            &tool_ids,
            since_ms.get() as i64,
        )
    }

    fn paste_queues_mid_turn(&self) -> bool {
        ClaudeAdapter::PASTE_QUEUES_MID_TURN
    }
}

impl SessionHistoryHook for ClaudeRuntime {
    fn locate(
        &self,
        lookup: HistoryLookup,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        let adapter = Arc::clone(&self.adapter);
        let query = ClaudeTranscriptQuery::new(lookup.agent_session_id, lookup.cwd)
            .in_place(lookup.cli_target.as_ref().and_then(place_from_stored));
        Box::pin(async move { Ok(locate_claude_session_history(adapter.locator(), &query).await) })
    }

    fn parser(&self, _reports_background_commands: bool) -> HistoryParser {
        Box::new(|content, _| {
            Ok(HistoryReading {
                usage: parse_claude_session_history(content),
                ..HistoryReading::default()
            })
        })
    }

    fn is_full_rewrite(&self) -> bool {
        ClaudeAdapter::SESSION_HISTORY_IS_FULL_REWRITE
    }
}

/// `statusFile` and `ActivityDetection.hooks()`
struct ClaudeHooks;

impl StatusFileHook for ClaudeHooks {
    fn parse_status(&self, raw: &str) -> Result<Option<SessionUsage>, Caught> {
        Ok(parse_status(raw))
    }

    fn parse_event(&self, line: &str) -> Result<Option<SessionEvent>, Caught> {
        Ok(parse_bridge_event_line(line))
    }
}

impl SessionParser for ClaudeHooks {
    /// The app names Claude's conversations itself.
    fn session_id_from_hook(&self, _hook_context: &str) -> Option<String> {
        None
    }

    fn follows_session_start_moves(&self) -> bool {
        false
    }

    fn reads_session_start_hooks(&self) -> bool {
        true
    }

    fn session_start_of_line(&self, line: &str) -> Option<SessionStartReport> {
        session_start_of_line(line, parse_session_start)
    }

    fn confirms_background_moves(&self) -> bool {
        true
    }

    fn activity_source(&self) -> Option<ActivitySource> {
        Some(ActivitySource::Hooks)
    }

    fn idle_prompt_ends_open_turn(&self) -> bool {
        false
    }
}

/// What the terminal host reads of the adapter.
pub struct ClaudeTerminal;

impl TerminalAgent for ClaudeTerminal {
    fn detects_first_output(&self, data: &str) -> bool {
        ClaudeAdapter::detect_first_output(data)
    }

    fn history_view(&self) -> Option<Rc<dyn HistoryView>> {
        Some(Rc::new(ClaudeHistoryView))
    }
}

/// `CLAUDE_HISTORY_VIEW`
struct ClaudeHistoryView;

impl HistoryView for ClaudeHistoryView {
    fn toggle_keys(&self) -> &str {
        CLAUDE_HISTORY_TOGGLE_KEYS
    }

    fn write_out_keys(&self) -> &str {
        CLAUDE_HISTORY_WRITE_OUT_KEYS
    }

    fn is_showing(&self, screen_rows: &[String]) -> bool {
        is_claude_history_view_showing(screen_rows)
    }
}
