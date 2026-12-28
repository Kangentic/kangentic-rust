//! What an agent can do, from what its adapter declares.

/// How a conversation of the agent can be found again.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConversationResume {
    pub supports_caller_session_id: bool,
    pub captures_interactive_session_id: bool,
    /// The adapter has `createSessionId`.
    pub creates_session_id: bool,
}

/// What decides whether an agent can run a workflow.
#[derive(Debug, Clone, Copy, Default)]
pub struct WorkflowAgentFacts {
    /// `kangenticMcp` is `per-session`.
    pub has_mcp_per_session: bool,
    pub mcp_misses_first_turn: bool,
    /// `freshPromptDelivery` is `typed`.
    pub types_fresh_prompt: bool,
    pub resume: ConversationResume,
}

/// Which readers of a conversation the adapter has.
#[derive(Debug, Clone, Copy, Default)]
pub struct TurnMessageReading {
    pub parses_transcript_window: bool,
    pub locates_session_history_file: bool,
    pub reads_queued_user_messages: bool,
}

#[must_use]
pub const fn can_be_workflow_agent(facts: WorkflowAgentFacts) -> bool {
    facts.has_mcp_per_session
        && !facts.mcp_misses_first_turn
        && !facts.types_fresh_prompt
        && can_resume_conversation_by_id(facts.resume)
}

#[must_use]
pub const fn can_resume_conversation_by_id(resume: ConversationResume) -> bool {
    resume.supports_caller_session_id
        || resume.creates_session_id
        || resume.captures_interactive_session_id
}

/// Whether the app can read what the user wrote in a turn.
#[must_use]
pub const fn can_read_turn_user_messages(reading: TurnMessageReading) -> bool {
    reading.parses_transcript_window
        && reading.locates_session_history_file
        && reading.reads_queued_user_messages
}
