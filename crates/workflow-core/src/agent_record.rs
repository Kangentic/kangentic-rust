//! A workflow agent's conversation as a session record: `workflow-agent-record.ts`.
//!
//! A workflow agent has no row in the sessions table, and the readers of a conversation take one.

use kangentic_shared_types::{Number, SessionRecord, SessionRecordStatus};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRecordInput {
    pub agent_session_id: String,
    pub session_type: String,
    pub cwd: String,
    pub started_at: String,
    pub cli_target: Option<String>,
}

#[must_use]
pub fn workflow_agent_session_record(input: AgentRecordInput) -> SessionRecord {
    SessionRecord {
        id: input.agent_session_id.clone(),
        task_id: String::new(),
        session_type: input.session_type,
        isolated_swimlane_id: None,
        start_head_sha: None,
        agent_session_id: Some(input.agent_session_id),
        command: String::new(),
        cwd: input.cwd,
        permission_mode: None,
        prompt: None,
        status: SessionRecordStatus::Suspended.into(),
        exit_code: None,
        started_at: input.started_at,
        suspended_at: None,
        exited_at: None,
        suspended_by: None,
        launch_failed_at: None,
        agent_never_ran_at: None,
        conversation_missing_at: None,
        prompt_owed_swimlane_id: None,
        owed_messages: None,
        queued_at: None,
        start_blocked_reason: None,
        total_cost_usd: None,
        total_input_tokens: None,
        total_output_tokens: None,
        model_id: None,
        model_display_name: None,
        used_percentage: None,
        applied_model: None,
        applied_effort: None,
        total_duration_ms: None,
        tool_call_count: None,
        lines_added: None,
        lines_removed: None,
        files_changed: None,
        tool_breakdown: None,
        compaction_count: Number::ZERO,
        last_pty_cols: None,
        last_pty_rows: None,
        result_tokens_read_at: None,
        transcript_path: None,
        cli_target: input.cli_target,
        account_id: None,
        open_turn: None,
        carried_owner_turn: None,
    }
}
