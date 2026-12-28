//! The variables that an agent's session gives to what is started in it.
//!
//! A preview of the port is started from such a session, and its own agents must see none of them. They name the account, the
//! model, the hooks and the tools of the agent that started it.

/// How the names of the agents' own variables begin. A sign-in by a key is among them, because it is the session's.
const OF_AGENTS: [&str; 10] = [
    "CLAUDE",
    "ANTHROPIC_",
    "CODEX_",
    "GEMINI_CLI_",
    "GEMINI_FORCE_",
    "GROK_AUTH_",
    // `KILO_CONFIG_CONTENT` has the address and the token of the app's tool server in it.
    "KILO_",
    "KIMI_",
    "OPENCODE_",
    "QWEN_CODE_",
];

/// How those begin that the app adds to a session.
const OF_THE_APP: [&str; 9] = [
    "KANGENTIC_TASK_ID",
    "KANGENTIC_SESSION",
    "KANGENTIC_MCP_",
    "KANGENTIC_EVENTS_",
    "KANGENTIC_GOOSE_",
    "KANGENTIC_OPENCODE_",
    "KANGENTIC_WSL_",
    "KANGENTIC_SHELL_ENV",
    "KANGENTIC_PREVIEW_AGENTS",
];

/// Whether a variable of this name belongs to one agent's session. Windows does not tell capital letters apart.
#[must_use]
pub fn is_of_a_session(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let mut starts = OF_AGENTS.iter().chain(&OF_THE_APP);
    starts.any(|start| name.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_told_from_the_computer() {
        for name in [
            "CLAUDECODE",
            "CLAUDE_CONFIG_DIR",
            "Claude_Code_Effort_Level",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            "KILO_CONFIG_CONTENT",
            "KIMI_MODEL_THINKING_EFFORT",
            "GEMINI_FORCE_ENCRYPTED_FILE_STORAGE",
            "KANGENTIC_MCP_TOKEN",
            "KANGENTIC_EVENTS_PATH",
        ] {
            assert!(is_of_a_session(name), "{name}");
        }
        for name in [
            "PATH",
            "USERPROFILE",
            "KANGENTIC_DATA_DIR",
            "MOCK_CLAUDE_TURN_END",
        ] {
            assert!(!is_of_a_session(name), "{name}");
        }
    }
}
