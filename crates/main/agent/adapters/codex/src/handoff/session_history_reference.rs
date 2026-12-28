//! `session-history-reference.ts`: the lines that point an agent at the conversation of the one before it.

use kangentic_agent_launch::prompt::{HandoffXmlInput, build_handoff_xml};

/// `SessionHistoryReferenceOptions`
#[derive(Debug, Clone)]
pub struct SessionHistoryReferenceOptions {
    pub source_agent: String,
    pub session_file_path: Option<String>,
    pub target_has_mcp_access: bool,
}

/// `buildSessionHistoryReference(options)`
#[must_use]
pub fn build_session_history_reference(options: SessionHistoryReferenceOptions) -> String {
    build_handoff_xml(&HandoffXmlInput {
        source_display_name: agent_display_label(&options.source_agent).to_owned(),
        session_file_path: options.session_file_path,
        target_has_mcp_access: options.target_has_mcp_access,
    })
}

/// The name of an agent as the reference writes it. The agents the original leaves out keep their id.
fn agent_display_label(agent: &str) -> &str {
    match agent {
        "claude" => "Claude Code",
        "gemini" => "Gemini CLI",
        "codex" => "Codex CLI",
        "aider" => "Aider",
        "kimi" => "Kimi Code",
        "droid" => "Droid",
        "grok" => "Grok Build",
        "antigravity" => "Antigravity CLI",
        "goose" => "Goose CLI",
        "kilo" => "Kilo CLI",
        other => other,
    }
}
